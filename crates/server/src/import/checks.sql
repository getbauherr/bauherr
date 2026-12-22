,
parents (tbl, id, own, ws) AS (
  SELECT 'agent_sessions', * FROM k_agent_sessions
  UNION ALL SELECT 'repositories', * FROM k_repositories
  UNION ALL SELECT 'ticket_sources', * FROM k_ticket_sources
  UNION ALL SELECT 'records', * FROM k_records
  UNION ALL SELECT 'events', * FROM k_events
  UNION ALL SELECT 'stage_runs', * FROM k_stage_runs
  UNION ALL SELECT 'run_model_cost', * FROM k_run_model_cost
  UNION ALL SELECT 'attachments', * FROM k_attachments
  UNION ALL SELECT 'proofs', * FROM k_proofs
  UNION ALL SELECT 'memory_document_versions', * FROM k_memory_document_versions
  UNION ALL SELECT 'conversations', * FROM k_conversations
  UNION ALL SELECT 'conversation_messages', * FROM k_conversation_messages
  UNION ALL SELECT 'conversation_files', * FROM k_conversation_files
  UNION ALL SELECT 'request_drafts', * FROM k_request_drafts
  UNION ALL SELECT 'retros', * FROM k_retros
  UNION ALL SELECT 'retro_messages', * FROM k_retro_messages
  UNION ALL SELECT 'mirror_items', * FROM k_mirror_items
  UNION ALL SELECT 'mirror_comments', * FROM k_mirror_comments
  UNION ALL SELECT 'mirror_checks', * FROM k_mirror_checks
  UNION ALL SELECT 'ticket_relations', * FROM k_ticket_relations
  UNION ALL SELECT 'repo_instruction_files', * FROM k_repo_instruction_files
  UNION ALL SELECT 'release_notes', * FROM k_release_notes
  UNION ALL SELECT 'product_releases', * FROM k_product_releases
),
words (tbl, id, col, val, ok) AS (
  SELECT 'products', id, 'state', state::text, '{observing,active}'::text[] FROM products JOIN k_products USING (id)
  UNION ALL SELECT 'products', id, 'executor', executor, '{session,runner}' FROM products JOIN k_products USING (id)
  UNION ALL SELECT 'products', id, 'release_mode', release_mode, '{factory,direct}' FROM products JOIN k_products USING (id)
  UNION ALL SELECT 'connections', id, 'provider', coalesce(nullif(config->>'provider', ''), provider::text, 'anthropic'),
    '{anthropic,openai,gemini,greenpt,mistral,bedrock,vertex,foundry,anthropic-compatible,openai-compatible,bedrock-iam,foundry-entra,bedrock-ambient,vertex-ambient,foundry-ambient}'
    FROM connections JOIN k_connections USING (id) WHERE kind::text = 'llm-provider'
  UNION ALL SELECT 'agent_sessions', id, 'role', role, '{builder,reviewer,verifier}' FROM agent_sessions JOIN k_agent_sessions USING (id)
  UNION ALL SELECT 'ticket_sources', id, 'branch_protected', branch_protected, '{yes,no,unknown}' FROM ticket_sources JOIN k_ticket_sources USING (id)
  UNION ALL SELECT 'records', id, 'source_forge', source_forge, '{github,gitlab}' FROM records JOIN k_records USING (id)
  UNION ALL SELECT 'records', id, 'stage', stage, '{intake,brief,build,verify,ship,done}' FROM records JOIN k_records USING (id)
  UNION ALL SELECT 'records', id, 'waiting_on', waiting_on, '{owner,agents,reporter,author,nobody}' FROM records JOIN k_records USING (id)
  UNION ALL SELECT 'events', id, 'actor', actor, '{owner,factory,agent,reporter}' FROM events JOIN k_events USING (id)
  UNION ALL SELECT 'stage_runs', id, 'stage', stage, '{intake,brief,build,verify,ship,done}' FROM stage_runs JOIN k_stage_runs USING (id)
  UNION ALL SELECT 'stage_runs', id, 'role', role, '{builder,reviewer,verifier}' FROM stage_runs JOIN k_stage_runs USING (id)
  UNION ALL SELECT 'stage_runs', id, 'status', status, '{queued,claimed,submitted,failed,released,expired}' FROM stage_runs JOIN k_stage_runs USING (id)
  UNION ALL SELECT 'stage_runs', id, 'cost_source', cost_source, '{gateway}' FROM stage_runs JOIN k_stage_runs USING (id)
  UNION ALL SELECT 'attachments', id, 'stage', stage, '{intake,brief,build,verify,ship,done}' FROM attachments JOIN k_attachments USING (id)
  UNION ALL SELECT 'attachments', id, 'kind', kind, '{mockup,screenshot,before,after}' FROM attachments JOIN k_attachments USING (id)
  UNION ALL SELECT 'attachments', id, 'content_type', content_type, '{image/png,image/jpeg,image/webp,text/html}' FROM attachments JOIN k_attachments USING (id)
  UNION ALL SELECT 'proofs', id, 'kind', kind, '{screenshot,recording,output,link,mockup,before,after}' FROM proofs JOIN k_proofs USING (id)
  UNION ALL SELECT 'proofs', id, 'source', source, '{session,runner}' FROM proofs JOIN k_proofs USING (id)
  UNION ALL SELECT 'memory_document_versions', id, 'scope', scope, '{factory,workspace,product}' FROM memory_document_versions JOIN k_memory_document_versions USING (id)
  UNION ALL SELECT 'memory_document_versions', id, 'reason', reason, '{edited,retro}' FROM memory_document_versions JOIN k_memory_document_versions USING (id)
  UNION ALL SELECT 'conversation_messages', id, 'role', role, '{user,assistant}' FROM conversation_messages JOIN k_conversation_messages USING (id)
  UNION ALL SELECT 'conversation_files', id, 'content_type', content_type,
    '{image/png,image/jpeg,image/webp,application/pdf,text/plain,text/markdown,text/csv}' FROM conversation_files JOIN k_conversation_files USING (id)
  UNION ALL SELECT 'request_drafts', id, 'state', state, '{open,sent,joined,closed}' FROM request_drafts JOIN k_request_drafts USING (id)
  UNION ALL SELECT 'retros', id, 'state', state, '{open,outcome,applied}' FROM retros JOIN k_retros USING (id)
  UNION ALL SELECT 'retro_messages', id, 'role', role, '{assistant,owner}' FROM retro_messages JOIN k_retro_messages USING (id)
  UNION ALL SELECT 'mirror_items', id, 'kind', kind, '{issue,pr}' FROM mirror_items JOIN k_mirror_items USING (id)
  UNION ALL SELECT 'mirror_items', id, 'state', state, '{open,closed,merged}' FROM mirror_items JOIN k_mirror_items USING (id)
  UNION ALL SELECT 'ticket_relations', id, 'type', type, '{blocks,part-of,relates-to}' FROM ticket_relations JOIN k_ticket_relations USING (id)
  UNION ALL SELECT 'product_releases', id, 'state', state, '{running,failed,done,abandoned}' FROM product_releases JOIN k_product_releases USING (id)
),
files (tbl, id, byte_size, content) AS (
  SELECT 'attachments', id, byte_size, translate(content, E' \t\n\r', '')
  FROM attachments JOIN k_attachments USING (id) WHERE content IS NOT NULL
  UNION ALL
  SELECT 'conversation_files', id, byte_size, translate(content, E' \t\n\r', '')
  FROM conversation_files JOIN k_conversation_files USING (id) WHERE content IS NOT NULL
),
findings (fatal, line) AS (
  SELECT true, format('products %s share the slug %L in Workspace %s', string_agg(id::text, ', ' ORDER BY id), slug, workspace_id)
  FROM products WHERE workspace_id IS NOT NULL GROUP BY workspace_id, slug HAVING count(*) > 1
  UNION ALL
  SELECT true, format('products %s: the slug %L has other characters than a-z, 0-9 and -', id, slug)
  FROM products WHERE workspace_id IS NOT NULL AND slug !~ '^[a-z0-9-]+$'
  UNION ALL
  SELECT true, format('ticket_sources %s read the repository %L through Connection %s', string_agg(id::text, ', ' ORDER BY id), repo, connection_id)
  FROM ticket_sources JOIN k_ticket_sources USING (id) GROUP BY connection_id, repo HAVING count(*) > 1
  UNION ALL
  SELECT true, format('accounts %s have the same email once it is lower case: %L', string_agg(id::text, ', ' ORDER BY id), lower(email))
  FROM bauherren GROUP BY lower(email) HAVING count(*) > 1
  UNION ALL
  SELECT true, format('accounts %s have the same oidc_subject %L', string_agg(id::text, ', ' ORDER BY id), oidc_subject)
  FROM bauherren WHERE oidc_subject IS NOT NULL GROUP BY oidc_subject HAVING count(*) > 1
  UNION ALL
  SELECT true, format('product_releases %s are open release runs of Product %s', string_agg(id::text, ', ' ORDER BY id), product_id)
  FROM product_releases JOIN k_product_releases USING (id) WHERE state IN ('running', 'failed') GROUP BY product_id HAVING count(*) > 1
  UNION ALL
  SELECT true, format('connections %s: an LLM provider needs a slug of a-z, 0-9 and -, found %L', id, slug)
  FROM connections JOIN k_connections USING (id) WHERE kind::text = 'llm-provider' AND (slug IS NULL OR slug !~ '^[a-z0-9-]+$')
  UNION ALL
  SELECT true, format('run_model_cost %s: day %L is not a date', id, day)
  FROM run_model_cost JOIN k_run_model_cost USING (id) WHERE day !~ '^\d{4}-\d{2}-\d{2}$'
  UNION ALL
  SELECT true, format('%s %s: %s is %L', tbl, id, col, val) FROM words WHERE val <> ALL (ok)
  UNION ALL
  SELECT true, format('%s %s: workspace_id is %s, its parent is in Workspace %s', tbl, id, own, ws) FROM parents WHERE own <> ws
  UNION ALL
  SELECT true, format('%s %s: the content is not base64', tbl, id)
  FROM files WHERE content !~ '^[A-Za-z0-9+/]*={0,2}$' OR length(content) % 4 <> 0
  UNION ALL
  SELECT false, format('%s %s: byte_size says %s, the content holds %s bytes', tbl, id, byte_size, length(content) / 4 * 3 - (length(content) - length(rtrim(content, '='))))
  FROM files WHERE byte_size IS DISTINCT FROM length(content) / 4 * 3 - (length(content) - length(rtrim(content, '=')))
)
SELECT fatal, line FROM findings
