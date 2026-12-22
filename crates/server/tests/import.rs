#![allow(clippy::unwrap_used, clippy::expect_used)]

mod import_support;

use std::collections::BTreeMap;

use bauherr_server::import::{self, Failure, ImportError};
use import_support::{OldCopy, rows, source, text};
use sqlx::{PgConnection, PgPool};

const SAME_NAME: [&str; 29] = [
    "workspaces",
    "connections",
    "products",
    "agent_keys",
    "agent_sessions",
    "repositories",
    "ticket_sources",
    "records",
    "events",
    "stage_runs",
    "run_model_cost",
    "attachments",
    "proofs",
    "memory_document_versions",
    "conversations",
    "conversation_messages",
    "conversation_files",
    "request_drafts",
    "retros",
    "retro_messages",
    "mirror_items",
    "mirror_comments",
    "mirror_checks",
    "ticket_relations",
    "repo_instruction_files",
    "release_notes",
    "product_releases",
    "instance_state",
    "human_touches",
];

const EVENT_DIGEST: &str =
    "SELECT md5(string_agg(md5(concat_ws('|', id, workspace_id, record_id, type, actor,
    actor_id, data, created_at, updated_at)), '' ORDER BY id)) FROM events";
const RECORD_DIGEST: &str = "SELECT md5(string_agg(md5(concat_ws('|', id, workspace_id, product_id, source_forge,
    source_repo, source_number::bigint, stage, waiting_on, rank::float8, version::bigint, card, status_comment_id,
    status_comment_hash, parked, pr::bigint, data, created_at, updated_at)), '' ORDER BY id)) FROM records";

fn lines(facts: &[(String, i64)]) -> String {
    let lines: Vec<String> = facts
        .iter()
        .map(|(name, value)| format!("{name}: {value}"))
        .collect();
    lines.join("\n")
}

async fn ids(db: &mut PgConnection, table: &str) -> Option<String> {
    let statement = format!("SELECT string_agg(id::text, ',' ORDER BY id) FROM {table}");
    text(db, &statement).await
}

async fn secrets(db: &mut PgConnection) -> Vec<(String, i64, Option<String>)> {
    sqlx::query_as(
        "SELECT 'gateway_key', id::bigint, gateway_key::text FROM workspaces
         UNION ALL SELECT 'secret', id, secret FROM connections
         UNION ALL SELECT 'webhook_secret', id, webhook_secret FROM connections
         UNION ALL SELECT 'incident_secret', id, incident_secret FROM products
         ORDER BY 1, 2",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test]
async fn the_seed_shortcuts_stop_the_import(pool: PgPool) {
    let mut old = source(&pool, "old").await;
    let Err(ImportError::Refused { problems, failures }) = import::run(&mut old, &pool, None).await
    else {
        panic!("the seeded database holds shapes the strict parsers refuse");
    };

    assert_eq!(problems, Vec::<String>::new());
    let mut shapes: BTreeMap<(&str, &str), usize> = BTreeMap::new();
    for failure in &failures {
        *shapes.entry((&failure.kind, &failure.problem)).or_default() += 1;
    }
    let record = "v: Invalid input: expected 1; goal: Invalid input: expected string, received undefined; \
        criteria: Invalid input: expected array, received undefined; \
        outOfScope: Invalid input: expected array, received undefined; \
        risk: Invalid input: expected object, received undefined; \
        decisions: Invalid input: expected array, received undefined; \
        plan: Invalid input: expected object, received undefined; \
        findings: Invalid input: expected array, received undefined; \
        handoff: Invalid input: expected string, received undefined; \
        result: Invalid input: expected object, received undefined";
    let event = "data.runId: Invalid input: expected string, received undefined; \
        data.patchId: Invalid input: expected string, received undefined";
    assert_eq!(
        shapes,
        BTreeMap::from([(("record", record), 2808), (("verify.changes", event), 3)])
    );
    let events: Vec<i64> = failures
        .iter()
        .filter(|failure| failure.kind != "record")
        .map(|failure| failure.id)
        .collect();
    assert_eq!(events, [2385, 2386, 2387]);
    assert_eq!(rows(&pool, "workspaces").await, 0);
}

#[sqlx::test]
async fn a_repaired_copy_arrives_whole(pool: PgPool) {
    let copy = OldCopy::make(&pool, "whole", "").await;
    let mut old = copy.connect().await;
    let mut new = pool.acquire().await.unwrap();

    let report = import::run(&mut old, &pool, None).await.unwrap();

    for table in SAME_NAME {
        assert_eq!(
            rows(&mut *new, table).await,
            rows(&mut old, table).await,
            "{table}"
        );
        if table != "instance_state" {
            assert_eq!(
                ids(&mut new, table).await,
                ids(&mut old, table).await,
                "{table}"
            );
            let behind = format!(
                "SELECT (nextval(pg_get_serial_sequence('{table}', 'id'))
                   - (SELECT coalesce(max(id), 0) FROM {table}))::text"
            );
            assert_eq!(
                text(&mut *new, &behind).await.as_deref(),
                Some("1"),
                "{table}"
            );
        }
    }
    assert_eq!(
        ids(&mut new, "accounts").await,
        ids(&mut old, "bauherren").await
    );
    let next_account = "SELECT (nextval(pg_get_serial_sequence('accounts', 'id')) - (SELECT max(id) FROM accounts))::text";
    assert_eq!(text(&mut *new, next_account).await.as_deref(), Some("1"));
    assert_eq!(
        text(&mut *new, EVENT_DIGEST).await,
        text(&mut old, EVENT_DIGEST).await
    );
    assert_eq!(
        text(&mut *new, RECORD_DIGEST).await,
        text(&mut old, RECORD_DIGEST).await
    );

    let sealed = secrets(&mut new).await;
    assert_eq!(sealed, secrets(&mut old).await);
    let ciphertexts = sealed
        .iter()
        .filter(|(_, _, value)| {
            value
                .as_deref()
                .is_some_and(|value| value.starts_with("enc:v1:"))
        })
        .count();
    assert_eq!(ciphertexts, 34);

    let passwords =
        "SELECT md5(string_agg(concat_ws('|', id, email, role, password_hash, password_salt), ','
        ORDER BY id)) FROM accounts";
    let hashes = "SELECT md5(string_agg(concat_ws('|', id, lower(email), role, hash, salt), ',' ORDER BY id))
        FROM bauherren WHERE hash LIKE 'pbkdf2-sha256-v1:%'";
    assert_eq!(
        text(&mut *new, passwords).await,
        text(&mut old, hashes).await
    );

    let facts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT 'memberships of scope ' || scope, count(*) FROM memberships GROUP BY scope
         UNION ALL SELECT 'assignments', count(*) FROM assignments
         UNION ALL SELECT 'sessions', count(*) FROM sessions
         UNION ALL SELECT 'personal API keys', count(api_key_hash) FROM accounts
         UNION ALL SELECT 'knowledge chunks', count(*) FROM knowledge_chunks
         UNION ALL SELECT 'indexed commits', count(knowledge_indexed) FROM workspaces
         UNION ALL SELECT 'forge connections with a provider or slug', count(*) FROM connections
           WHERE provider IS NOT NULL OR slug IS NOT NULL
         UNION ALL SELECT 'budgets of 50 USD', count(*) FROM workspaces WHERE budget_micro_usd_30d = 50000000
         UNION ALL SELECT 'priced runs', count(cost_micro_usd) FROM stage_runs
         UNION ALL SELECT 'highest run cost', max(cost_micro_usd) FROM stage_runs
         UNION ALL SELECT 'files of their stated size', count(*) FROM attachments
           WHERE octet_length(content) = byte_size
         UNION ALL SELECT 'pictures that start as a PNG', count(*) FROM attachments
           WHERE substring(content FROM 1 FOR 4) = '\\x89504e47'
         ORDER BY 1",
    )
    .fetch_all(&mut *new)
    .await
    .unwrap();
    insta::assert_snapshot!(lines(&facts), @"
    assignments: 7
    budgets of 50 USD: 22
    files of their stated size: 13
    forge connections with a provider or slug: 0
    highest run cost: 2500000
    indexed commits: 0
    knowledge chunks: 0
    memberships of scope products: 6
    memberships of scope workspace: 10
    personal API keys: 0
    pictures that start as a PNG: 10
    priced runs: 8
    sessions: 0
    ");

    let pictures =
        "SELECT md5(string_agg(replace(encode(content, 'base64'), E'\\n', ''), ',' ORDER BY id))
        FROM attachments";
    let stored = "SELECT md5(string_agg(content, ',' ORDER BY id)) FROM attachments";
    assert_eq!(
        text(&mut *new, pictures).await,
        text(&mut old, stored).await
    );

    insta::assert_snapshot!(report, @"
    table                            old  imported   skipped
    workspaces                        22        22         0
    accounts                          20        20         0
    connections                       27        27         0
    products                          32        32         0
    memberships                       16        16         0
    assignments                        7         7         0
    agent_keys                         0         0         0
    agent_sessions                     4         4         0
    repositories                      11        11         0
    ticket_sources                    27        27         0
    records                         3156      3156         0
    events                          2393      2393         0
    stage_runs                       615       615         0
    run_model_cost                     0         0         0
    attachments                       13        13         0
    proofs                            37        37         0
    memory_document_versions           4         4         0
    conversations                      0         0         0
    conversation_messages              0         0         0
    conversation_files                 0         0         0
    request_drafts                     0         0         0
    retros                             1         1         0
    retro_messages                     1         1         0
    mirror_items                     409       409         0
    mirror_comments                    1         1         0
    mirror_checks                      2         2         0
    ticket_relations                  11        11         0
    repo_instruction_files             4         4         0
    release_notes                      0         0         0
    product_releases                   0         0         0
    instance_state                     1         1         0
    human_touches                      1         1         0
    The import is complete.
    ");

    let mut again = copy.connect().await;
    let second = import::run(&mut again, &pool, None).await.unwrap_err();
    assert_eq!(
        second.to_string(),
        "The target database is not empty: workspaces, accounts, memory_document_versions, instance_state, \
         human_touches hold rows. Import into a fresh database."
    );
    assert_eq!(
        rows(&mut *new, "events").await,
        rows(&mut old, "events").await
    );
}

#[sqlx::test(migrations = false)]
async fn a_target_that_holds_other_tables_is_refused_untouched(pool: PgPool) {
    sqlx::query("CREATE TABLE workspaces (id integer)")
        .execute(&pool)
        .await
        .unwrap();
    let mut old = source(&pool, "old").await;

    let refused = import::run(&mut old, &pool, None).await.unwrap_err();

    assert_eq!(
        refused.to_string(),
        "The target database holds tables that are not the new schema: workspaces. Import into a fresh database."
    );
    let migrations = "SELECT to_regclass('_sqlx_migrations')::text";
    assert_eq!(text(&pool, migrations).await, None);
}

#[sqlx::test(migrations = false)]
async fn a_corrupted_event_stops_the_import_of_a_fresh_database_and_the_next_run_works(
    pool: PgPool,
) {
    let copy = OldCopy::make(
        &pool,
        "corrupted",
        "CREATE TABLE intact AS SELECT id, data FROM events WHERE id = 1;
         UPDATE events SET data = data - 'runId' WHERE id = 1;
         UPDATE records SET data = data || '{\"goal\": 5}' WHERE id = 2;",
    )
    .await;

    let refused = import::run(&mut copy.connect().await, &pool, None)
        .await
        .unwrap_err();
    let ImportError::Refused { problems, failures } = &refused else {
        panic!("{refused}");
    };
    assert_eq!(problems, &Vec::<String>::new());
    assert_eq!(
        failures,
        &[
            Failure {
                id: 1,
                kind: "run.started".to_owned(),
                problem: "data.runId: Invalid input: expected string, received undefined"
                    .to_owned(),
            },
            Failure {
                id: 2,
                kind: "record".to_owned(),
                problem: "goal: Invalid input: expected string, received number".to_owned(),
            },
        ]
    );
    insta::assert_snapshot!(refused, @"
    Nothing was imported.
    2 stored events and records do not pass the strict parser. By type and problem:
      1 x record: goal: Invalid input: expected string, received number
      1 x run.started: data.runId: Invalid input: expected string, received undefined
    Each one:
      event 1 (run.started): data.runId: Invalid input: expected string, received undefined
      record 2 (record): goal: Invalid input: expected string, received number
    ");
    for table in ["workspaces", "accounts", "events", "instance_state"] {
        assert_eq!(rows(&pool, table).await, 0, "{table}");
    }

    copy.change(
        "UPDATE events SET data = intact.data FROM intact WHERE intact.id = events.id;
         UPDATE records SET data = data || '{\"goal\": \"\"}' WHERE id = 2;",
    )
    .await;
    let report = import::run(&mut copy.connect().await, &pool, None)
        .await
        .unwrap();
    let events = report
        .tables
        .iter()
        .find(|count| count.table == "events")
        .unwrap();
    assert_eq!((events.source, events.imported), (2393, 2393));
    assert_eq!(rows(&pool, "events").await, 2393);
}
