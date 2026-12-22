//! The files of a Product's repositories that instruct agents.

use bauherr_core::views::instruction_files::{
    Executor, FileRow, InstructionFilesView, instruction_files_view, unknown_product,
};
use sqlx::{FromRow, PgConnection};

#[derive(FromRow)]
struct State {
    executor: String,
    read: bool,
}

#[derive(FromRow)]
struct File {
    repo: String,
    path: String,
    lines: i32,
    chars: i32,
}

/// The stored instruction files of the Product with how each reaches an agent; an unknown Product has none.
pub async fn instruction_files_of(
    db: &mut PgConnection,
    workspace: i64,
    product: i64,
) -> sqlx::Result<InstructionFilesView> {
    let state: Option<State> = sqlx::query_as(
        "SELECT p.executor, EXISTS (SELECT 1 FROM ticket_sources s WHERE s.product_id = p.id \
           AND s.facts_at IS NOT NULL) AS read \
         FROM products p WHERE p.id = $1 AND p.workspace_id = $2",
    )
    .bind(product)
    .bind(workspace)
    .fetch_optional(&mut *db)
    .await?;
    let Some(state) = state else {
        return Ok(unknown_product());
    };
    let executor = if state.executor == "runner" {
        Executor::Runner
    } else {
        Executor::Session
    };
    let files: Vec<File> = sqlx::query_as(
        "SELECT repo, path, lines, chars FROM repo_instruction_files WHERE workspace_id = $1 AND product_id = $2",
    )
    .bind(workspace)
    .bind(product)
    .fetch_all(db)
    .await?;
    let rows: Vec<FileRow> = files
        .into_iter()
        .map(|file| FileRow {
            repo: file.repo,
            path: file.path,
            lines: i64::from(file.lines),
            chars: i64::from(file.chars),
        })
        .collect();
    Ok(instruction_files_view(executor, state.read, &rows))
}
