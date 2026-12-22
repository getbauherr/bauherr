use bauherr_core::decisions::{
    Answers, DecisionEntry, DecisionError, Person, answers_problem, asked_of, discard_effects,
    dropped_of, entry_for, events_of, may_decide, with_answers,
};
use bauherr_core::events::{Actor, AppEvent, CloseReason, Stage};
use bauherr_core::fold::fold;
use bauherr_core::lifecycle::{fold_options, next};
use bauherr_core::limits::{NOTE_MAX, js_trim, utf16_len};
use bauherr_core::record::drop::{self, DROP_WRITES, dropped_by};
use bauherr_core::record::guard::{PatchBy, RecordPatch};
use bauherr_core::record::schema::{
    CriterionStatus, Finding, ProposedRelation, RecordField, TicketRecord,
};
use bauherr_core::stages::Effect;
use bauherr_core::state::{FoldOptions, State};
use sqlx::PgConnection;

use super::{Engine, Result, append, lifecycle_config};
use crate::db;
use crate::relations::keep::create_kept;
use crate::relations::parts::unfinished_parts;
use crate::runs::leases::release_live;
use crate::store::StoreError;
use crate::store::events::read_events;
use crate::store::records::{PatchInput, patch_record, read_record};

/// What the owner chose on a card: `ask` and `seq` name the card the owner saw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decision {
    pub ask: String,
    pub choice: String,
    pub seq: u32,
    pub note: Option<String>,
    /// Decision id to the id of the chosen option.
    pub answers: Option<Answers>,
    /// Decision id to the owner's own wording.
    pub own_answers: Option<Answers>,
    /// Indexes of the proposed relations the owner does not keep.
    pub drop_relations: Vec<i64>,
    /// Ids of the criteria `drop-criteria` drops.
    pub criteria: Vec<String>,
}

struct Followup {
    kept: Vec<ProposedRelation>,
    backlog_brief: bool,
    effects: Vec<Effect>,
}

fn invalid<T>(message: String) -> Result<T, DecisionError> {
    Err(DecisionError::InvalidDecision(message))
}

fn owner_patch() -> PatchBy {
    PatchBy {
        stage: Stage::Brief,
        run_id: "owner".to_owned(),
    }
}

fn note_of(entry: &DecisionEntry, decision: &Decision) -> Result<String, DecisionError> {
    let note = decision.note.as_deref().map(js_trim);
    let fits = note.filter(|note| (1..=NOTE_MAX).contains(&utf16_len(note)));
    if (entry.needs_note || decision.note.is_some()) && fits.is_none() {
        return invalid(format!(
            "The note of {} must have 1 to {NOTE_MAX} characters: fix it.",
            decision.choice
        ));
    }
    Ok(fits.unwrap_or_default().to_owned())
}

fn entry_of(
    asked: Option<&str>,
    seq: u32,
    decision: &Decision,
    state: &State,
) -> Result<(DecisionEntry, String), DecisionError> {
    let Some(asked) = asked.filter(|asked| *asked == decision.ask && seq == decision.seq) else {
        return Err(DecisionError::StaleDecision(format!(
            "The ticket is not asking {} ({}): reload and decide again.",
            decision.ask,
            asked.unwrap_or("nothing")
        )));
    };
    let Some(entry) = entry_for(asked, &decision.choice, state) else {
        return invalid(format!(
            "{} is not an option of {asked}: pick one of its options.",
            decision.choice
        ));
    };
    let note = note_of(&entry, decision)?;
    Ok((entry, note))
}

fn answers_of(
    approving: bool,
    decision: &Decision,
    record: &TicketRecord,
) -> Result<Option<(Answers, Answers)>, DecisionError> {
    if !approving {
        if decision.answers.is_none() && decision.own_answers.is_none() {
            return Ok(None);
        }
        return invalid(format!(
            "Only approving a Brief takes answers: leave answers out of {}.",
            decision.choice
        ));
    }
    let options = decision.answers.clone().unwrap_or_default();
    let own = decision.own_answers.clone().unwrap_or_default();
    match answers_problem(record, &options, &own) {
        Some(problem) => invalid(problem),
        None => Ok(Some((options, own))),
    }
}

fn kept_relations(
    approving: bool,
    decision: &Decision,
    record: &TicketRecord,
) -> Result<Vec<ProposedRelation>, DecisionError> {
    let dropped = &decision.drop_relations;
    if !approving {
        if dropped.is_empty() {
            return Ok(Vec::new());
        }
        return invalid(format!(
            "Only approving a Brief drops relations: leave dropRelations out of {}.",
            decision.choice
        ));
    }
    let listed = |at: &i64| usize::try_from(*at).is_ok_and(|at| at < record.relations.len());
    if !dropped.iter().all(listed) {
        return invalid(
            "dropRelations names a relation this Brief does not propose: drop only listed ones."
                .to_owned(),
        );
    }
    let relations = record.relations.iter().enumerate();
    Ok(relations
        .filter(|(at, _)| !dropped.iter().any(|gone| usize::try_from(*gone) == Ok(*at)))
        .map(|(_, relation)| relation.clone())
        .collect())
}

fn sent_back_review(asked: &str, choice: &str, state: &State, note: &str) -> Vec<Effect> {
    if asked != "result" || choice != "send-back" {
        return Vec::new();
    }
    if state.merged {
        return vec![Effect::Reopen];
    }
    let adopted = state.patch.as_ref().filter(|_| state.adopted);
    adopted.map_or_else(Vec::new, |patch| {
        vec![Effect::Review {
            pr: patch.pr,
            body: note.to_owned(),
        }]
    })
}

fn closed_as_done(asked: &str, choice: &str, state: &State) -> Vec<Effect> {
    let done = state.already_done.as_ref();
    let closing = asked == "question:already-done" && choice == "close-as-done";
    done.filter(|_| closing).map_or_else(Vec::new, |done| {
        vec![
            Effect::Question {
                body: format!("Closing as already done by {}: {}", done.by, done.evidence),
            },
            Effect::Close {
                reason: CloseReason::Completed,
            },
        ]
    })
}

async fn patch(
    conn: &mut PgConnection,
    record_id: i64,
    version: i32,
    writes: &[RecordField],
    patch: RecordPatch,
    by: PatchBy,
) -> Result<(), StoreError> {
    let input = PatchInput {
        expected_version: version,
        writes: writes.to_vec(),
        patch,
        by,
    };
    patch_record(conn, record_id, input).await?;
    Ok(())
}

/// Moves the criteria `ids` of the record to its dropped list with the owner's note.
pub async fn drop_criteria(
    conn: &mut PgConnection,
    record_id: i64,
    ids: &[String],
    note: &str,
) -> Result<(), StoreError> {
    let stored = read_record(&mut *conn, record_id).await?;
    let dropped = drop::drop_criteria(&stored.record, ids, note);
    patch(
        conn,
        record_id,
        stored.version,
        &DROP_WRITES,
        dropped,
        dropped_by(),
    )
    .await
}

async fn pass_if_settled(conn: &mut PgConnection, record_id: i64, person: &Person) -> Result<()> {
    let record = read_record(&mut *conn, record_id).await?.record;
    let events = read_events(&mut *conn, record_id).await?;
    let state = fold(events.iter().map(|e| &e.event), FoldOptions::default());
    let live = record.findings.iter().any(Finding::is_live);
    let met = record
        .criteria
        .iter()
        .all(|c| c.status == CriterionStatus::Met);
    let Some(patch) = state.patch.filter(|_| state.stage == Stage::Verify) else {
        return Ok(());
    };
    if !met || live || record.visible {
        return Ok(());
    }
    let passed = AppEvent::VerifyPassed {
        run_id: "dropped-criteria".to_owned(),
        patch_id: patch.id,
        head_sha: patch.head_sha,
    };
    append(conn, record_id, passed, Actor::Owner, Some(&person.id)).await
}

impl Engine {
    async fn decide_locked(
        &self,
        conn: &mut PgConnection,
        record_id: i64,
        person: &Person,
        decision: &Decision,
    ) -> Result<Followup> {
        let config = lifecycle_config(&mut *conn, record_id).await?;
        let stored = read_record(&mut *conn, record_id).await?;
        if !may_decide(person, stored.workspace) {
            return Err(DecisionError::NotAllowedToDecide(format!(
                "Person {} may not decide on record {record_id}: ask a Bauherr of it.",
                person.id
            ))
            .into());
        }
        let record = &stored.record;
        let events = read_events(&mut *conn, record_id).await?;
        let state = fold(events.iter().map(|e| &e.event), fold_options(&config));
        let asked = asked_of(&next(record, &state, &config, &[]), &state);
        let seq = stored.card.as_ref().map_or(0, |card| card.seq);
        let (entry, note) = entry_of(asked.as_deref(), seq, decision, &state)?;
        let asked = asked.unwrap_or_default();
        let choice = decision.choice.as_str();
        if asked == "result" && choice == "accept" {
            let open = unfinished_parts(&mut *conn, record_id).await?;
            if !open.is_empty() {
                let named: Vec<String> = open.iter().map(|number| format!("#{number}")).collect();
                return Err(DecisionError::InvalidDecision(format!(
                    "The parts {} are not Done or closed yet: accept this Result after they are.",
                    named.join(", ")
                ))
                .into());
            }
        }
        let approving = asked == "brief" && choice == "approve";
        let answers = answers_of(approving, decision, record)?;
        let kept = kept_relations(approving, decision, record)?;
        let criteria = dropped_of(choice, &decision.criteria, record)?;
        for event in events_of(&entry, &state, &note, &criteria) {
            append(&mut *conn, record_id, event, Actor::Owner, Some(&person.id)).await?;
        }
        if !criteria.is_empty() {
            drop_criteria(&mut *conn, record_id, &criteria, &note).await?;
            if asked != "result" {
                pass_if_settled(&mut *conn, record_id, person).await?;
            }
        }
        if entry.ends_run {
            release_live(&mut *conn, record_id, self.now(), None).await?;
        }
        if let Some((options, own)) = &answers {
            let decisions = with_answers(record, options, own, self.now());
            let answered = RecordPatch {
                decisions: Some(decisions),
                ..RecordPatch::default()
            };
            let writes = [RecordField::Decisions];
            patch(
                &mut *conn,
                record_id,
                stored.version,
                &writes,
                answered,
                owner_patch(),
            )
            .await?;
        }
        if kept.len() != record.relations.len() {
            let version = read_record(&mut *conn, record_id).await?.version;
            let only = RecordPatch {
                relations: Some(kept.clone()),
                ..RecordPatch::default()
            };
            let writes = [RecordField::Relations];
            patch(&mut *conn, record_id, version, &writes, only, owner_patch()).await?;
        }
        let mut effects = sent_back_review(&asked, choice, &state, &note);
        effects.extend(closed_as_done(&asked, choice, &state));
        effects.extend(discard_effects(Some(&asked), choice, person));
        Ok(Followup {
            kept,
            backlog_brief: asked == "brief" && record.source.backlog,
            effects,
        })
    }

    /// Takes the owner's decision on the card the Ticket shows, then advances it and tells the forge what
    /// follows. A decision on another card than the one shown is refused as stale.
    pub async fn decide(&self, record_id: i64, person: &Person, decision: &Decision) -> Result<()> {
        let followup =
            db::with_record_lock(&self.pool, record_id, async |conn: &mut PgConnection| {
                self.decide_locked(conn, record_id, person, decision).await
            })
            .await?;
        self.advance(record_id).await?;
        if let Some(writer) = &self.forge {
            create_kept(writer, &self.pool, record_id, &followup.kept).await?;
        }
        self.run_effects(record_id, &followup.effects).await?;
        if followup.backlog_brief {
            let parked = {
                let mut conn = self.conn().await?;
                self.outside.parked_near(&mut conn, record_id).await?
            };
            for id in parked {
                self.advance(id).await?;
            }
        }
        Ok(())
    }
}
