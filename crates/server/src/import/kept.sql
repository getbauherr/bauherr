WITH
k_products AS (SELECT id, workspace_id AS ws FROM products WHERE workspace_id IS NOT NULL),
k_connections AS (SELECT id, workspace_id AS ws FROM connections WHERE workspace_id IS NOT NULL),
k_memberships AS (
  SELECT DISTINCT t._parent_id AS account_id, t.tenant_id AS workspace_id,
    CASE WHEN b.role::text = 'product-owner' THEN a.scope::text ELSE 'workspace' END AS scope
  FROM bauherren_tenants t
  JOIN bauherren b ON b.id = t._parent_id
  LEFT JOIN bauherren_assignments a ON a._parent_id = t._parent_id AND a.workspace_id = t.tenant_id
  WHERE b.role::text <> 'product-owner' OR a.scope IS NOT NULL
  UNION
  SELECT a._parent_id, a.workspace_id, a.scope::text
  FROM bauherren_assignments a
  JOIN bauherren b ON b.id = a._parent_id
  WHERE b.role::text = 'product-owner'
),
k_agent_sessions AS (
  SELECT t.id, t.workspace_id AS own, p.workspace_id AS ws
  FROM agent_sessions t LEFT JOIN agent_keys p ON p.id = t.agent_key_id
  WHERE coalesce(t.workspace_id, p.workspace_id) IS NOT NULL
),
k_repositories AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM repositories t JOIN k_products p ON p.id = t.product_id
),
k_ticket_sources AS (
  SELECT t.id, t.workspace_id AS own, p.ws
  FROM ticket_sources t JOIN k_products p ON p.id = t.product_id JOIN k_connections c ON c.id = t.connection_id
),
k_records AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM records t JOIN k_products p ON p.id = t.product_id
),
k_events AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM events t JOIN k_records p ON p.id = t.record_id
),
k_stage_runs AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM stage_runs t JOIN k_records p ON p.id = t.record_id
),
k_run_model_cost AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM run_model_cost t JOIN k_stage_runs p ON p.id = t.run_id
),
k_attachments AS (
  SELECT t.id, t.workspace_id AS own, p.ws
  FROM attachments t JOIN k_records p ON p.id = t.record_id JOIN k_stage_runs r ON r.id = t.run_id
),
k_proofs AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM proofs t JOIN k_records p ON p.id = t.record_id
),
k_memory_document_versions AS (
  SELECT t.id, t.workspace_id AS own, CASE WHEN t.scope = 'product' THEN p.ws ELSE t.workspace_id END AS ws
  FROM memory_document_versions t LEFT JOIN k_products p ON p.id = t.product_id
  WHERE CASE t.scope WHEN 'factory' THEN true WHEN 'product' THEN p.id IS NOT NULL ELSE t.workspace_id IS NOT NULL END
),
k_conversations AS (
  SELECT t.id, t.workspace_id AS own, p.ws
  FROM conversations t LEFT JOIN k_records p ON p.id = t.record_id
  WHERE CASE WHEN t.record_id IS NULL THEN t.workspace_id IS NOT NULL ELSE p.id IS NOT NULL END
),
k_conversation_messages AS (
  SELECT t.id, t.workspace_id AS own, coalesce(p.own, p.ws) AS ws
  FROM conversation_messages t JOIN k_conversations p ON p.id = t.conversation_id
),
k_conversation_files AS (
  SELECT t.id, t.workspace_id AS own, coalesce(p.own, p.ws) AS ws
  FROM conversation_files t JOIN k_conversations p ON p.id = t.conversation_id
),
k_request_drafts AS (
  SELECT t.id, t.workspace_id AS own, p.ws
  FROM request_drafts t JOIN k_products p ON p.id = t.product_id JOIN k_conversations c ON c.id = t.conversation_id
),
k_retros AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM retros t JOIN k_products p ON p.id = t.product_id
),
k_retro_messages AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM retro_messages t JOIN k_retros p ON p.id = t.retro_id
),
k_mirror_items AS (
  SELECT t.id, t.workspace_id AS own, p.ws
  FROM mirror_items t JOIN k_ticket_sources p ON p.id = t.source_id JOIN k_products c ON c.id = t.product_id
),
k_mirror_comments AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM mirror_comments t JOIN k_mirror_items p ON p.id = t.item_id
),
k_mirror_checks AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM mirror_checks t JOIN k_mirror_items p ON p.id = t.item_id
),
k_ticket_relations AS (
  SELECT t.id, t.workspace_id AS own, p.ws
  FROM ticket_relations t JOIN k_mirror_items p ON p.id = t.from_item_id JOIN k_mirror_items c ON c.id = t.to_item_id
),
k_repo_instruction_files AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM repo_instruction_files t JOIN k_products p ON p.id = t.product_id
),
k_release_notes AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM release_notes t JOIN k_products p ON p.id = t.product_id
),
k_product_releases AS (
  SELECT t.id, t.workspace_id AS own, p.ws FROM product_releases t JOIN k_products p ON p.id = t.product_id
)
