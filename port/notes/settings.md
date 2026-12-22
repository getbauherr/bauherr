# Slice settings: notes

Code: `crates/server/src/settings/`. Handlers (`api::settings`) build a `settings::Services { pool, keys, gateway, now }` and call it; `AppState` has no gateway field yet.

## Defects

Ported as they are.

| Where | What | Suggested fix |
|---|---|---|
| `views.rs#load_products` (TS `ProductRow.sources[].polledAt`) | Shows `ticket_sources.updated_at`, not `last_polled_at` | Select `last_polled_at` |
| `archive.rs#restore` | The gateway key dropped by archive is not restored; the Workspace has none until a rotate | Create the key again in `restore` |
| `archive.rs#purge_due` (TS `purgeDueWorkspaces`) | A Workspace that fails to purge is logged and tried again next run, forever | Count failures, alert |
| `workspaces.rs#create` (TS `createWorkspace`) | The TS made two non-atomic writes; here the row and `ensure_key` share one transaction, so a gateway error now refuses the create | Intended; the old half-created Workspace is gone |
| `views.rs#load_health` | The job counts are instance-wide, not of the Workspace | Add `workspace_id` to `jobs` |

## Dropped

High confidence dead; not ported.

| Item | Why |
|---|---|
| Admin-only field and provider access checks of Payload collections | REST CRUD is gone; every settings write sits behind the Admin extractor |
| `assertProviderAllowed` | Replaced by the schema CHECKs on `connections` |
| `PURGE_ORDER`, `PURGE_CASCADED` | Foreign keys cascade; `human_touches` is `SET NULL` (test `every_table_of_a_workspace_goes_with_it`) |
| `dropProductFromAssignments`, `unlinkPeople`, `deleteSourceMirror`, `deleteProductMirror` | Foreign keys cascade |
| Mirrored provider columns of `connections` | Dropped from the schema |
| `lockAccount` hook | Handled in `auth::people` |

## Reduce later

| Item | Why |
|---|---|
| `repositories` next to `ticket_sources` | Same `full_name` twice; a repository without a ticket source is only a note |
| `products.deploy_checks` next to `required_checks` | Two lists of check names |
| `connections::{web_origin, forge_config, connection_input, credential_name}` | `modules.md` puts `lib/connection.ts` in `forge_io::reader`; moved here because the form rules need them |

## Deviations

- Payload validation sentences ("Please enter a valid number.", "{n} is less than the min allowed Value of 0.", "This field is required.", "Value must be unique", "This field has an invalid selection.") are reproduced from memory of Payload's English strings.
- A forge Connection cannot change its kind (the TS hook let a form do it).
- `workspaces::create` takes the creating account and adds its `memberships` row in the same transaction.
- LLM Connection save and delete run the gateway steps (`ensure_key` on a budget unit flip, key file, `render_models` on the transaction connection) inside the transaction, so a gateway failure rolls the row back. Only the verification call runs after the commit; it records its outcome and does not fail the save. `gateway::render_models` now takes `impl PgExecutor` (was `&PgPool`) for this.
- `config::Secret` derives `Default`; plaintext secret inputs of the forms are typed `Secret`.
- The unique violation of `ticket_sources (connection_id, repo)` is reported on the field `fullName` as "Value must be unique".
- Product create, repository, ticket source and `connected_at` are one transaction instead of TS compensation.
- `settings::views` holds the plain row reads; the `ProductSettings` view and `forgeCheckNames` of `core/views/product-settings.ts` belong to the views slice, only `products::forge_check_names` is here.
- Advisory locks: 143 for the ambient identity (create Workspace and save LLM Connection), `hashtext('workspace-archive')` for archive, restore and purge.

## Needs from other slices

- `api::settings` Delete workspace: `archive` takes the typed name and refuses with "Type the Workspace name to confirm."
- `AppState.gateway` (or equivalent) so handlers can build `Services`.
- `forge_io::reader`: `verifyForge`, `listRepositories`, `userExists`; the handlers call `connections::record_verification` with the outcome.
- `sendDeferred` after `products::set_state` returns `true`.
- A schedule job that calls `archive::purge_due`.
