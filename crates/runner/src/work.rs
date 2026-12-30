//! The state machine of one run: clone, turns, seal, submit, one correction turn.

use std::time::Duration;

use serde_json::{Map, Value};

use crate::RunnerConfig;
use crate::claude::{AgentConfig, Done, Session};
use crate::clone::{CloneOptions, Repo};
use crate::proofs::{Recorded, record_proofs, with_proof_ids};
use crate::seal::{Seal, seal};
use crate::server::{
    Beat, Lease, Outcome, Problem, Result, RunnerError, Sealed, Server, Verdict, Work,
};
use crate::workdir::{
    COMMENTS_PROMPT, FIX_PROMPT, PROMPT, read_result, write_comments, write_context, write_problems,
};

pub const MAX_COMMENT_TURNS: usize = 5;
const MISSING: &str = "the agent wrote no .bauherr/result.json";
const UNDEAD: &str = "a process the agent started still runs after the kill: the run is stopped";

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Accepted,
    Failed,
    /// Given back to the queue (forge down, rate limited).
    Released,
    /// The lease was gone; nothing was written.
    Expired,
}

fn fail(reason: impl Into<String>) -> RunnerError {
    RunnerError::Server(reason.into())
}

enum Prepared {
    Result(Map<String, Value>),
    Problems(Vec<Problem>),
}

struct Working<'a> {
    server: &'a dyn Server,
    config: &'a RunnerConfig,
    work: &'a Work,
    repo: &'a mut Repo,
    agent: AgentConfig,
    session: Option<Session>,
    received: Vec<Value>,
}

impl Working<'_> {
    async fn pull_comments(&mut self) -> Result<bool> {
        let fresh = self.server.comments(&self.work.lease).await?;
        if fresh.is_empty() {
            return Ok(false);
        }
        self.received.extend(fresh);
        write_comments(self.repo.identity(), &self.repo.dir, &self.received).await?;
        Ok(true)
    }

    async fn session(&mut self) -> Result<&mut Session> {
        match &mut self.session {
            Some(session) => Ok(session),
            empty => {
                let started = Session::start(&self.agent)
                    .await
                    .map_err(|error| fail(format!("the agent did not start: {error}")))?;
                Ok(empty.insert(started))
            }
        }
    }

    async fn end_agent(&mut self) -> Result<()> {
        let Some(session) = self.session.take() else {
            return Ok(());
        };
        if session.finish().await {
            Ok(())
        } else {
            Err(fail(UNDEAD))
        }
    }

    async fn turn(&mut self, prompt: &str) -> Result<()> {
        let step = if prompt == PROMPT {
            "the agent started"
        } else {
            "the agent corrects its result"
        };
        let (server, work, beat) = (self.server, self.work, self.config.beat);
        server
            .heartbeat(
                &work.lease,
                Beat {
                    step: Some(step.to_owned()),
                    cost_micro_usd: 0,
                },
            )
            .await?;
        let session = self.session().await?;
        let done = tokio::select! {
            done = session.turn(prompt) => done,
            never = keep_alive(server, &work.lease, beat) => never,
        };
        let Done { cost_micro_usd, .. } = done.map_err(|failure| fail(failure.reason))?;
        server
            .heartbeat(
                &work.lease,
                Beat {
                    step: None,
                    cost_micro_usd,
                },
            )
            .await
    }

    async fn prepared(&self, sealed: Option<&Sealed>) -> Result<Prepared> {
        let Some(result) = read_result(&self.repo.dir).await else {
            return Err(fail(MISSING));
        };
        let proofs_apply = self.work.stage == "verify" && self.work.role == "verifier";
        let (true, Some(sealed)) = (proofs_apply, sealed) else {
            return Ok(Prepared::Result(result));
        };
        let recorded = record_proofs(
            self.server,
            &self.work.lease,
            self.repo,
            &self.work.criteria,
            &sealed.head_sha,
        )
        .await?;
        Ok(match recorded {
            Recorded::Problems(problems) => Prepared::Problems(problems),
            Recorded::Refs(refs) => Prepared::Result(with_proof_ids(result, &refs)),
        })
    }

    async fn submit(&self, result: Map<String, Value>, sealed: Option<Sealed>) -> Result<Verdict> {
        let outcome = Outcome::Result {
            result: Value::Object(result),
            sealed,
        };
        self.server.submit(&self.work.lease, outcome).await
    }

    async fn conclude(&mut self, sealed: Option<Sealed>) -> Result<Ended> {
        let verdict = match self.prepared(sealed.as_ref()).await? {
            Prepared::Problems(problems) => Verdict::Refused(problems),
            Prepared::Result(result) => self.submit(result, sealed.clone()).await?,
        };
        let problems = match verdict {
            Verdict::Accepted => return Ok(Ended::Accepted),
            Verdict::Failed => return Ok(Ended::Failed),
            Verdict::Refused(problems) => problems,
        };
        write_problems(self.repo.identity(), &self.repo.dir, &problems).await?;
        self.turn(FIX_PROMPT).await?;
        self.end_agent().await?;
        let result = match self.prepared(sealed.as_ref()).await? {
            Prepared::Problems(problems) => return Err(fail(text_of(&problems))),
            Prepared::Result(result) => result,
        };
        match self.submit(result, sealed).await? {
            Verdict::Accepted => Ok(Ended::Accepted),
            Verdict::Failed => Ok(Ended::Failed),
            Verdict::Refused(problems) => Err(fail(text_of(&problems))),
        }
    }
}

fn text_of(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|p| format!("{}: {}", p.path, p.message))
        .collect::<Vec<_>>()
        .join("; ")
}

async fn keep_alive(server: &dyn Server, lease: &Lease, beat: Duration) -> ! {
    let mut ticker = tokio::time::interval(beat);
    ticker.tick().await;
    loop {
        ticker.tick().await;
        let _ = server.heartbeat(lease, Beat::default()).await;
    }
}

fn clone_options(config: &RunnerConfig, work: &Work, token: &str) -> CloneOptions {
    let checkout = &work.checkout;
    let mut options = CloneOptions::new(
        &checkout.remote,
        &checkout.default_branch,
        token,
        &checkout.branch,
    );
    options.user.clone_from(&checkout.user);
    options.checkout.clone_from(&checkout.from);
    options.parent.clone_from(&config.checkout_parent);
    options
}

fn agent_config(config: &RunnerConfig, work: &Work, repo: &Repo, gateway_url: &str) -> AgentConfig {
    AgentConfig {
        claude_bin: config.claude_bin.clone(),
        hook_exe: config.hook_exe.clone(),
        model: work.model.clone(),
        cwd: repo.dir.clone(),
        home: repo.home.clone(),
        read_only: work.read_only,
        identity: repo.identity(),
        gateway_url: gateway_url.to_owned(),
        gateway_key: work.gateway_key.clone(),
        run_id: work.lease.run_id.to_string(),
        stage: work.stage.clone(),
        timeout: config.turn_timeout,
    }
}

async fn drive(server: &dyn Server, config: &RunnerConfig, work: &Work) -> Result<Ended> {
    let token = server.git_token(&work.lease).await?;
    let mut repo = Repo::clone(&clone_options(config, work, &token), &config.uids).await?;
    let result = drive_in(server, config, work, &mut repo).await;
    repo.cleanup().await;
    result
}

async fn drive_in(
    server: &dyn Server,
    config: &RunnerConfig,
    work: &Work,
    repo: &mut Repo,
) -> Result<Ended> {
    write_context(repo.identity(), &repo.dir, &work.files).await?;
    let Some(gateway_url) = config.gateway_url.as_deref() else {
        return Err(fail("GATEWAY_URL is not set"));
    };
    let agent = agent_config(config, work, repo, gateway_url);
    let mut working = Working {
        server,
        config,
        work,
        repo,
        agent,
        session: None,
        received: Vec::new(),
    };
    let ended = turns(&mut working).await;
    let stopped = working.end_agent().await;
    ended.and_then(|ended| stopped.map(|()| ended))
}

async fn turns(working: &mut Working<'_>) -> Result<Ended> {
    working.pull_comments().await?;
    working.turn(PROMPT).await?;
    for _ in 0..MAX_COMMENT_TURNS {
        if !working.pull_comments().await? {
            break;
        }
        working.turn(COMMENTS_PROMPT).await?;
    }
    working.end_agent().await?;
    let sealed = match seal(working.server, working.work, working.repo).await? {
        Seal::Done(sealed) => sealed,
        Seal::Refused(reason) => return Err(fail(reason)),
    };
    working.conclude(sealed).await
}

/// Works one claimed run to its end. The run is submitted, failed, released or left to its lease.
pub async fn work_run(server: &dyn Server, config: &RunnerConfig, work: Work) -> Ended {
    match drive(server, config, &work).await {
        Ok(ended) => ended,
        Err(RunnerError::LeaseLost(_)) => Ended::Expired,
        Err(RunnerError::Held(_)) => {
            let _ = server.release(&work.lease).await;
            Ended::Released
        }
        Err(RunnerError::Server(reason)) => {
            let _ = server.submit(&work.lease, Outcome::Failed { reason }).await;
            Ended::Failed
        }
    }
}

#[cfg(test)]
mod tests;
