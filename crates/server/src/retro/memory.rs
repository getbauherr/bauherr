//! The Memory page and the action that saves a document.

use std::collections::HashMap;

use bauherr_core::decisions::may_decide;
use bauherr_core::retro::memory::DocumentScope;
use bauherr_core::views::instruction_files::InstructionFilesView;
use bauherr_core::views::iso::iso;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::actions::ActionResult;
use super::{MemoryError, Result, Who};
use crate::error::ApiError;
use crate::state::AppState;
use crate::store::StoreError;
use crate::store::memory::{
    DOCUMENT_MAX_LINES, DocumentReason, DocumentTarget, document_versions, read_document,
    save_document,
};
use crate::views::instruction_files::instruction_files_of;
use crate::views::memory_products::{MemoryProduct, memory_products};

const BAD_INPUT: &str = "Pick a document to save.";

/// Which document the page or the editor means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DocumentChoice {
    #[ts(type = "\"factory\" | \"workspace\" | \"product\"")]
    pub scope: DocumentScope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub product: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MemoryVersion {
    pub id: i64,
    pub body: String,
    /// The account id of who saved it.
    pub author: String,
    pub author_email: Option<String>,
    #[ts(type = "\"edited\" | \"retro\"")]
    pub reason: DocumentReason,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MemoryView {
    pub products: Vec<MemoryProduct>,
    /// The scope value the page shows: `factory`, `workspace` or `product-<id>`.
    pub current: String,
    pub choice: DocumentChoice,
    pub body: String,
    pub versions: Vec<MemoryVersion>,
    pub max_lines: usize,
    pub may_change: bool,
    pub repo_files: Option<InstructionFilesView>,
}

/// `GET /api/memory`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct MemoryQuery {
    pub scope: Option<String>,
    pub product: Option<String>,
}

/// `POST /api/memory/document`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct SaveDocumentRequest {
    #[ts(type = "\"factory\" | \"workspace\" | \"product\"")]
    pub scope: DocumentScope,
    #[serde(default)]
    #[ts(optional)]
    pub product: Option<i64>,
    pub body: String,
}

fn target_of(choice: DocumentChoice, workspace: i64) -> DocumentTarget {
    match (choice.scope, choice.product) {
        (DocumentScope::Factory, _) => DocumentTarget::Factory,
        (DocumentScope::Product, Some(product)) => DocumentTarget::Product { workspace, product },
        _ => DocumentTarget::Workspace { workspace },
    }
}

/// The scope the query names; else the first Product's, else the Workspace's.
fn pick_scope(products: &[MemoryProduct], query: &MemoryQuery) -> (String, DocumentChoice) {
    let asked = query.scope.clone().or_else(|| {
        query
            .product
            .as_ref()
            .filter(|product| !product.is_empty())
            .map(|product| format!("product-{product}"))
    });
    let product = |product: &MemoryProduct| {
        (
            format!("product-{}", product.id),
            DocumentChoice {
                scope: DocumentScope::Product,
                product: Some(product.id),
            },
        )
    };
    let workspace = || {
        (
            "workspace".to_owned(),
            DocumentChoice {
                scope: DocumentScope::Workspace,
                product: None,
            },
        )
    };
    match asked.as_deref() {
        Some("factory") => (
            "factory".to_owned(),
            DocumentChoice {
                scope: DocumentScope::Factory,
                product: None,
            },
        ),
        Some("workspace") => workspace(),
        asked => products
            .iter()
            .map(product)
            .find(|(value, _)| Some(value.as_str()) == asked)
            .or_else(|| products.first().map(product))
            .unwrap_or_else(workspace),
    }
}

async fn authors(state: &AppState, authors: &[&str]) -> Result<HashMap<String, String>> {
    let ids: Vec<i64> = authors.iter().filter_map(|id| id.parse().ok()).collect();
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, email FROM accounts WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(&state.pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, email)| (id.to_string(), email))
        .collect())
}

/// The document the query picks with its versions and who saved them, whether this person may change it,
/// and for a Product document the instruction files of its repository.
pub async fn memory_view(state: &AppState, who: &Who, query: &MemoryQuery) -> Result<MemoryView> {
    let products = memory_products(&state.pool, who.workspace).await?;
    let (current, choice) = pick_scope(&products, query);
    let target = target_of(choice, who.workspace);
    let body = read_document(&state.pool, target).await?;
    let stored = document_versions(&state.pool, target).await?;
    let emails = authors(
        state,
        &stored
            .iter()
            .map(|version| version.author.as_str())
            .collect::<Vec<_>>(),
    )
    .await?;
    let repo_files = match target {
        DocumentTarget::Product { product, .. } => {
            let mut conn = state.pool.acquire().await?;
            Some(instruction_files_of(&mut conn, who.workspace, product).await?)
        }
        _ => None,
    };
    let may_change = match target {
        DocumentTarget::Factory => who.person.role == "admin",
        _ => may_decide(&who.person, who.workspace),
    };
    Ok(MemoryView {
        products,
        current,
        choice,
        body,
        versions: stored
            .into_iter()
            .map(|version| MemoryVersion {
                author_email: emails.get(&version.author).cloned(),
                id: version.id,
                body: version.body,
                author: version.author,
                reason: version.reason,
                at: iso(&version.at),
            })
            .collect(),
        max_lines: DOCUMENT_MAX_LINES,
        may_change,
        repo_files,
    })
}

/// Saves a document as an edit. A product that is not the Workspace's is a missing page; any other refusal
/// is the sentence the editor shows.
pub async fn save_document_action(
    state: &AppState,
    who: &Who,
    request: &SaveDocumentRequest,
) -> Result<ActionResult, ApiError> {
    let bad_input = || {
        Ok(ActionResult {
            error: Some(BAD_INPUT.to_owned()),
        })
    };
    let missing = request.scope == DocumentScope::Product && request.product.is_none();
    if missing || request.product.is_some_and(|product| product <= 0) {
        return bad_input();
    }
    let target = target_of(
        DocumentChoice {
            scope: request.scope,
            product: request.product,
        },
        who.workspace,
    );
    let mut conn = state.pool.acquire().await?;
    match save_document(
        &mut conn,
        &who.person,
        target,
        &request.body,
        DocumentReason::Edited,
    )
    .await
    {
        Ok(_) => Ok(ActionResult::default()),
        Err(StoreError::Memory(refusal)) => match MemoryError::from(refusal) {
            MemoryError::NotFound(_) => Err(ApiError::NotFound),
            other => Ok(ActionResult {
                error: Some(other.to_string()),
            }),
        },
        Err(other) => Err(super::Error::from(other).into()),
    }
}
