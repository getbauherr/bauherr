/// One table of the new schema and the statements that fill it from the old database.
pub struct Table {
    pub name: &'static str,
    /// Counts the rows the old database holds for it.
    pub count: &'static str,
    pub copy_out: &'static str,
    pub copy_in: &'static str,
    /// Moves the identity sequence behind the highest copied id.
    pub sequence: Option<&'static str>,
}

macro_rules! table {
    (@sequence keyed $name:literal) => {
        None
    };
    (@sequence $name:literal) => {
        Some(concat!(
            "SELECT setval(pg_get_serial_sequence('", $name, "', 'id'), coalesce((SELECT max(id) FROM ",
            $name, "), 0) + 1, false)"
        ))
    };
    ($($keyed:ident)? $name:literal counted in $old:literal from $from:literal {
        $first:ident $(= $first_as:literal)? $(, $column:ident $(= $column_as:literal)?)* $(,)?
    }) => {
        Table {
            name: $name,
            count: concat!("SELECT count(*) FROM ", $old),
            copy_out: concat!(
                "COPY (", include_str!("kept.sql"), "SELECT ",
                $($first_as, " AS ",)? stringify!($first)
                $(, ", ", $($column_as, " AS ",)? stringify!($column))*,
                " FROM ", $from, " ORDER BY 1) TO STDOUT"
            ),
            copy_in: concat!(
                "COPY ", $name, " (", stringify!($first) $(, ", ", stringify!($column))*, ") FROM STDIN"
            ),
            sequence: table!(@sequence $($keyed)? $name),
        }
    };
}

/// Every imported table in foreign-key order. A column without a rule is copied under its own name.
pub static TABLES: [Table; 32] = [
    table!("workspaces" counted in "workspaces" from "workspaces" {
        id, name, slug,
        gateway_key = "CASE WHEN gateway_key LIKE 'enc:v1:%' THEN gateway_key END",
        budget_unit = "coalesce(budget_unit::text, 'usd')",
        budget_micro_usd_30d = "round(budget_usd30d * 1000000)::bigint",
        budget_tokens_30d = "round(budget_tokens30d)::bigint",
        model_by_tier = r#"coalesce(model_by_tier, '{"cheap": "claude-haiku-5-5", "standard": "claude-sonnet-5-5", "strong": "claude-opus-5-5"}')"#,
        knowledge_repo, archived_at, purge_at, created_at, updated_at
    }),
    table!("accounts" counted in "bauherren" from "bauherren" {
        id,
        email = "lower(email)",
        role, github_login, ui_prefs, oidc_subject, oidc_synced,
        password_hash = "hash",
        password_salt = "CASE WHEN hash IS NOT NULL THEN salt END",
        login_attempts = "coalesce(round(login_attempts), 0)::integer",
        lock_until, created_at, updated_at
    }),
    table!("connections" counted in "connections" from "connections t JOIN k_connections k USING (id)" {
        id,
        workspace_id = "k.ws",
        name, kind,
        provider = "CASE WHEN kind::text = 'llm-provider' THEN coalesce(nullif(config->>'provider', ''), provider::text, 'anthropic') END",
        slug = "CASE WHEN kind::text = 'llm-provider' THEN slug END",
        config = "jsonb_strip_nulls(jsonb_build_object('baseUrl', base_url, 'awsRegion', aws_region, 'vertexProject', vertex_project, 'vertexRegion', vertex_region, 'azureResource', azure_resource, 'azureTenant', azure_tenant, 'azureClient', azure_client)) || coalesce(config, '{}')",
        secret = "CASE WHEN secret LIKE 'enc:v1:%' THEN secret END",
        webhook_secret = "CASE WHEN webhook_secret LIKE 'enc:v1:%' THEN webhook_secret END",
        webhook_delivered_at, capabilities, forge_limits, created_at, updated_at
    }),
    table!("products" counted in "products" from "products t JOIN k_products k USING (id)" {
        id,
        workspace_id = "k.ws",
        name, slug, state, connected_at,
        executor = "coalesce(executor, 'session')",
        release_mode = "coalesce(release_mode, 'factory')",
        staging_url, deploy_checks,
        deploy_wait_minutes = "coalesce(round(deploy_wait_minutes), 60)::integer",
        required_checks,
        risk_areas = "coalesce(risk_areas, '[]')",
        path_sets = "coalesce(path_sets, '{}')",
        intake_excluded_labels = "coalesce(intake_excluded_labels, '[]')",
        outside_issues_per_day = "coalesce(round(outside_issues_per_day), 5)::integer",
        reporter_remind_days = "coalesce(round(reporter_remind_days), 7)::integer",
        reporter_silent_days = "coalesce(round(reporter_silent_days), 21)::integer",
        backlog_brief_limit = "coalesce(round(backlog_brief_limit), 5)::integer",
        auto_close = "coalesce(auto_close, true)",
        auto_accept = "coalesce(auto_accept, false)",
        auto_accept_max_send_back = "coalesce(round(auto_accept_max_send_back), 10)::integer",
        incident_intake = "coalesce(incident_intake, false)",
        incident_secret = "CASE WHEN incident_secret LIKE 'enc:v1:%' THEN incident_secret END",
        created_at, updated_at
    }),
    table!(keyed "memberships" counted in "bauherren_tenants" from "k_memberships" {
        account_id, workspace_id, scope
    }),
    table!(keyed "assignments" counted in "bauherren_rels" from r"(
        SELECT DISTINCT r.parent_id AS account_id, p.ws AS workspace_id, p.id AS product_id
        FROM bauherren_rels r
        JOIN k_products p ON p.id = r.products_id
        JOIN k_memberships m ON m.account_id = r.parent_id AND m.workspace_id = p.ws AND m.scope = 'products'
        WHERE r.path ~ '^assignments\.\d+\.products$'
    ) t" {
        account_id, workspace_id, product_id
    }),
    table!("agent_keys" counted in "agent_keys" from "agent_keys" {
        id, owner_id, workspace_id, label, key_hash, prefix, last_used_at, revoked_at, created_at, updated_at
    }),
    table!("agent_sessions" counted in "agent_sessions" from "agent_sessions t JOIN k_agent_sessions k USING (id)" {
        id,
        workspace_id = "coalesce(k.own, k.ws)",
        public_id, owner_id, agent_key_id, role, label,
        capacity = "greatest(1, least(4, round(capacity)))::integer",
        client_key, client_name, client_version, client_session, provider, model, connected_at, last_seen_at,
        disconnected_at, end_reason, created_at, updated_at
    }),
    table!("repositories" counted in "repositories" from "repositories t JOIN k_repositories k USING (id)" {
        id, workspace_id = "k.ws", product_id, full_name, created_at, updated_at
    }),
    table!("ticket_sources" counted in "ticket_sources" from "ticket_sources t JOIN k_ticket_sources k USING (id)" {
        id,
        workspace_id = "k.ws",
        product_id, connection_id, repo, cursor, last_polled_at, last_error, lookback_at, reconciled_at, imported_at,
        default_branch, branch_protected, required_check_names, has_agents_file, agents_file, agents_file_cut,
        issue_form_count = "round(issue_form_count)::integer",
        facts_at, release_facts, release_state, created_at, updated_at
    }),
    table!("records" counted in "records" from "records t JOIN k_records k USING (id)" {
        id,
        workspace_id = "k.ws",
        product_id, source_forge, source_repo,
        source_number = "round(source_number)::integer",
        stage, waiting_on,
        rank = "t.rank::double precision",
        version = "round(version)::integer",
        card, status_comment_id, status_comment_hash, parked,
        pr = "round(pr)::integer",
        data, created_at, updated_at
    }),
    table!("events" counted in "events" from "events t JOIN k_events k USING (id)" {
        id, workspace_id = "k.ws", record_id, type, actor, actor_id, data, created_at, updated_at
    }),
    table!("stage_runs" counted in "stage_runs" from "stage_runs t JOIN k_stage_runs k USING (id)" {
        id,
        workspace_id = "k.ws",
        record_id, stage, role, status, fingerprint,
        attempt = "round(attempt)::integer",
        lease_token_hash, leased_by, lease_expires_at, steps, result, error,
        cost_micro_usd = "round(cost_usd * 1000000)::bigint",
        input_tokens = "round(input_tokens)::bigint",
        output_tokens = "round(output_tokens)::bigint",
        cost_source, cost_measured_at, client_session, context, model, criteria_checks, started_at, finished_at,
        created_at, updated_at
    }),
    table!("run_model_cost" counted in "run_model_cost" from "run_model_cost t JOIN k_run_model_cost k USING (id)" {
        id,
        workspace_id = "k.ws",
        run_id, model, connection,
        day = "day::date",
        requests = "round(requests)::integer",
        failed = "round(failed)::integer",
        cost_micro_usd = "round(cost * 1000000)::bigint",
        input_tokens = "round(input_tokens)::bigint",
        output_tokens = "round(output_tokens)::bigint",
        created_at, updated_at
    }),
    table!("attachments" counted in "attachments" from "attachments t JOIN k_attachments k USING (id)" {
        id,
        workspace_id = "k.ws",
        record_id, run_id, stage, kind, caption, content_type,
        byte_size = "round(byte_size)::integer",
        sha256,
        content = "decode(content, 'base64')",
        token_hash, lease_hash, expires_at, criterion, proof_sha, screen,
        width = "round(width)::integer",
        created_at, updated_at
    }),
    table!("proofs" counted in "proofs" from "proofs t JOIN k_proofs k USING (id)" {
        id,
        workspace_id = "k.ws",
        record_id, criterion, kind, source, sha, body, url,
        exit_code = "round(exit_code)::integer",
        attachment_id, created_at, updated_at
    }),
    table!("memory_document_versions" counted in "memory_document_versions"
        from "memory_document_versions t JOIN k_memory_document_versions k USING (id)" {
        id, workspace_id = "k.ws", product_id, scope, body, author, reason, created_at, updated_at
    }),
    table!("conversations" counted in "conversations" from "conversations t JOIN k_conversations k USING (id)" {
        id, workspace_id = "coalesce(k.own, k.ws)", title, record_id, created_at, updated_at
    }),
    table!("conversation_messages" counted in "conversation_messages"
        from "conversation_messages t JOIN k_conversation_messages k USING (id)" {
        id, workspace_id = "k.ws", conversation_id, role, text, created_at, updated_at
    }),
    table!("conversation_files" counted in "conversation_files"
        from "conversation_files t JOIN k_conversation_files k USING (id)" {
        id,
        workspace_id = "k.ws",
        conversation_id, message_id, name, content_type,
        byte_size = "round(byte_size)::integer",
        content = "decode(content, 'base64')",
        created_at, updated_at
    }),
    table!("request_drafts" counted in "request_drafts" from "request_drafts t JOIN k_request_drafts k USING (id)" {
        id,
        workspace_id = "k.ws",
        conversation_id, product_id, state, data,
        issue_number = "round(issue_number)::integer",
        record_id, created_by, created_at, updated_at
    }),
    table!("retros" counted in "retros" from "retros t JOIN k_retros k USING (id)" {
        id, workspace_id = "k.ws", product_id, range_from, range_to, range_label, state, agreed, opening, outcome,
        created_by, created_at, updated_at
    }),
    table!("retro_messages" counted in "retro_messages" from "retro_messages t JOIN k_retro_messages k USING (id)" {
        id, workspace_id = "k.ws", retro_id, role, body, parts, created_at, updated_at
    }),
    table!("mirror_items" counted in "mirror_items" from "mirror_items t JOIN k_mirror_items k USING (id)" {
        id,
        workspace_id = "k.ws",
        source_id, product_id, repo,
        number = "round(number)::integer",
        kind, title, body, state, author,
        author_trusted = "coalesce(author_trusted, false)",
        author_is_bot = "coalesce(author_is_bot, false)",
        labels = "coalesce(labels, '[]')",
        assignees = "coalesce(assignees, '[]')",
        url, forge_created_at, forge_updated_at, forge_closed_at, head_sha, head_ref, base_ref, conflict_sha,
        merge_check, merge_sha,
        closes = "coalesce(closes, '[]')",
        draft = "coalesce(draft, false)",
        synced_at, gone_at, created_at, updated_at
    }),
    table!("mirror_comments" counted in "mirror_comments" from "mirror_comments t JOIN k_mirror_comments k USING (id)" {
        id, workspace_id = "k.ws", item_id, forge_id, author, body, forge_created_at, forge_updated_at, created_at,
        updated_at
    }),
    table!("mirror_checks" counted in "mirror_checks" from "mirror_checks t JOIN k_mirror_checks k USING (id)" {
        id, workspace_id = "k.ws", item_id, sha, name, status, conclusion, url, forge_updated_at, created_at,
        updated_at
    }),
    table!("ticket_relations" counted in "ticket_relations"
        from "ticket_relations t JOIN k_ticket_relations k USING (id)" {
        id, workspace_id = "k.ws", from_item_id, to_item_id, type, created_at, updated_at
    }),
    table!("repo_instruction_files" counted in "repo_instruction_files"
        from "repo_instruction_files t JOIN k_repo_instruction_files k USING (id)" {
        id,
        workspace_id = "k.ws",
        product_id, repo, path,
        lines = "round(lines)::integer",
        chars = "round(chars)::integer",
        commit, synced_at, created_at, updated_at
    }),
    table!("release_notes" counted in "release_notes" from "release_notes t JOIN k_release_notes k USING (id)" {
        id,
        workspace_id = "k.ws",
        product_id, version, items,
        internal_count = "round(internal_count)::integer",
        generated_at, created_at, updated_at
    }),
    table!("product_releases" counted in "product_releases"
        from "product_releases t JOIN k_product_releases k USING (id)" {
        id, workspace_id = "k.ws", product_id, version, sha, state, steps, body, tickets, forge_release, failure,
        claimed_at, created_at, updated_at
    }),
    table!(keyed "instance_state" counted in "instance_state" from "instance_state" {
        key, value = "coalesce(value, 'null')", created_at, updated_at
    }),
    table!("human_touches" counted in "human_touches" from "human_touches t" {
        id,
        workspace_id = "(SELECT w.id FROM workspaces w WHERE w.id = t.workspace_id)",
        kind = "coalesce(kind, 'unknown')",
        actor = "coalesce(actor, 'unknown')",
        at = "coalesce(at, created_at)",
        detail, created_at, updated_at
    }),
];
