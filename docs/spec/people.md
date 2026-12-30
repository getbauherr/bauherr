# People: roles and assignments

One table, `accounts`, holds every account.

## Roles

`role` is `admin`, `bauherr` or `product-owner`. Rank: Admin, then Bauherr, then Product owner.

- Only an Admin sets or changes a role. The first account becomes Admin, unless it comes from OIDC. The last Admin cannot be demoted or removed. Nobody changes their own role.
- Only an Admin archives or restores a Workspace. Any Admin may restore within 14 days. Then the `purge-workspaces` job deletes its rows for good and only unlinks people. The last live Workspace cannot be deleted.

## Membership and assignment

A Bauherr works in the Workspaces of their memberships; an Admin works in every Workspace.

A Product owner has one assignment per Workspace: the whole Workspace, or named Products.

- The scope is explicit. An empty Product list grants nothing, never "all".
- The assigned Products must belong to that Workspace.
- A Product owner has a membership exactly where they have an assignment.
- Changing a Product owner into a Bauherr clears the assignments. The other way starts with none.
- Deleting a Product removes it from assignments.

The rules are in `crates/server/src/auth/access.rs` and `people.rs`.

## What a Product owner sees

A Product owner reaches the requests of assigned Products and nothing else. Anything outside the assignment answers 404, never 403: another Product, another Workspace and a missing id look the same.

- Signing in lands on `/requests`. The list says so if nobody has assigned a Product yet.
- A Product owner reads sent requests of assigned Products and their own drafts, without cost, runs, agent names or decisions on the plan.
- A Product owner cannot have an API key and cannot use `/mcp`.
- Files of an open draft go only to its author. A signed file link exists only for images that end up in forge text.
- Settings, Factory, Insights, Memory and the Inbox of a Bauherr are closed.

The API enforces this with the extractor of each route (`crates/server/src/api/extract.rs`): a route built on `Bauherr` or `Admin` answers a Product owner with 404.

## Sign-in

`OIDC_PRODUCT_OWNER_ROLE` maps a role claim to `product-owner`. A later sign-in never raises a Product owner, and SSO never touches assignments. See [auth.md](../auth.md).
