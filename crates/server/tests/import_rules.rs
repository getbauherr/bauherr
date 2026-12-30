#![allow(clippy::unwrap_used, clippy::expect_used)]

mod import_support;

use bauherr_server::config::{Keys, Secret};
use bauherr_server::import::{self, ImportError};
use bauherr_server::secrets;
use import_support::{OldCopy, rows};
use sqlx::PgPool;

const BROKEN_RULES: &str = "
    UPDATE products SET slug = 'acme-web' WHERE id = 2;
    UPDATE products SET slug = 'Bad Slug' WHERE id = 4;
    INSERT INTO ticket_sources (id, workspace_id, repo, product_id, connection_id) VALUES (900, 1, 'acme/web', 1, 1);
    INSERT INTO bauherren (id, email, role) VALUES (900, 'E2E@example.test', 'bauherr');
    UPDATE bauherren SET oidc_subject = 'sub-1' WHERE id IN (2, 3);
    INSERT INTO product_releases (id, workspace_id, product_id, version, sha, state, steps, tickets)
      VALUES (1, 6, 8, '1.0.0', 'a', 'running', '[]', '[]'), (2, 6, 8, '1.0.1', 'b', 'failed', '[]', '[]'),
        (3, 6, 8, '0.9.0', 'c', 'done', '[]', '[]');
    INSERT INTO connections (id, workspace_id, name, kind, provider) VALUES (900, 1, 'No slug', 'llm-provider', 'openai');
    INSERT INTO run_model_cost (id, run_id, model, day) VALUES (1, 603, 'm', 'yesterday'), (2, 603, 'm', '2026-13-45');
    UPDATE records SET stage = 'limbo' WHERE id = 1;
    UPDATE events SET workspace_id = 6 WHERE id = 1;
    UPDATE attachments SET content = 'not base64!' WHERE id = 1;
    UPDATE attachments SET content = content || 'A' WHERE id = 2;
    UPDATE connections SET webhook_secret = 'plain' WHERE id = 4;
    INSERT INTO bauherren_assignments (id, _order, _parent_id, workspace_id, scope) VALUES ('second', 2, 10, 1, 'workspace');
    INSERT INTO agent_keys (id, owner_id, label, key_hash, prefix, workspace_id) VALUES (1, 1, 'laptop', 'hash-1', 'bha_abc', 5);
    UPDATE agent_sessions SET owner_id = 1, client_key = 'key-1:builder' WHERE id = 1;
    UPDATE agent_sessions SET owner_id = 1, client_key = 'key-1:builder', workspace_id = NULL, agent_key_id = 1 WHERE id = 2;
    UPDATE records SET workspace_id = NULL, source_number = 1001 WHERE id = 20;
    UPDATE mirror_items SET workspace_id = NULL, number = 1001 WHERE id = 2;
    UPDATE repo_instruction_files SET workspace_id = NULL, path = 'AGENTS.md' WHERE id = 2;
    UPDATE memory_document_versions SET workspace_id = 1 WHERE id = 1;
    UPDATE memory_document_versions SET scope = 'workspace' WHERE id = 2;
    UPDATE records SET source_number = 30000000000 WHERE id = 30;
    UPDATE stage_runs SET attempt = -1, cost_usd = 'NaN' WHERE id = 603;
    UPDATE workspaces SET budget_usd30d = -1 WHERE id = 2;
    UPDATE bauherren SET login_attempts = -2 WHERE id = 4;
";

const REFERENCES_TO_SKIPPED_ROWS: &str = "
    UPDATE products SET workspace_id = NULL WHERE id = 7;
    INSERT INTO conversations (id, workspace_id, title) VALUES (1, 6, 'A request'), (3, NULL, 'Orphan');
    INSERT INTO conversation_messages (id, conversation_id, role, text) VALUES (2, 3, 'user', 'Lost');
    INSERT INTO conversation_files (id, conversation_id, message_id, name, content_type, byte_size)
      VALUES (1, 1, 2, 'note.txt', 'text/plain', 5);
    INSERT INTO request_drafts (id, conversation_id, product_id, state, data, record_id, created_by)
      VALUES (1, 1, 8, 'open', '{}', 1, 'e2e@example.test');
    UPDATE attachments SET record_id = 1 WHERE id = 10;
";

const LEGACY_SHAPES: &str = r#"
    UPDATE products SET workspace_id = NULL WHERE id = 7;
    UPDATE connections SET secret = 'plain-token', webhook_secret = '' WHERE id = 1;
    UPDATE connections SET webhook_secret = 'plain-hook' WHERE id = 4;
    UPDATE workspaces SET gateway_key = 'plain-gateway', knowledge_connection_id = 1, knowledge_repo = 'acme/knowledge',
      knowledge_indexed = '{"acme/knowledge": "abc"}', budget_usd30d = 12.5, budget_unit = NULL, model_by_tier = NULL
      WHERE id = 1;
    UPDATE products SET incident_secret = 'plain-incident', executor = NULL, release_mode = NULL, risk_areas = NULL,
      path_sets = NULL, intake_excluded_labels = NULL, deploy_wait_minutes = NULL, outside_issues_per_day = NULL,
      reporter_remind_days = NULL, reporter_silent_days = NULL, backlog_brief_limit = NULL, auto_close = NULL,
      auto_accept = NULL, auto_accept_max_send_back = NULL, incident_intake = NULL WHERE id = 1;
    UPDATE bauherren SET email = upper(email), login_attempts = NULL WHERE id = 2;
    INSERT INTO agent_keys (id, owner_id, label, key_hash, prefix, workspace_id) VALUES (1, 1, 'laptop', 'hash-1', 'bha_abc', 6);
    UPDATE agent_sessions SET capacity = 9, agent_key_id = 1 WHERE id = 1;
    UPDATE agent_sessions SET capacity = 0 WHERE id = 2;
    UPDATE agent_sessions SET workspace_id = NULL, agent_key_id = 1 WHERE id = 3;
    UPDATE agent_sessions SET workspace_id = NULL WHERE id = 4;
    UPDATE stage_runs SET cost_usd = 0.1234567, input_tokens = 1200.4, attempt = 2 WHERE id = 603;
    INSERT INTO run_model_cost (id, run_id, model, connection, day, requests, failed, cost, input_tokens, output_tokens)
      VALUES (1, 603, 'claude-opus-5-5', 'anthropic', '2026-12-01', 3, 1, 0.000001, 10, 20);
    UPDATE attachments SET byte_size = byte_size + 1 WHERE id = 1;
    INSERT INTO conversations (id, workspace_id, title, record_id)
      VALUES (1, 6, 'A request', NULL), (2, NULL, 'Ticket 74 steering', 74), (3, NULL, 'Orphan', NULL),
        (4, 5, 'Elsewhere', 74);
    INSERT INTO conversation_messages (id, conversation_id, role, text) VALUES (1, 1, 'user', 'Hello'), (2, 3, 'user', 'Lost');
    INSERT INTO conversation_files (id, conversation_id, message_id, name, content_type, byte_size, content)
      VALUES (1, 2, NULL, 'note.txt', 'text/plain', 5, E'aGVs\nbG8=');
    INSERT INTO request_drafts (id, conversation_id, product_id, state, data, issue_number, created_by)
      VALUES (1, 1, 8, 'open', '{}', 12, 'e2e@example.test');
    INSERT INTO product_releases (id, product_id, version, sha, state, steps, tickets) VALUES (1, 8, '1.0.0', 'abc', 'done', '[]', '[]');
    INSERT INTO release_notes (id, product_id, version, items, internal_count, generated_at) VALUES (1, 8, 'unreleased', '[]', 2, now());
    INSERT INTO instance_state (key, value) VALUES ('prices', NULL);
    INSERT INTO human_touches (id, kind, actor, at, created_at) VALUES (2, NULL, NULL, NULL, '2026-11-01T00:00:00Z');
    INSERT INTO connections (id, workspace_id, name, kind, provider, slug, base_url, aws_region, config)
      VALUES (100, 1, 'Mistral', 'llm-provider', 'openai', 'mistral', 'https://llm.example', 'eu-central-1',
          '{"provider": "mistral", "awsRegion": "eu-west-1"}'),
        (101, 1, 'Default', 'llm-provider', NULL, 'anthropic', NULL, NULL, NULL);
"#;

#[sqlx::test]
async fn rows_that_break_a_rule_of_the_new_schema_are_all_named(pool: PgPool) {
    let copy = OldCopy::make(&pool, "rules", BROKEN_RULES).await;

    let refused = import::run(&mut copy.connect().await, &pool, None)
        .await
        .unwrap_err();

    insta::assert_snapshot!(refused, @"
    Nothing was imported.
    The old data breaks rules of the new schema (26):
      accounts 1, 900 have the same email once it is lower case: 'e2e@example.test'
      accounts 2, 3 have the same oidc_subject 'sub-1'
      accounts 4: login_attempts is -2, the new column holds 0 to 2147483647
      agent_sessions 1, 2 share the client key 'key-1:builder' of account 1 in Workspace 5
      attachments 1: the content is not base64
      attachments 2: the content is not base64
      connections 900: an LLM provider needs a slug of a-z, 0-9 and -, found NULL
      events 1: workspace_id is 6, its parent is in Workspace 5
      memberships: account 10 has the scopes products, workspace in Workspace 1
      memory_document_versions 1: scope is 'factory', so workspace_id must be empty, found 1
      memory_document_versions 2: scope is 'workspace', so product_id must be empty, found 21
      mirror_items 1, 2 are the same item acme/app#1001 in Workspace 5
      product_releases 1, 2 are open release runs of Product 8
      products 1, 2 share the slug 'acme-web' in Workspace 1
      products 4: the slug 'Bad Slug' has other characters than a-z, 0-9 and -
      records 19, 20 are the same ticket github acme/app#1001 in Workspace 6
      records 1: stage is 'limbo'
      records 30: source_number is 30000000000, the new column holds -2147483648 to 2147483647
      repo_instruction_files 1, 2 are the same file acme/app:AGENTS.md of Product 21
      run_model_cost 1: day 'yesterday' is not a date
      run_model_cost 2: day '2026-13-45' is not a date
      stage_runs 603: attempt is -1, the new column holds 0 to 2147483647
      stage_runs 603: cost_micro_usd is NaN, the new column holds -9223372036854775808 to 9223372036854775807
      ticket_sources 1, 900 read the repository 'acme/web' through Connection 1
      workspaces 2: budget_micro_usd_30d is -1000000, the new column holds 0 to 9223372036854775807
      connections.webhook_secret of row 4 is stored unencrypted: set ENCRYPTION_KEY or ENCRYPTION_KEY_FILE so that the import can seal it
    ");
    assert_eq!(rows(&pool, "workspaces").await, 0);
}

#[sqlx::test]
async fn a_reference_to_a_row_that_is_not_imported_is_named(pool: PgPool) {
    let copy = OldCopy::make(&pool, "references", REFERENCES_TO_SKIPPED_ROWS).await;

    let refused = import::run(&mut copy.connect().await, &pool, None)
        .await
        .unwrap_err();

    insta::assert_snapshot!(refused, @"
    Nothing was imported.
    The old data breaks rules of the new schema (3):
      conversation_files 1: message_id points at row 2, which is not imported
      proofs 37: attachment_id points at row 10, which is not imported
      request_drafts 1: record_id points at row 1, which is not imported
    ");
    assert_eq!(rows(&pool, "workspaces").await, 0);
}

#[sqlx::test]
async fn a_row_only_the_new_schema_refuses_rolls_everything_back(pool: PgPool) {
    let copy = OldCopy::make(
        &pool,
        "refused",
        "DROP INDEX workspaces_slug_idx;
         UPDATE workspaces SET slug = 'twice' WHERE id IN (1, 2);",
    )
    .await;

    let refused = import::run(&mut copy.connect().await, &pool, None)
        .await
        .unwrap_err();

    insta::assert_snapshot!(
        refused,
        @r#"workspaces could not be copied: duplicate key value violates unique constraint "workspaces_slug_key". Key (slug)=(twice) already exists."#
    );
    for table in ["workspaces", "accounts", "records", "events"] {
        assert_eq!(rows(&pool, table).await, 0, "{table}");
    }
}

#[sqlx::test]
async fn legacy_shapes_are_repaired_on_the_way(pool: PgPool) {
    let copy = OldCopy::make(&pool, "legacy", LEGACY_SHAPES).await;
    let key = Secret::new("the encryption key");
    let keys = Keys {
        secret_key: Secret::new(""),
        encryption_key: key.clone(),
    };
    sqlx::query("UPDATE connections SET secret = $1 WHERE id = 2")
        .bind(secrets::encrypt(&keys, "sealed before").unwrap())
        .execute(&mut copy.connect().await)
        .await
        .unwrap();

    let without_key = import::run(&mut copy.connect().await, &pool, None)
        .await
        .unwrap_err();
    let ImportError::Refused { problems, .. } = without_key else {
        panic!("{without_key}");
    };
    insta::assert_debug_snapshot!(problems, @r#"
    [
        "connections.secret of row 1 is stored unencrypted: set ENCRYPTION_KEY or ENCRYPTION_KEY_FILE so that the import can seal it",
        "connections.webhook_secret of row 4 is stored unencrypted: set ENCRYPTION_KEY or ENCRYPTION_KEY_FILE so that the import can seal it",
        "products.incident_secret of row 1 is stored unencrypted: set ENCRYPTION_KEY or ENCRYPTION_KEY_FILE so that the import can seal it",
        "workspaces.gateway_key of row 1 is stored unencrypted: set ENCRYPTION_KEY or ENCRYPTION_KEY_FILE so that the import can seal it",
    ]
    "#);

    let another = Secret::new("another key");
    let with_another = import::run(&mut copy.connect().await, &pool, Some(&another))
        .await
        .unwrap_err();
    insta::assert_snapshot!(with_another, @"
    Nothing was imported.
    The old data breaks rules of the new schema (1):
      ENCRYPTION_KEY opens none of the 31 encrypted secrets of the old database: pass the key they were sealed with, or the server cannot read the secrets this import seals
    ");
    assert_eq!(rows(&pool, "workspaces").await, 0);

    let report = import::run(&mut copy.connect().await, &pool, Some(&key))
        .await
        .unwrap();

    assert_eq!(report.sealed, 4);
    assert_eq!(
        report.notes,
        [
            "agent_sessions 1: stays in Workspace 5, its agent key is in Workspace 6",
            "attachments 1: byte_size says 12178, the content holds 12177 bytes",
            "conversations 4: stays in Workspace 5, its record is in Workspace 6",
        ]
    );
    let skipped: Vec<String> = report
        .tables
        .iter()
        .filter(|count| count.source != count.imported)
        .map(|count| format!("{}: {}", count.table, count.source - count.imported))
        .collect();
    insta::assert_snapshot!(skipped.join("\n"), @"
    products: 1
    assignments: 2
    agent_sessions: 1
    ticket_sources: 1
    records: 18
    events: 112
    stage_runs: 48
    conversations: 1
    conversation_messages: 1
    mirror_items: 18
    ");

    let sealed: Vec<(String,)> = sqlx::query_as(
        "SELECT gateway_key FROM workspaces WHERE id = 1
         UNION ALL SELECT secret FROM connections WHERE id = 1
         UNION ALL SELECT webhook_secret FROM connections WHERE id = 4
         UNION ALL SELECT incident_secret FROM products WHERE id = 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let opened: Vec<String> = sealed
        .iter()
        .map(|(stored,)| secrets::decrypt(&keys, stored).unwrap())
        .collect();
    assert_eq!(
        opened,
        [
            "plain-gateway",
            "plain-token",
            "plain-hook",
            "plain-incident"
        ]
    );

    let facts: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT 'webhook secret that was empty', webhook_secret FROM connections WHERE id = 1
         UNION ALL SELECT 'workspace 1', concat_ws(' ', knowledge_connection_id, knowledge_repo,
           coalesce(knowledge_indexed::text, 'not indexed'),
           budget_micro_usd_30d, budget_unit, model_by_tier) FROM workspaces WHERE id = 1
         UNION ALL SELECT 'product 1', concat_ws(' ', executor, release_mode, risk_areas, path_sets,
           intake_excluded_labels, deploy_wait_minutes, outside_issues_per_day, reporter_remind_days,
           reporter_silent_days, backlog_brief_limit, auto_close, auto_accept, auto_accept_max_send_back,
           incident_intake) FROM products WHERE id = 1
         UNION ALL SELECT 'account 2', concat_ws(' ', email, login_attempts) FROM accounts WHERE id = 2
         UNION ALL SELECT 'agent session ' || id, concat_ws(' ', 'workspace', workspace_id, 'capacity', capacity,
           'key', agent_key_id) FROM agent_sessions
         UNION ALL SELECT 'run 603', concat_ws(' ', cost_micro_usd, input_tokens, attempt) FROM stage_runs WHERE id = 603
         UNION ALL SELECT 'run cost 1', concat_ws(' ', workspace_id, day, requests, failed, cost_micro_usd,
           input_tokens, output_tokens) FROM run_model_cost
         UNION ALL SELECT 'attachment 1', concat_ws(' ', byte_size, octet_length(content)) FROM attachments WHERE id = 1
         UNION ALL SELECT 'conversation ' || id, concat_ws(' ', 'workspace', workspace_id, title) FROM conversations
         UNION ALL SELECT 'message ' || id, concat_ws(' ', 'workspace', workspace_id, text) FROM conversation_messages
         UNION ALL SELECT 'file ' || id, concat_ws(' ', 'workspace', workspace_id, convert_from(content, 'UTF8'))
           FROM conversation_files
         UNION ALL SELECT 'draft ' || id, concat_ws(' ', 'workspace', workspace_id, 'issue', issue_number) FROM request_drafts
         UNION ALL SELECT 'release ' || id, concat_ws(' ', 'workspace', workspace_id, version) FROM product_releases
         UNION ALL SELECT 'notes ' || id, concat_ws(' ', 'workspace', workspace_id, internal_count) FROM release_notes
         UNION ALL SELECT 'state ' || key, value::text FROM instance_state WHERE key = 'prices'
         UNION ALL SELECT 'touch ' || id, concat_ws(' ', kind, actor, at = created_at, workspace_id) FROM human_touches
         UNION ALL SELECT 'connection ' || id, concat_ws(' ', provider, slug, config) FROM connections WHERE id >= 100
         UNION ALL SELECT 'rows of the skipped product', (
           (SELECT count(*) FROM products WHERE id = 7) + (SELECT count(*) FROM records WHERE product_id = 7)
           + (SELECT count(*) FROM assignments WHERE product_id = 7))::text
         UNION ALL SELECT 'next connection id', nextval(pg_get_serial_sequence('connections', 'id'))::text
         ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let facts: Vec<String> = facts
        .into_iter()
        .map(|(name, value)| format!("{name}: {}", value.as_deref().unwrap_or("NULL")))
        .collect();
    insta::assert_snapshot!(facts.join("\n"), @r#"
    account 2: e2e-w1@example.test 0
    agent session 1: workspace 5 capacity 4 key 1
    agent session 2: workspace 5 capacity 1 key
    agent session 3: workspace 6 capacity 1 key 1
    attachment 1: 12178 12177
    connection 100: mistral mistral {"baseUrl": "https://llm.example", "provider": "mistral", "awsRegion": "eu-west-1"}
    connection 101: anthropic anthropic {}
    conversation 1: workspace 6 A request
    conversation 2: workspace 6 Ticket 74 steering
    conversation 4: workspace 5 Elsewhere
    draft 1: workspace 6 issue 12
    file 1: workspace 6 hello
    message 1: workspace 6 Hello
    next connection id: 102
    notes 1: workspace 6 2
    product 1: session factory [] {} [] 60 5 7 21 5 t f 10 f
    release 1: workspace 6 1.0.0
    rows of the skipped product: 0
    run 603: 123457 1200 2
    run cost 1: 20 2026-12-01 3 1 1 10 20
    state prices: null
    touch 1: e2e:audit e2e-audit-actor f 1
    touch 2: unknown unknown t
    webhook secret that was empty: NULL
    workspace 1: 1 acme/knowledge not indexed 12500000 usd {"cheap": "claude-haiku-5-5", "strong": "claude-opus-5-5", "standard": "claude-sonnet-5-5"}
    "#);
}
