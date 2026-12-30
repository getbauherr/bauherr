use chrono::{DateTime, Utc};

use super::FakeOptions;
use super::state::{Counters, Rel, Repo, State, Ticket, rejected};
use crate::text::{parse_relations, render_relations};
use crate::types::{CloseReason, Comment, Issue, IssueRef, IssueState, NewIssue, Result};

fn close_reason_label(reason: CloseReason) -> String {
    let word = match reason {
        CloseReason::Completed => "completed",
        CloseReason::NotPlanned => "not_planned",
        CloseReason::Duplicate => "duplicate",
    };
    format!("bauherr:close-reason:{word}")
}

fn ticket(r: &mut Repo, number: i64) -> Result<&mut Ticket> {
    if r.hidden.contains(&number) {
        return Err(super::state::not_found(format!("no ticket {number}")));
    }
    r.tickets
        .get_mut(&number)
        .ok_or_else(|| super::state::not_found(format!("no ticket {number}")))
}

fn rel_of(options: &FakeOptions, t: &Ticket) -> Rel {
    if !options.body_convention {
        return t.rel.clone();
    }
    let (_, stored) = parse_relations(&t.body);
    Rel {
        parent: stored.parent.and_then(|p| p.parse().ok()),
        blocked_by: stored
            .blocked_by
            .iter()
            .filter_map(|b| b.parse().ok())
            .collect(),
    }
}

fn set_rel(options: &FakeOptions, t: &mut Ticket, rel: Rel, counters: &mut Counters) {
    if options.body_convention {
        let (_, mut stored) = parse_relations(&t.body);
        stored.parent = rel.parent.map(|p| p.to_string());
        stored.blocked_by = rel.blocked_by.iter().map(ToString::to_string).collect();
        t.body = render_relations(&t.body, &stored);
    } else {
        t.rel = rel;
    }
    t.updated_at = counters.now();
}

fn issue_of(repo: &str, t: &Ticket, options: &FakeOptions) -> Issue {
    let rel = rel_of(options, t);
    Issue {
        number: t.number,
        url: format!("https://fake/{repo}/issues/{}", t.number),
        title: t.title.clone(),
        body: parse_relations(&t.body).0,
        state: t.state,
        labels: t.labels.clone(),
        assignees: t.assignees.clone(),
        author: t.author.clone(),
        author_trusted: options.is_trusted(&t.author),
        author_is_bot: options.is_bot(&t.author),
        created_at: t.created_at,
        updated_at: t.updated_at,
        closed_at: t.closed_at,
        close_reason: (t.state == IssueState::Closed)
            .then(|| t.close_reason.unwrap_or(CloseReason::Completed)),
        parent: rel.parent,
        blocked_by: rel.blocked_by,
    }
}

fn tick_label_events(counters: &mut Counters, labels: usize) {
    for _ in 0..labels {
        counters.now();
    }
}

impl State {
    pub fn list_open_issues(&mut self, repo: &str) -> Vec<IssueRef> {
        let r = self.repo(repo);
        r.tickets
            .values()
            .filter(|t| !r.hidden.contains(&t.number) && t.state == IssueState::Open)
            .map(|t| IssueRef {
                number: t.number,
                updated_at: t.updated_at,
            })
            .collect()
    }

    pub fn get_issue(&mut self, repo: &str, number: i64) -> Result<Issue> {
        let (r, _, o) = self.split(repo);
        Ok(issue_of(repo, ticket(r, number)?, o))
    }

    pub fn poll_issues(&mut self, repo: &str, since: Option<DateTime<Utc>>) -> Vec<IssueRef> {
        let r = self.repo(repo);
        let mut changes: Vec<IssueRef> = r
            .tickets
            .values()
            .filter(|t| !r.hidden.contains(&t.number) && since.is_none_or(|s| t.updated_at >= s))
            .map(|t| IssueRef {
                number: t.number,
                updated_at: t.updated_at,
            })
            .collect();
        changes.sort_by_key(|c| c.updated_at);
        changes
    }

    pub fn list_issue_comments(
        &mut self,
        repo: &str,
        number: i64,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Comment>> {
        let t = ticket(self.repo(repo), number)?;
        Ok(t.comments
            .iter()
            .filter(|c| since.is_none_or(|s| c.updated_at >= s))
            .cloned()
            .collect())
    }

    pub fn create_issue(&mut self, repo: &str, author: Option<&str>, new: NewIssue) -> Issue {
        let (r, c, o) = self.split(repo);
        r.issued += 1;
        let number = r.issued;
        tick_label_events(c, new.labels.len());
        let at = c.now();
        let author = author
            .map(str::to_owned)
            .or_else(|| o.user.clone())
            .unwrap_or_else(|| "fake".to_owned());
        let t = Ticket {
            number,
            title: new.title,
            body: new.body,
            state: IssueState::Open,
            labels: new.labels,
            assignees: Vec::new(),
            author,
            created_at: at,
            updated_at: at,
            closed_at: None,
            close_reason: None,
            rel: Rel::default(),
            comments: Vec::new(),
        };
        let issue = issue_of(repo, &t, o);
        r.tickets.insert(number, t);
        issue
    }

    pub fn put_issue(&mut self, repo: &str, issue: Issue) {
        let r = self.repo(repo);
        r.issued = r.issued.max(issue.number);
        r.tickets.entry(issue.number).or_insert_with(|| Ticket {
            number: issue.number,
            title: issue.title,
            body: issue.body,
            state: issue.state,
            labels: issue.labels,
            assignees: issue.assignees,
            author: issue.author,
            created_at: issue.created_at,
            updated_at: issue.updated_at,
            closed_at: issue.closed_at,
            close_reason: issue.close_reason,
            rel: Rel::default(),
            comments: Vec::new(),
        });
    }

    pub fn comment_on_issue(&mut self, repo: &str, number: i64, body: &str) -> Result<Comment> {
        let acting = self.acting_as.clone();
        let (r, c, _) = self.split(repo);
        let t = ticket(r, number)?;
        let at = c.now();
        t.updated_at = at;
        let comment = Comment {
            id: format!("{number}-{}", t.comments.len() + 1),
            author: acting,
            body: body.to_owned(),
            created_at: at,
            updated_at: at,
        };
        t.comments.push(comment.clone());
        Ok(comment)
    }

    pub fn update_issue_comment(
        &mut self,
        repo: &str,
        number: i64,
        comment_id: &str,
        body: &str,
    ) -> Result<Comment> {
        let (r, c, _) = self.split(repo);
        let t = ticket(r, number)?;
        let Some(comment) = t.comments.iter_mut().find(|x| x.id == comment_id) else {
            return Err(super::state::not_found(format!("no comment {comment_id}")));
        };
        body.clone_into(&mut comment.body);
        let at = c.now();
        comment.updated_at = at;
        t.updated_at = at;
        Ok(comment.clone())
    }

    pub fn add_labels(&mut self, repo: &str, number: i64, labels: &[String]) -> Result<()> {
        let (r, c, _) = self.split(repo);
        let t = ticket(r, number)?;
        let added: Vec<String> = labels
            .iter()
            .filter(|l| !t.labels.contains(l))
            .cloned()
            .collect();
        tick_label_events(c, added.len());
        t.labels.extend(added);
        t.updated_at = c.now();
        Ok(())
    }

    pub fn remove_labels(&mut self, repo: &str, number: i64, labels: &[String]) -> Result<()> {
        let (r, c, _) = self.split(repo);
        let t = ticket(r, number)?;
        let before = t.labels.len();
        t.labels.retain(|l| !labels.contains(l));
        tick_label_events(c, before - t.labels.len());
        t.updated_at = c.now();
        Ok(())
    }

    pub fn close_issue(&mut self, repo: &str, number: i64, reason: CloseReason) -> Result<()> {
        let (r, c, o) = self.split(repo);
        let t = ticket(r, number)?;
        t.state = IssueState::Closed;
        t.close_reason = Some(reason);
        if o.body_convention {
            t.labels.push(close_reason_label(reason));
        }
        let at = c.now();
        t.updated_at = at;
        t.closed_at = Some(at);
        Ok(())
    }

    pub fn reopen_issue(&mut self, repo: &str, number: i64) -> Result<()> {
        let (r, c, _) = self.split(repo);
        let t = ticket(r, number)?;
        let stale = close_reason_label(t.close_reason.unwrap_or(CloseReason::Completed));
        t.labels.retain(|l| *l != stale);
        t.state = IssueState::Open;
        t.close_reason = None;
        t.closed_at = None;
        t.updated_at = c.now();
        Ok(())
    }

    pub fn add_sub_issue(&mut self, repo: &str, parent: i64, child: i64) -> Result<()> {
        let (r, c, o) = self.split(repo);
        ticket(r, parent)?;
        let t = ticket(r, child)?;
        let rel = rel_of(o, t);
        if rel.parent.is_some() {
            return Err(rejected("Sub issue may only have one parent", 422));
        }
        set_rel(
            o,
            t,
            Rel {
                parent: Some(parent),
                ..rel
            },
            c,
        );
        Ok(())
    }

    pub fn remove_sub_issue(&mut self, repo: &str, parent: i64, child: i64) -> Result<()> {
        let (r, c, o) = self.split(repo);
        let t = ticket(r, child)?;
        let rel = rel_of(o, t);
        if rel.parent == Some(parent) {
            set_rel(
                o,
                t,
                Rel {
                    parent: None,
                    ..rel
                },
                c,
            );
        }
        Ok(())
    }

    pub fn add_blocked_by(&mut self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        let (r, c, o) = self.split(repo);
        ticket(r, blocker)?;
        let t = ticket(r, number)?;
        let mut rel = rel_of(o, t);
        if rel.blocked_by.contains(&blocker) {
            return Err(rejected("already blocked", 422));
        }
        rel.blocked_by.push(blocker);
        set_rel(o, t, rel, c);
        Ok(())
    }

    pub fn remove_blocked_by(&mut self, repo: &str, number: i64, blocker: i64) -> Result<()> {
        let (r, c, o) = self.split(repo);
        let t = ticket(r, number)?;
        let mut rel = rel_of(o, t);
        if rel.blocked_by.contains(&blocker) {
            rel.blocked_by.retain(|b| *b != blocker);
            set_rel(o, t, rel, c);
        }
        Ok(())
    }

    pub fn assign(&mut self, repo: &str, number: i64, login: &str) -> Result<()> {
        if !self.options.users().iter().any(|u| u == login) {
            return Err(rejected(format!("claim failed: {login} unknown"), 422));
        }
        let (r, c, _) = self.split(repo);
        let t = ticket(r, number)?;
        if !t.assignees.iter().any(|a| a == login) {
            t.assignees.push(login.to_owned());
        }
        t.updated_at = c.now();
        Ok(())
    }

    pub fn hide_ticket(&mut self, repo: &str, number: i64, hidden: bool) {
        let r = self.repo(repo);
        if hidden {
            r.hidden.insert(number);
        } else {
            r.hidden.remove(&number);
        }
    }

    pub fn issues(&mut self, repo: &str) -> Vec<Issue> {
        let (r, _, o) = self.split(repo);
        r.tickets
            .values()
            .filter(|t| !r.hidden.contains(&t.number))
            .map(|t| issue_of(repo, t, o))
            .collect()
    }
}
