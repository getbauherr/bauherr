# Port notes: files-knowledge

Slice: `crates/server/src/{conversations,attachments,knowledge}`, tests `crates/server/tests/{conversations,attachments,knowledge}.rs`.

## Defects

Ported as they are, unless noted.

- `checked_file` (`conversations/files.rs`): a declared `image/*` type is not compared with the bytes; any picture bytes pass and the sniffed type is stored (declared `image/png` with JPEG bytes is stored as `image/jpeg`; declared `image/gif` with PNG bytes is accepted). The kernel spec says declared and sniffed must match. Fix: compare `sniffed == declared` for pictures.
- `append_message`: the TypeScript inserted the message and then claimed the files outside a transaction, so a refused file (409) left a message without its files. Fixed here, not ported: both run in one transaction. Revert: run the two statements on the pool, not in `transaction`.
- `receive_upload`: `IMAGE_MAX_BYTES` (2 MiB) is not checked in the store; only the HTML cap is. The route enforces the picture cap while reading the body (`DefaultBodyLimit`), so a caller of the store alone can store any picture size.
- `request_upload` counts and inserts without a lock: two parallel requests can pass the limits together. `receive_upload` re-checks under the record lock, so stored images stay within the limits.

## Dropped

- `attachments/body.ts` (`readCapped`): the same loop twice (kernel spec 8, high); axum `DefaultBodyLimit` / `Limited` in the route replaces it.
- `repoOf` (`lib/knowledge.ts`): no caller.
- `ImageType`, `AttachmentType` string-union exports and `ATTACHMENT_TYPES`/`ATTACHMENT_KINDS` lists: replaced by the two enums in `attachments/image.rs`. The size constants stay in `bauherr_core::limits`.
- `sameHash` of `attachments/store.ts` (one of three constant-time compares): `constant_time_eq`.

## Reduce later

- `conversations::store::conversation_workspace` and `conversation_record`: only for access checks in the routes; the kernel spec (medium) suggests one loader.
- `comment_file_of` vs `read_file`: near duplicates (kernel spec, medium).
- `attachments::store::check_upload`: only the route pre-flight uses it.

## Deviations from the TypeScript

- File content is `bytea`: `FileContent.content` and `comment_file_of` give bytes, no base64; the caller encodes where it needs base64.
- `read_file` and `comment_file_of` skip rows whose `content` is NULL (the column is nullable now); the TypeScript would have thrown on parse.
- `knowledge`: `Knowledge { pool, forges, clock }` replaces `payload`; the forge of a source is `forges.forge(connection_id)` (the `Forges` trait in `state.rs`), so a source can use its own Connection. The back-off clock is the injected `Clock`, not `Date.now()`. Failure markers use the millisecond ISO form `2026-11-19T10:00:00.000Z` as `toISOString()` does.
- `knowledge`: an error while writing the chunks of a source (database) is treated like a forge error: logged, failure marker, old chunks kept (inside the TypeScript `try`, too). Errors of the workspace/targets queries and of saving the state are returned.
- `Knowledge::search` takes `limit` and `product` explicitly (TypeScript defaults: 20, none). The query alone is `knowledge::search::find(db, ...)`.
- Chunks are inserted with one `unnest` statement per source, not batches of 200.
- `UploadRefused` is `ApiError`: 400 `Invalid`, 409 `Stale`, 404/410/413/415 `Refused` with the sentence (404 carries its sentence, unlike `ApiError::NotFound`).
- `receive_upload` locks with `db::with_record_lock` (advisory lock shared with `advance`) and `FOR UPDATE OF a` on the attachment, not `FOR UPDATE` on the record row.
- An empty body is not special in the store (bytes that sniff as nothing give 415); the route answers 400 for no body.
