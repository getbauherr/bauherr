# Port notes: api-tickets

The write routes of api.md 2.2 (row 10), 2.3 (15 to 23, 25 to 29), 2.5 (41, 43, 44) and 2.6 (46). Code:
`api/{board,forms}.rs`, `api/tickets/{mod,actions,talk}.rs`, `api/files/{mod,conversations,upload}.rs`.
Tests: `api_tickets`, `api_tickets_talk`, `api_board_move`, `api_files_conversations`, `api_files_upload`, a
second matrix test in `auth_matrix`.

## Public API

- `api::forms::{ActionResult, read_body}`: the answer of a typed action; a JSON body that does not fit is `None`
  (the route picks 404 or 400), one over the limit is 413.
- `api::files::raw_routes(state)`: `POST /api/conversations/{id}/files` under `csrf::origin_only`.

## Defects (ported as they are)

- `relation-actions.ts`: the other ticket is not checked against the Workspace before a removal. With `group`
  `blocked-by` or `part-of` the keeper can be a record of another Workspace; the writer then asks that forge to
  remove a link of two issues of one repository. Fix: refuse when either item is outside the Workspace.
- `conversations/[id]/files/route.ts`: an `X-File-Name` that does not URI-decode was a 500; here it is stored
  with replacement characters.

## Deviations

- A stale decision answers 200 `{error}` (api.md 1.3), not 409: no action of this slice carries a version that
  answers 409.
- A forge error of a relation write that is no `WriteError` of the TypeScript is a 500, as there. A held
  Connection (which TypeScript did not check) answers its sentence.
- `POST /api/board/move` for a ticket of another Workspace answers `{moved:false}`, as the TypeScript.
- New dependency `percent-encoding` (already in the lock file): `decodeURIComponent` of `X-File-Name`.
