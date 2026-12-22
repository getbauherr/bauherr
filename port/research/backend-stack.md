# Backend stack for the Rust port (research, 2026-12-22)

Versions verified against crates.io API / GitHub releases on 2026-12-22. "Maint." = released within the last 12 months unless noted.
Toolchain: Rust stable 1.100.1 (2026-11-27), edition 2024. MSRV of picks: axum 1.80, sqlx 1.94 (sqlx 0.9.0 notes), rmcp 1.88. So pin `rust-version = "1.94"`.

## Decision table

| Need | Pick | Version (latest stable, release date) | Why | Rejected |
|---|---|---|---|---|
| Workspace | 4 crates (see below) | - | Compile-time boundaries only where they pay off | 1 crate (CLI would drag sqlx/axum); 10+ micro-crates (slow link, churn) |
| HTTP framework | axum | 0.8.9 (2026-04-14); no 0.9 yet, unreleased main has breaking `serve` changes | Tokio-team, tower-native, boring; 215M recent dl | actix-web (own runtime/ecosystem), poem, loco (framework, too opinionated) |
| Middleware | tower + tower-http | tower 0.5.3 (2026-01); tower-http 0.7.1 (2026-08-31) | Trace, Timeout, Compression, ServeDir (ETag in 0.7), CORS, request-id | hand-rolled middleware |
| Extra extractors | axum-extra (features: `cookie`, `typed-header` only if needed) | 0.12.7 (2026-12-22) | Cookie jar, TypedHeader | - |
| Runtime | tokio (features `rt-multi-thread,macros,signal,process,sync,time,fs`) | 1.55.0 (2026-12-20) | Needed for sqlx, axum, child processes (runner) | async-std (dead), smol |
| DB access | sqlx (postgres) | 0.9.1 (2026-11-18) | Plain SQL, async, compile-time checked, migrations + test DBs built in; matches hand-written schema | diesel 2.4.1 (sync, DSL, needs diesel-async), sea-orm 2.0.4 (ORM layer on top of sqlx; schema is hand-written, no benefit), cornucopia/toasty (small) |
| DB CLI | sqlx-cli (dev/CI only) | 0.9.1 | `migrate add/run`, `prepare` | - |
| Errors (libs) | thiserror | 2.0.21 (2026-09-23) | Typed enums | snafu |
| Errors (bin glue) | anyhow | 1.0.105 (2026-11-23) | `main`, worker top level, CLI only | eyre/color-eyre |
| Config | clap derive + `env` feature | clap 4.6.10 (2026-11-24) | CLI already needs clap; `#[arg(long, env)]` gives flags + env in one struct; zero extra deps | figment 0.10.19 (last release 2024-05, stale), envy 0.4.2 (2021, dead), config 0.15 (heavy for ~15 vars) |
| Serialization | serde + serde_json | 1.0.230 / 1.0.157 | Standard | - |
| Time | chrono (features `serde,clock`) | 0.4.46 (2026-12-10) | sqlx `chrono` feature -> `DateTime<Utc>` <-> timestamptz; RFC3339 serde default; used by reqwest-adjacent crates | time 0.3.55 (maintained, fine; pick one only), jiff (sqlx support not verified) |
| IDs | uuid (`v7,serde`) | 1.29.3 (2026-11-17) | v7 = time-sortable PKs, good index locality | ulid, serial ids (only if old ids must be kept; see Postgres notes) |
| Logging | tracing + tracing-subscriber (`env-filter,json`) | 0.1.45 / 0.3.24 (2026-12-14) | Spans across tokio tasks; tower-http TraceLayer emits to it | log+env_logger, slog |
| HTTP client (forges) | reqwest (`default-features=false, features=["rustls","json","stream"]`) | 0.13.5 (2026-09-08) | In 0.13 `default-tls = rustls` already (aws-lc-rs) | ureq (sync), hyper direct, octocrab (heavy; GitHub only; decide in the adapters research) |
| Shutdown/tasks | tokio-util (`CancellationToken`, `TaskTracker`) | 0.7.20 (2026-10-09) | Same token for server + workers | custom channels |
| SSE / streams | axum `response::Sse` + tokio-stream | tokio-stream 0.1.19 (2026-07) | Live run output; `PgListener` -> `BroadcastStream` | WebSocket (tokio-tungstenite 0.30) unless the SPA needs bidirectional |
| Job queue | sqlx + `FOR UPDATE SKIP LOCKED` | - | One table, no dep; existing partial index `stage_runs_one_live_per_record_idx` shows the model is already Postgres-native | apalis, faktory, sidekiq-rs, redis |
| MCP server | rmcp | 3.17.0 (2026-12-22; 81 releases, very active, `modelcontextprotocol/rust-sdk`, Apache-2.0) | Official-org SDK; streamable HTTP can be nested into the axum router | hand-rolled JSON-RPC (more code, protocol drift) |
| SPA serving | tower-http `ServeDir` + `ServeFile` fallback (`fs`) | 0.7.1 | No dep, ETag/range/precompressed; dist dir copied into the image | rust-embed 8.14.0 (single binary, fine; choose if the CLI must ship the UI), include_dir 0.7.4 (stale since 2024-06) |
| TS types for SPA (optional) | ts-rs | 12.0.1 (2026-01-31) | `#[derive(TS)]` on API DTOs -> `.ts`, one source of truth | utoipa 6.0.0 + codegen (more moving parts), schemars 1.2.3 |
| Allocator | none at first; add mimalloc 0.1.52 only if musl | - | glibc malloc is fine for a glibc build | jemalloc (tikv-jemallocator 0.8.0) |
| Tests | built-in + `#[sqlx::test]` + `tower::ServiceExt::oneshot` | - | No test-server crate needed | axum-test 21.1.0 (ok but extra), wiremock 0.6.5 (last release 2025-08; ok for forge HTTP mocks), insta 1.49.0 (snapshots, optional) |
| Test runner | cargo-nextest | 0.9.154 (2026-12-14) | Per-test process, parallel, retries, JUnit | `cargo test` (still needed for doctests) |
| Supply chain | cargo-deny | 0.22.3 (2026-12-03) | licenses, advisories, bans, duplicates | cargo-audit alone |
| Docker caching | cargo-chef | 0.1.79 (2026-12-22) | Dependency layer cache | BuildKit cache mounts (also fine, simpler; see Docker) |
| CI cache | Swatinem/rust-cache | v2.9.3 (2026-10-20) | Standard | sccache 0.22.0 (only with a remote store) |

Deliberately not added: ORM, DI container, `async-trait` (native async fn in traits; use `dyn` only via enum or `Box<dyn Future>` where object safety is needed), `lazy_static`/`once_cell` (std `LazyLock`), `futures` (use `tokio-stream`/`std` unless a combinator is missing), `env_logger`, `dotenvy` (compose/systemd provide env; sqlx macros read `.env` at build time themselves).

## Workspace layout

```
Cargo.toml                # [workspace], resolver = "3", [workspace.dependencies], [workspace.lints]
crates/
  bauherr-types/          # serde DTOs shared by API, CLI, MCP (+ ts-rs derives). No sqlx, no tokio.
  bauherr-forge/          # forge adapters (GitHub/GitLab/...): trait + reqwest impls. No sqlx.
  bauherr-server/         # lib+bin: db (sqlx), engine, worker, runner (spawns claude CLI/git), api (axum), mcp (rmcp), SPA serving
  bauherr-cli/            # bin: clap client over the HTTP API (small, no sqlx/axum), shipped to dev machines
migrations/               # owned by bauherr-server (path: crates/bauherr-server/migrations)
.sqlx/                    # offline query cache, committed
web/                      # React SPA (vite), builds to web/dist
```

Rule: one crate until a boundary pays for itself. Splits justified here: (1) CLI must not compile sqlx/axum, (2) forge adapters are independently testable with HTTP mocks and have no DB, (3) types are shared by 3 consumers. Engine/worker/runner/api/mcp stay as **modules** of `bauherr-server` (they all share `AppState` and the DB; splitting them makes cyclic-dependency pressure and 3x boilerplate). Reconsider only when incremental builds of `bauherr-server` exceed ~60s; then peel `engine` into a crate. One binary, subcommands: `bauherr-server serve | worker | migrate | mcp-stdio`.

Root `Cargo.toml` sketch:

```toml
[workspace]
members = ["crates/*"]
resolver = "3"

[workspace.package]
edition = "2024"
rust-version = "1.94"
license = "Apache-2.0" # confirm with repo LICENSE

[workspace.dependencies]
axum = { version = "0.8", features = ["macros"] }
tokio = { version = "1", features = ["rt-multi-thread", "macros", "signal", "process", "sync", "time", "fs"] }
sqlx = { version = "0.9", default-features = false, features = ["runtime-tokio", "tls-rustls-ring-webpki", "postgres", "migrate", "macros", "chrono", "uuid", "json"] }
tower-http = { version = "0.7", features = ["trace", "timeout", "compression-gzip", "fs", "request-id", "set-header"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
anyhow = "1"
tracing = "0.1"
chrono = { version = "0.4", default-features = false, features = ["serde", "clock"] }
uuid = { version = "1", features = ["v7", "serde"] }

[workspace.lints.rust]
unsafe_code = "forbid"
[workspace.lints.clippy]
all = { level = "warn", priority = -1 }
pedantic = { level = "warn", priority = -1 }
module_name_repetitions = "allow"
missing_errors_doc = "allow"
missing_panics_doc = "allow"
unwrap_used = "warn"      # tests: allow via clippy.toml allow-unwrap-in-tests = true
dbg_macro = "warn"

[profile.dev]
debug = "line-tables-only"   # faster link, still usable backtraces
[profile.dev.package."*"]
opt-level = 1                # deps only; sqlx macros/crypto not painfully slow in tests
[profile.release]
lto = "thin"
codegen-units = 16
strip = "symbols"
panic = "unwind"             # tokio/axum catch task panics; abort only if you drop that need
```

Each crate: `[lints] workspace = true`.

## axum 0.8 idioms

- Path syntax is `/{id}` and `/{*rest}`; the old `/:id` panics at startup.
- Handlers/services added to `Router` must be `Sync`. No `async_trait` needed for custom extractors (native async in traits).
- `Option<Path<T>>`/`Option<Query<T>>` no longer swallow errors; do not rely on them for "optional".
- `axum::serve(listener, app).with_graceful_shutdown(fut)`. On main (unreleased 0.9): `serve` gets hyper default `header_read_timeout`, `tower-log` leaves default features, nested-router fallbacks merge. Pin `0.8` and re-read the changelog when 0.9 lands.
- State: one `#[derive(Clone)] struct AppState { db: PgPool, cfg: Arc<Config>, ... }` with `Router::with_state`. Prefer `State<AppState>` over `Extension`. Sub-state via `FromRef` only if a handler set grows.
- Router composition: one `fn router() -> Router<AppState>` per module, `.merge()` / `.nest("/api/v1", ...)`.
- Layer order: `ServiceBuilder` applies top-to-bottom (outermost first): request-id -> trace -> timeout -> compression -> auth.

```rust
// error.rs
#[derive(thiserror::Error, Debug)]
pub enum AppError {
    #[error("not found")]            NotFound,
    #[error("conflict: {0}")]        Conflict(String),
    #[error("unauthorized")]         Unauthorized,
    #[error("invalid: {0}")]         Invalid(String),
    #[error(transparent)]            Db(#[from] sqlx::Error),
    #[error(transparent)]            Other(#[from] anyhow::Error),
}
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, msg) = match &self {
            Self::NotFound => (StatusCode::NOT_FOUND, self.to_string()),
            Self::Conflict(_) => (StatusCode::CONFLICT, self.to_string()),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, self.to_string()),
            Self::Invalid(_) => (StatusCode::UNPROCESSABLE_ENTITY, self.to_string()),
            Self::Db(sqlx::Error::RowNotFound) => (StatusCode::NOT_FOUND, "not found".into()),
            Self::Db(sqlx::Error::Database(e)) if e.is_unique_violation() => (StatusCode::CONFLICT, "conflict".into()),
            Self::Db(_) | Self::Other(_) => {
                tracing::error!(error = ?self, "internal");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into()) // never leak details
            }
        };
        (status, Json(serde_json::json!({ "error": msg }))).into_response()
    }
}
pub type Result<T, E = AppError> = std::result::Result<T, E>;
```

```rust
// api/records.rs
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/records", get(list).post(create))
        .route("/records/{id}", get(read))
}
async fn read(State(s): State<AppState>, Path(id): Path<Uuid>) -> Result<Json<Record>> {
    let r = sqlx::query_as!(Record, "SELECT id, title, stage AS \"stage: Stage\" FROM records WHERE id = $1", id)
        .fetch_optional(&s.db).await?.ok_or(AppError::NotFound)?;
    Ok(Json(r))
}
```

```rust
// main.rs
#[derive(clap::Parser)]
struct Cli {
    #[command(subcommand)] cmd: Cmd,
    #[arg(long, env = "DATABASE_URL")] database_url: String,
    #[arg(long, env = "BIND", default_value = "0.0.0.0:3000")] bind: SocketAddr,
    #[arg(long, env = "WEB_DIST", default_value = "web/dist")] web_dist: PathBuf,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn,tower_http=info".into()))
        .with(tracing_subscriber::fmt::layer().json()) // pretty when stdout is a TTY, optional
        .init();
    let cli = Cli::parse();
    let db = PgPoolOptions::new().max_connections(10).acquire_timeout(Duration::from_secs(5)).connect(&cli.database_url).await?;
    sqlx::migrate!().run(&db).await?;                // embeds ./migrations at compile time

    let cancel = CancellationToken::new();
    let tracker = TaskTracker::new();
    tracker.spawn(worker::run(db.clone(), cancel.clone()));
    tracker.close();

    let app = api::router(state).layer(
        ServiceBuilder::new()
            .layer(TraceLayer::new_for_http())
            .layer(TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, Duration::from_secs(30)))); // not for SSE routes: mount those outside this layer
    let app = app.fallback_service(ServeDir::new(&cli.web_dist).fallback(ServeFile::new(cli.web_dist.join("index.html"))));

    let listener = TcpListener::bind(cli.bind).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown({ let c = cancel.clone(); async move { shutdown_signal().await; c.cancel(); } })
        .await?;
    tracker.wait().await;   // workers finish the current unit, release claims
    db.close().await;
    Ok(())
}
async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    tokio::select! { _ = ctrl_c => {}, _ = term.recv() => {} }
}
```

Note `TimeoutLayer::new` is deprecated in recent tower-http in favour of `with_status_code`; verify against docs.rs 0.7.1 when writing code. Long-lived SSE responses: tower-http 0.7 `TimeoutLayer` only bounds request-to-response-headers; `RequestBodyDeadlineLayer`/`ResponseBodyDeadlineLayer` are the new body caps, do not apply them to SSE.

## sqlx 0.9 with Postgres

Decision: **`query!`/`query_as!` macros for static queries + committed `.sqlx/` cache**, runtime `query_as::<_, T>` (`#[derive(FromRow)]`) for dynamic filters/QueryBuilder. Reason: schema is hand-written and ~45 tables; compile-time checking catches column drift during the port, which is the largest risk of a rewrite. Cost: builds need `DATABASE_URL` or `SQLX_OFFLINE=true`; `cargo sqlx prepare --workspace` after every query/migration change.

- Offline: `cargo sqlx prepare --workspace -- --all-targets` writes `.sqlx/*.json`; commit. CI: `SQLX_OFFLINE=true cargo sqlx prepare --workspace --check` fails if stale. Docker/release builds: `SQLX_OFFLINE=true`, no database needed. In 0.9 `SQLX_OFFLINE_DIR` takes precedence; `.env` is no longer searched outside the workspace.
- **0.9 breaking**: `query*()` accept `impl SqlSafeStr`; a dynamically built `String` must be wrapped `AssertSqlSafe(sql)` (this is deliberate SQL-injection friction; use `QueryBuilder::push_bind` for dynamic filters instead). `.sql` migration filenames must match `<version>_<name>.sql` or error. Migrator `set_*` return `&mut Self`. New optional `sqlx.toml`. Forced generic plans can change macro nullability inference on Postgres: when a column is inferred wrongly use `col AS "col!"` / `"col?"`.
- Features: `tls-rustls-ring-webpki` (no OpenSSL, no aws-lc C build) or `tls-rustls-aws-lc-rs`; internal DB inside the compose network may use `sslmode=disable`. Do not enable `all-databases`, `sqlite`, `mysql`.
- Migrations: `migrations/0001_init.sql` etc. (`sqlx migrate add -r`-style reversible files not needed; forward-only, matching "hand-written reduced schema"). Embed with `sqlx::migrate!()`; run at startup in `serve` (single replica) or as separate `migrate` subcommand/init job (multi replica). Never edit an applied migration (checksum mismatch aborts).
- Test DBs: `#[sqlx::test]` creates a fresh database per test and applies `./migrations`; passing tests' DBs are dropped, failing ones kept for debugging. Needs `DATABASE_URL` pointing at a superuser. Fixtures: `#[sqlx::test(fixtures("orgs", "records"))]` from `tests/fixtures/*.sql` (ordered for FKs). Lower `--test-threads`/nextest `test-threads` if Postgres `max_connections` is hit (`PoolTimedOut`).
- Transactions: `let mut tx = pool.begin().await?; ... tx.commit().await?;` Drop = rollback. Pass `&mut *tx` as executor. Functions take `impl Executor`/`&mut PgConnection` so they work inside and outside tx. Keep the claim logic in one statement:

```sql
-- claim next stage run
UPDATE stage_runs SET status='claimed', claimed_at=now(), worker_id=$1
WHERE id = (SELECT id FROM stage_runs WHERE status='queued' ORDER BY created_at
            FOR UPDATE SKIP LOCKED LIMIT 1)
RETURNING *;
```

- JSONB: column `risk_areas jsonb` <-> `sqlx::types::Json<Vec<Area>>` (feature `json`); in macros annotate `risk_areas AS "risk_areas: Json<Vec<Area>>"`. Use typed structs; reserve `serde_json::Value` for truly opaque payloads.
- Enums: replace varchar-with-CHECK (old schema has varchar status cols and 10 `CREATE TYPE`) by either Postgres enums + `#[derive(sqlx::Type)] #[sqlx(type_name = "stage_status", rename_all = "snake_case")]` or `text` + CHECK + `#[sqlx(type_name = "text")]`. Prefer **text + CHECK** (adding a value is a one-line migration, no `ALTER TYPE` transaction caveat); in macros cast with `status AS "status: Status"`.
- Arrays: `text[]` <-> `Vec<String>`; `uuid[]` <-> `Vec<Uuid>`; `= ANY($1)` with a `&[Uuid]` bind. Newtype arrays: 0.9 auto-derives `PgHasArrayType` with `#[derive(Type)]`.
- Notifications: `PgListener::connect_with(&pool)` + `listen("run_events")`; 0.9.1 fixes `try_recv`, ignores notifications when not listening. Use a dedicated connection (not from the request pool budget).
- Pool sizing: workers + API share one pool; start `max_connections = 10`, set `acquire_timeout`; Postgres default max 100.
- sqlx policy note: 0.9.1 added `AI_POLICY.md` (PRs mostly written by agents are rejected). Irrelevant for use, relevant if we plan upstream fixes.

diesel vs sea-orm: diesel is sync (needs diesel-async/bb8) and its DSL fights Postgres-specific SQL (partial indexes, `SKIP LOCKED`, CTEs) that this engine uses; sea-orm is an ORM on top of sqlx and wants a generated entity layer, pointless with a hand-written schema. Plain SQL in sqlx = least code, matches "reduce".

## Errors, config, logging

- thiserror enum per module boundary; `AppError` only at the API edge; engine returns its own `EngineError` with `#[from]`. `anyhow::Result` allowed in `main`, worker loops, and the CLI. Never `unwrap()` outside tests (`clippy.toml`: `allow-unwrap-in-tests = true`).
- Config: one `clap::Parser` struct, secrets via env only (never `--flag` for secrets; shows in `ps`). Wrap secrets in a newtype with a redacting `Debug` (avoid `secrecy` 0.10.3, last release 2024-10; a 10-line newtype suffices).
- Logging: JSON to stdout in containers; `RUST_LOG` filter; spans: `#[tracing::instrument(skip(db), fields(run_id = %id))]` on engine steps. `TraceLayer::new_for_http()` per request; add `SetRequestIdLayer`/`PropagateRequestIdLayer` for correlation. `tracing-appender` not needed (stdout -> Docker/Loki).
- Serde conventions: `#[serde(rename_all = "camelCase")]` on API DTOs (SPA is TS) or `snake_case` everywhere - pick one, the old Payload API shape decides; `#[serde(deny_unknown_fields)]` on inbound request bodies; `Option<T>` + `skip_serializing_if = "Option::is_none"`; enums `#[serde(tag = "type", rename_all = "snake_case")]`; DTOs distinct from DB rows (do not serialize rows directly; keeps columns like tokens from leaking).

## Lint / format / supply chain

- `rustfmt.toml`: `edition = "2024"` only (defaults otherwise; avoid nightly-only options).
- `clippy`: `cargo clippy --workspace --all-targets -- -D warnings` in CI; lints in `[workspace.lints]` (above). `clippy::pedantic` as warn gives noise; trim by allow-list as it appears, not up front.
- `deny.toml` (`cargo deny init`): `[advisories] yanked = "deny"`; `[licenses] allow = ["MIT","Apache-2.0","BSD-3-Clause","ISC","Unicode-3.0","Zlib","MPL-2.0","CC0-1.0"]` (adjust to what `cargo deny check licenses` reports); `[bans] multiple-versions = "warn"`, `wildcards = "deny"`; `[sources] unknown-registry = "deny", unknown-git = "deny"`. Run `cargo deny check` in CI (also on a weekly schedule: advisories appear without code changes).
- Commit `Cargo.lock` (binaries). Note sqlx itself no longer tracks its lockfile, so `cargo install --locked sqlx-cli` fails; install without `--locked` or via `taiki-e/install-action`.

## Build speed

- Linker: since Rust 1.90, x86_64-linux-gnu uses `rust-lld` by default; nothing to configure. On older toolchains or aarch64: `mold` 3.0.0 via `.cargo/config.toml` `[target.x86_64-unknown-linux-gnu] linker="clang" rustflags=["-C","link-arg=-fuse-ld=mold"]`. Not required; do not add by default (confirm 1.90 claim with `rustc -Vv`/release notes before relying on it).
- Dev profile as above (`debug = "line-tables-only"`, deps `opt-level = 1`).
- `cargo check` / `cargo clippy` in the loop; `cargo nextest run` for tests. `bacon` or `cargo watch` optional, not in the repo.
- Keep sqlx `macros` build fast: offline mode in the dev loop is faster than a live DB; `SQLX_OFFLINE=true` in `.cargo/config.toml [env]` is a reasonable default once `.sqlx/` exists.
- Release: `lto="thin"`, `codegen-units=16`; full `lto="fat"`/`codegen-units=1` buys ~5-10% for 2-3x build time. Not worth it here.

## Docker

Runtime needs: the worker/runner shells out to `git` and to the Claude CLI (Node). **distroless has neither**; a pure `distroless/static` image only fits the API/CLI-only binary. Recommend two targets in one Dockerfile:

```dockerfile
# syntax=docker/dockerfile:1
FROM rust:1.100-trixie AS chef
RUN cargo install cargo-chef --locked --version 0.1.79
WORKDIR /app

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS build
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json -p bauherr-server
COPY . .
ENV SQLX_OFFLINE=true
RUN cargo build --release -p bauherr-server

FROM node:24-trixie-slim AS web   # SPA build; version: use the repo's current Node LTS
WORKDIR /web
COPY web/ .
RUN corepack enable && pnpm install --frozen-lockfile && pnpm build   # swap for bun/npm per repo

# full image (server + worker): needs git + claude CLI
FROM debian:trixie-slim AS app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git && rm -rf /var/lib/apt/lists/*
# + claude CLI install step (npm or native binary) if the runner runs in this container
COPY --from=build /app/target/release/bauherr-server /usr/local/bin/
COPY --from=web /web/dist /srv/web
USER 10001
ENV WEB_DIST=/srv/web
ENTRYPOINT ["bauherr-server"]
CMD ["serve"]
```

- glibc build + `gcr.io/distroless/cc-debian13:nonroot` works if git/claude are not needed (build image and runtime both Debian 13, so glibc matches). `distroless/static-debian13` (~2 MiB) needs a musl target (`x86_64-unknown-linux-musl`); with rustls and no C deps that works, but musl's allocator is slow under tokio -> add mimalloc. Pin the `-debian13` suffix; unsuffixed tags will move.
- Alternative to cargo-chef: BuildKit `--mount=type=cache,target=/usr/local/cargo/registry` + `target`; simpler, but cache mounts are not exported to CI layers. Chef is the safer default for GitHub Actions with `cache-to: type=gha`.
- Healthcheck: `GET /healthz` (no DB) and `/readyz` (`SELECT 1`) in the app; compose uses them (no `curl` in slim: implement `bauherr-server healthcheck` subcommand using std `TcpStream`, or `wget` if installed).

## CI (GitHub Actions)

```yaml
name: rust
on: [push, pull_request]
env: { CARGO_TERM_COLOR: always, SQLX_OFFLINE: "true", RUSTFLAGS: "-D warnings" }
jobs:
  check:
    runs-on: ubuntu-latest
    services:
      postgres:
        image: postgres:17
        env: { POSTGRES_PASSWORD: postgres }
        ports: ["5432:5432"]
        options: --health-cmd pg_isready --health-interval 5s --health-retries 10
    env: { DATABASE_URL: postgres://postgres:postgres@localhost:5432/postgres }
    steps:
      - uses: actions/checkout@v4          # pin current major; verify
      - run: rustup show                   # honours rust-toolchain.toml (channel = "1.100", components = rustfmt, clippy)
      - uses: Swatinem/rust-cache@v2       # v2.9.3
      - uses: taiki-e/install-action@v2    # v2.91.6
        with: { tool: "cargo-nextest,cargo-deny,sqlx-cli" }
      - run: cargo fmt --all --check
      - run: cargo clippy --workspace --all-targets -- -D warnings
      - run: cargo sqlx prepare --workspace --check -- --all-targets   # DATABASE_URL needed here, SQLX_OFFLINE must be unset for this step
      - run: cargo nextest run --workspace
      - run: cargo test --workspace --doc
      - run: cargo deny check
```

- Commit `rust-toolchain.toml` rather than using `dtolnay/rust-toolchain` (that action has no GitHub release since 2022; rustup in the runner is enough).
- `sqlx::test` needs a superuser `DATABASE_URL` (the Postgres service above). `sqlx prepare --check` needs the migrated DB: run `sqlx migrate run` first in that step and unset `SQLX_OFFLINE` for it.
- Old repo CI is bun-based; keep a separate `web` job (typecheck/vitest/vite build).

## Pitfalls

1. **sqlx 0.9 `SqlSafeStr`**: copy-pasted 0.8 code that passes `format!()` strings fails to compile; fix with `QueryBuilder`/binds, not blanket `AssertSqlSafe`.
2. **Stale `.sqlx/`**: macros compile offline against the cache; forgetting `cargo sqlx prepare` gives CI-only failures. Gate with `prepare --check`.
3. **Macro nullability** on LEFT JOIN / views / expressions: add `AS "x?"` / `"x!"`.
4. **axum 0.8 path syntax** `{id}`; a leftover `:id` panics at boot, not compile time. Add a smoke test that builds the router.
5. **Extractor order**: body extractors (`Json`, `Form`) must be last in the handler args.
6. **Holding a pool connection across `.await` on external IO** (forge calls, child process, LLM streaming) starves the pool; fetch, release, then call out. Never keep a transaction open across a runner invocation.
7. **Blocking in async**: git2/fs-heavy work or hashing -> `spawn_blocking`; prefer `tokio::process::Command` for git with `kill_on_drop(true)` and a timeout.
8. **SIGTERM in containers**: PID 1 must handle it (tokio signal above); the Dockerfile `ENTRYPOINT` in exec form, otherwise shutdown hangs 10s then SIGKILLs and loses claimed jobs. Add a reaper on startup that requeues `claimed` rows with stale `claimed_at`.
9. **Cancel safety**: dropping the request future cancels handlers mid-await (client disconnect). Do state transitions inside a single transaction or in the worker, not in handlers that spawn-and-forget.
10. **SSE + timeouts/compression**: a global `TimeoutLayer` or gzip layer will break/buffer event streams; mount SSE routes outside those layers, send keep-alive (`Sse::keep_alive`).
11. **uuid v7 and old ids**: Payload used integer serial ids; the import must map old->new ids once (table `legacy_ids` dropped after cutover) or keep `bigint` PKs. Decide in the schema research; do not mix.
12. **`timestamptz` only**; chrono `DateTime<Utc>`. Payload may have stored `timestamp(3) with time zone`; import cleanly.
13. **sqlx::test parallelism** exhausts Postgres connections; set nextest `test-threads` or Postgres `max_connections=200` in CI/dev compose.
14. **Version drift**: axum 0.9 (unreleased) will change `serve` semantics; tower-http 0.7 changed `ServeDir` trailing-slash (404) and 0.7.1 changed error propagation; check the changelog when bumping. rmcp is on 3.x with releases every few days; pin `=` minor and bump deliberately.
15. **reqwest 0.13** default TLS is rustls with aws-lc-rs (C build dependency: needs `cmake`/`clang`-class tools in some images; test the Docker build). Alternative: `rustls-no-provider` + ring, or sqlx `tls-rustls-ring-*` to keep a single provider; mixing providers in one binary is allowed but doubles crypto code.
16. **musl + glibc DNS/allocator** differences if choosing static (see Docker).

## Open points for the orchestrator

- Whether `bauherr-cli` is reduced to an HTTP client or must also work offline against the DB (changes crate split; assumed HTTP client).
- Whether the Claude Agent SDK runner will be re-implemented as spawning the `claude` CLI (assumed) - drives the runtime image choice.
- Forge adapter crate choice (octocrab vs reqwest direct) belongs to the adapters research; this file only fixes `reqwest 0.13.5`.
