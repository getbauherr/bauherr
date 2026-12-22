# forge-kit notes

Slice: `crates/forge` `text.rs`, `probe.rs`, `http/`.

## Defects

- `probe.rs` (TS `release-probe.ts`): the SSRF guard is a hostname regex only; a DNS name that resolves to a private address passes. Suggested fix: resolve and refuse private ranges before the request.
- `text.rs` (TS `body-convention.ts`): a line `Parent:` followed by only whitespace is read by the TS regex as the value of one space; ported as "no value". Harmless.

## Dropped

- Nothing.

## Reduce later

- `Answer` carries `link` only; the stored `content-type` of the ETag entry (design 5) has no reader and is not kept.
- GitHub paginate followed any `Link`; the kit now refuses another origin for both forges (design 5).

## Deviations

- `pages` does not add `per_page=100`: callers pass it in the path, as in TypeScript.
- Non-2xx answers that stay final after the retries (including a final 429) are `ForgeError::from_status` errors, so a final 429 is `Rejected { status: 429 }`.
- `Call::post/put/patch` take a `serde_json::Value`.
