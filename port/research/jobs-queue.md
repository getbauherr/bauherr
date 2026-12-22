# Jobs queue, schedules, child processes (Rust, Postgres only)

Verified 2026-12-22 against crates.io API and upstream READMEs.

## Decision

| Need | Pick | Version | Why | Rejected |
|---|---|---|---|---|
| Queue | Hand-written: one table, `FOR UPDATE SKIP LOCKED`, `LISTEN/NOTIFY` wakeup, lease + heartbeat | sqlx 0.9.1 (2026-11-18) | ~150 lines. Jobs run 30+ min, so lease/heartbeat/reclaim and cancel must tie to our own `runs` rows. No second schema to learn. | see below |
| Wakeup | `sqlx::postgres::PgListener` | in sqlx | Built in. Add 5s poll fallback (NOTIFY is lossy on reconnect). | extra crate |
| Cron | `croner` + one tokio loop; schedule rows in DB | croner 5.1.0 (2026-12-17) | Tiny, maintained, tz aware. Due-ness via `UPDATE ... next_run_at` in same claim tx, so multi-instance safe. | tokio-cron-scheduler 0.15.1 (last release 2025-10, in-memory state, own job store abstraction), `cron` 0.17.0 (fine, no tz-DST edge niceties; croner preferred) |
| Child process | `tokio::process` + `process-wrap` for group kill | tokio 1.55.0 (2026-12-20), process-wrap 11.1.0 (2026-12-09) | `kill_on_drop` kills only the direct child; the agent spawns grandchildren (node, git, shells). Process group + `killpg` fixes that. Successor of command-group (dead since 2023). | `command-group` 5.0.1 (unmaintained), raw `nix::killpg` (works, more unsafe-adjacent glue), `pre_exec` setsid |
| Cancel / timeout | `tokio_util::sync::CancellationToken` + `tokio::time::timeout` | tokio-util 0.7.20 (2026-10-09) | Standard. One token per run, child of a process-wide shutdown token. | custom flags |
| Line streaming | `BufReader::lines()` (tokio) | tokio | Enough. Do not add tokio-stream. | tokio-stream 0.1.19 |

### Crate comparison (queue)

| Crate | Latest stable | Last release | Maintained | Fit |
|---|---|---|---|---|
| graphile_worker | 0.15.0 | 2026-11-24 | yes, active; sqlx ^0.9 | Best crate option. Has retries, delayed, priority, named queues (serial per queue), job_key (unique/replace), cron, graceful shutdown, optional heartbeat dead-worker recovery, NOTIFY. Gaps: queue concurrency is "1 at a time per queue" not N; Node-compatible schema in `graphile_worker` schema we cannot shape; lock expiry defaults are hours (fine for 30 min but orphan recovery needs the optional heartbeat flag); no cancel of a running job. Fallback if hand-written is rejected. |
| apalis (+apalis-postgres) | 1.5.0 / apalis-postgres 1.3.0 | 2026-12-19 / 12-20 | yes, very active, 1.x just stabilized | Generic framework (tower middleware, storage backends, apalis-cron 1.5.0, apalis-workflow). Most deps and abstraction; Postgres backend is the youngest part; `apalis-sql` 0.7.4 is the legacy line. Overkill for one queue. |
| pgmq | 0.33.7 | 2026-09-14 | yes | Needs the pgmq Postgres extension or its SQL install; message queue (visibility timeout), no scheduling/cron/uniqueness. sqlx ^0.8 = version clash. |
| sqlxmq | 0.6.0 | 2025-05-25 | slow (>1 yr) | Nice features (keepalive, checkpoints, channels, concurrency min/max). sqlx ^0.8 = cannot share sqlx 0.9. |
| underway | 0.2.0 | 2025-07-16 (README newer on main, unreleased) | low activity, 0.x | Workflows + cron + heartbeats. sqlx ^0.8 clash, 27k downloads. |
| fang | 0.11.0 | 2026-07-02 | yes, small | Multi-backend (sqlx/diesel), less used. |

sqlx 0.8 vs 0.9: crates pinning ^0.8 cannot share a pool/type with our sqlx 0.9 (links conflict on `sqlite`/native libs, duplicate types). Only graphile_worker and apalis-postgres are on 0.9.

## Why hand-written is the simplest correct thing

- Bauherr has one workload: "run an agent step, up to hours, stream logs, cancellable, resumable after crash". Needed from a queue: claim, lease, reclaim, cancel, per-queue cap, unique key. That is one table and four queries.
- Crates add a schema and semantics (retry policy, lock expiry) we would work around for cancel and heartbeat anyway.
- Correctness lives in 3 SQL statements (claim, heartbeat, reclaim). All are well known.

## Schema

```sql
CREATE TABLE jobs (
  id            bigserial PRIMARY KEY,
  queue         text        NOT NULL,                  -- 'runner', 'sync', 'maintenance'
  kind          text        NOT NULL,
  payload       jsonb       NOT NULL DEFAULT '{}',
  unique_key    text,                                  -- dedupe while not finished
  state         text        NOT NULL DEFAULT 'queued', -- queued|running|done|failed|cancelled
  run_at        timestamptz NOT NULL DEFAULT now(),
  attempts      int         NOT NULL DEFAULT 0,
  max_attempts  int         NOT NULL DEFAULT 3,
  lease_until   timestamptz,                           -- set while running
  worker_id     uuid,
  last_error    text,
  created_at    timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX jobs_claim ON jobs (queue, run_at) WHERE state = 'queued';
CREATE UNIQUE INDEX jobs_unique ON jobs (queue, unique_key)
  WHERE unique_key IS NOT NULL AND state IN ('queued','running');

CREATE TABLE schedules (
  name text PRIMARY KEY, cron text NOT NULL, tz text NOT NULL DEFAULT 'UTC',
  queue text NOT NULL, kind text NOT NULL, payload jsonb NOT NULL DEFAULT '{}',
  next_run_at timestamptz NOT NULL
);
```

## Sketches

Enqueue (+ wake workers; NOTIFY is transactional, delivered on commit):

```rust
sqlx::query("INSERT INTO jobs (queue, kind, payload, unique_key, run_at)
             VALUES ($1,$2,$3,$4, COALESCE($5, now())) ON CONFLICT DO NOTHING")
    .bind(queue).bind(kind).bind(payload).bind(key).bind(run_at)
    .execute(&mut *tx).await?;
sqlx::query("SELECT pg_notify('jobs', $1)").bind(queue).execute(&mut *tx).await?;
```

Claim (one statement; per-queue concurrency is a worker-side semaphore, global cap is optional `AND (SELECT count(*) FROM jobs WHERE queue=$1 AND state='running') < $3`):

```rust
let job: Option<Job> = sqlx::query_as(
 "UPDATE jobs SET state='running', attempts=attempts+1, worker_id=$2,
         lease_until = now() + interval '60 seconds'
  WHERE id = (SELECT id FROM jobs
              WHERE queue=$1 AND state='queued' AND run_at <= now()
              ORDER BY run_at, id
              FOR UPDATE SKIP LOCKED LIMIT 1)
  RETURNING *")
  .bind(queue).bind(worker_id).fetch_optional(&pool).await?;
```

Worker loop (wake on NOTIFY or 5 s tick, bounded by semaphore):

```rust
let mut l = PgListener::connect_with(&pool).await?;   // auto-reconnects
l.listen("jobs").await?;
let sem = Arc::new(Semaphore::new(cap));
loop {
    let permit = sem.clone().acquire_owned().await?;
    while let Some(job) = claim(&pool, queue, worker_id).await? {
        tokio::spawn(run_job(pool.clone(), job, shutdown.child_token(), permit));
        break; // one permit per job; re-acquire at loop top
    }
    tokio::select! {
        _ = l.recv() => {}, _ = tokio::time::sleep(Duration::from_secs(5)) => {},
        _ = shutdown.cancelled() => break,
    }
}
```

Heartbeat + orphan reclaim:

```rust
// inside run_job: renew every 20 s; if 0 rows updated, lease was lost -> cancel the token
UPDATE jobs SET lease_until = now() + interval '60 seconds'
 WHERE id=$1 AND worker_id=$2 AND state='running'

// reclaimer, every 30 s (any instance; idempotent):
UPDATE jobs SET state = CASE WHEN attempts >= max_attempts THEN 'failed' ELSE 'queued' END,
                last_error = 'lease expired', worker_id = NULL, lease_until = NULL
 WHERE state='running' AND lease_until < now()
```

Finish: `UPDATE ... SET state='done'|'queued' (run_at = now() + backoff)|'failed' WHERE id=$1 AND worker_id=$2` (the worker_id guard stops a zombie from overwriting a reclaimed job). Cancel from UI: set `state='cancelled'`; heartbeat sees it and triggers the token.

Cron (single loop, any instance, DB decides who fires):

```rust
use croner::Cron;
loop {
    let mut tx = pool.begin().await?;
    let due: Vec<Schedule> = sqlx::query_as(
        "SELECT * FROM schedules WHERE next_run_at <= now() FOR UPDATE SKIP LOCKED").fetch_all(&mut *tx).await?;
    for s in due {
        enqueue(&mut tx, &s.queue, &s.kind, &s.payload, Some(&format!("{}@{}", s.name, s.next_run_at))).await?; // unique_key = no double fire
        let next = Cron::from_str(&s.cron)?.find_next_occurrence(&Utc::now(), false)?;
        sqlx::query("UPDATE schedules SET next_run_at=$2 WHERE name=$1").bind(&s.name).bind(next).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    tokio::time::sleep(Duration::from_secs(15)).await;
}
```

Missed ticks while down: fires once on start (next_run_at in the past), then jumps to the next future occurrence. Good for sync/cleanup jobs; no catch-up storm.

Child process (agent runner, 30+ min):

```rust
use process_wrap::tokio::{CommandWrap, ProcessGroup, KillOnDrop};
use tokio::io::{AsyncBufReadExt, BufReader};

let mut child = CommandWrap::with_new("bauherr-runner", |c| {
        c.args(args).envs(env).current_dir(wd)
         .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    })
    .wrap(ProcessGroup::leader())   // grandchildren die with it
    .wrap(KillOnDrop)               // last-resort on panic/abort
    .spawn()?;

let mut out = BufReader::new(child.stdout().take().unwrap()).lines();
let mut err = BufReader::new(child.stderr().take().unwrap()).lines();
let status = loop {
    tokio::select! {
        Ok(Some(l)) = out.next_line() => sink.line(Stream::Out, l).await?,
        Ok(Some(l)) = err.next_line() => sink.line(Stream::Err, l).await?,
        s = Box::into_pin(child.wait()) => break s?,           // wait() is boxed in process-wrap
        _ = cancel.cancelled() => { terminate(&mut child).await; return Err(Cancelled) }
        _ = &mut deadline => { terminate(&mut child).await; return Err(TimedOut) }
    }
};
// drain remaining lines after exit before reading the status as final (see pitfalls)

async fn terminate(c: &mut Box<dyn ChildWrapper>) {
    let _ = c.signal(libc::SIGTERM);                         // whole group
    if tokio::time::timeout(Duration::from_secs(10), Box::into_pin(c.wait())).await.is_err() {
        let _ = Box::into_pin(c.kill()).await;               // SIGKILL group, then reap
    }
}
```

Verify exact method names (`stdout()`, `signal`, boxed futures) against docs.rs for process-wrap 11.1.0 when coding; the API shape above is from the README and source of 11.1.0, not compiled.

If you want zero extra crates: `tokio::process::Command::process_group(0)` (stable) + `libc::killpg(pid, SIGTERM)` in one 5-line `unsafe` helper. process-wrap is the safer boring choice.

## Pitfalls

- NOTIFY is not durable. Always keep the poll fallback; do not trust it for correctness. PgListener reconnects but drops notifications meanwhile.
- Do not hold a row lock for the job duration. Claim = short tx that flips state; the lease carries ownership. `FOR UPDATE SKIP LOCKED` is only for the claim.
- Heartbeat must run on its own task, not inside the job future that may block on I/O. Lease 60 s, renew 20 s; losing the lease must cancel the child.
- Guard every state write with `worker_id = $me`; otherwise a paused-then-resumed zombie overwrites a reclaimed job. Attempt counters increment at claim, not at failure, so crash loops are bounded.
- Postgres pool: LISTEN needs one dedicated connection; heartbeats need their own capacity so a saturated pool cannot starve renewals (reserve connections, or give heartbeats a small separate pool).
- Do not use PgBouncer transaction pooling with LISTEN.
- `kill_on_drop` only signals the direct child and does not wait; a dropped `Child` leaves a zombie until tokio reaps it. Always `terminate()` explicitly on cancel; treat KillOnDrop as backstop.
- Process group kill does not catch children that call `setsid`/`setpgid` themselves (e.g. some daemons, docker CLI). For agent sandboxes consider a cgroup/container if that matters. Out of scope here.
- Read both pipes concurrently, or a full stderr pipe (64 KiB) deadlocks the child. After exit, drain stdout/stderr to EOF before marking the job done or last lines are lost.
- `lines()` has no max line length: a runner printing a huge single JSON line grows memory. Use `tokio_util::codec::LinesCodec::new_with_max_length` if the runner output is untrusted-size, or keep the runner protocol line-bounded.
- Batch log writes (e.g. flush every 200 ms or 50 lines) instead of one INSERT per line.
- Graceful shutdown: on SIGTERM cancel the shutdown token, SIGTERM children, wait up to N s, leave the row `running`; the reclaimer on the next instance requeues after lease expiry (or set `state='queued'` immediately for jobs you own). Jobs must be idempotent/resumable: at-least-once.
- Cron time zones: store tz name, compute with chrono-tz via croner; never use local server time.
- Unique jobs: the partial unique index only blocks while queued/running. Finished jobs with the same key may be re-enqueued; encode a time bucket in the key if you need "once per hour".
- Windows is not a target (JobObject differs); Linux/macOS only. Note this in README.
- sqlx 0.9: do not add any crate that pins sqlx ^0.8 (sqlxmq, underway, pgmq) next to it.

## If we change our mind

Swap the hand-written queue for `graphile_worker 0.15.0` (sqlx 0.9 compatible, cron and job_key built in, enable heartbeat recovery). Keep our `runs` table and cancellation outside it. Do not pick apalis for one queue.
