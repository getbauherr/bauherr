//! What the routes of the releases page call (`port/design/api.md` 2.8). A write answers `ActionResult`: a
//! refusal the page shows is its `error`; a Product that is not one of the Workspace is `NotFound`.

use axum::http::StatusCode;
use bauherr_core::releases::edits::ItemEdit;
use bauherr_core::releases::notes::Kind;
use bauherr_core::releases::run_steps::RunOption;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::notes_store::{NotesAt, UNRELEASED, add_item, edit_item, remove_item, write_notes_for};
use super::panel::{ReleasePanel, release_panel};
use super::run::{Releaser, StartInput};
use super::view::{ReleasesView, releases_page};
use super::{ProductAt, ReleaseError};
use crate::error::ApiError;

type Result<T> = std::result::Result<T, ApiError>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ReleasesPageView {
    pub view: ReleasesView,
    pub panel: Option<ReleasePanel>,
}

/// The answer of a write: empty when done, `error` when refused with a sentence for the person.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ActionResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct NoteEditRequest {
    pub item: String,
    pub title: String,
    pub text: String,
    pub area: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct NoteAddRequest {
    /// `new` or `fixed`; anything else adds nothing.
    pub kind: String,
    pub title: String,
    pub text: String,
    pub area: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct NoteRef {
    pub item: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct ReleaseStartRequest {
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, TS)]
#[ts(export)]
pub struct ReleaseAnswerRequest {
    /// The id of the run; anything that is no id answers nothing.
    pub run: String,
    /// `check-again` or `release-fixed-later`; anything else answers nothing.
    pub option: String,
}

fn answered(done: std::result::Result<(), ReleaseError>) -> Result<ActionResult> {
    match done {
        Ok(()) => Ok(ActionResult::default()),
        Err(ReleaseError::Refused(sentence)) => Ok(ActionResult {
            error: Some(sentence),
        }),
        Err(ReleaseError::Write(error)) => Err(ApiError::Refused(
            StatusCode::BAD_GATEWAY,
            error.to_string(),
        )),
        Err(ReleaseError::Connect(error)) => Err(error),
        Err(ReleaseError::NoRandom) => Err(ApiError::Internal(Box::new(ReleaseError::NoRandom))),
        Err(ReleaseError::Db(error)) => Err(error.into()),
    }
}

/// `GET /api/releases`: the page of `product`, or of the first Product by name, with its release control.
pub async fn releases_page_view(
    releaser: &Releaser,
    workspace: i64,
    product: Option<i64>,
) -> Result<ReleasesPageView> {
    let mut conn = releaser.pool.acquire().await?;
    let view = releases_page(&mut conn, workspace, product).await?;
    let panel = match &view.product {
        Some(product) => {
            let at = ProductAt {
                workspace,
                product: product.id,
            };
            release_panel(&mut conn, at, releaser.clock.now()).await?
        }
        None => None,
    };
    Ok(ReleasesPageView { view, panel })
}

async fn in_product(releaser: &Releaser, at: ProductAt) -> Result<ReleasesView> {
    let mut conn = releaser.pool.acquire().await?;
    let view = releases_page(&mut conn, at.workspace, Some(at.product)).await?;
    if view.product.as_ref().map(|product| product.id) != Some(at.product) {
        return Err(ApiError::NotFound);
    }
    Ok(view)
}

fn unreleased(at: ProductAt) -> NotesAt<'static> {
    NotesAt {
        workspace: at.workspace,
        product: at.product,
        version: UNRELEASED,
    }
}

/// `POST /api/releases/{product}/notes/write`: words the notes of what is merged since the last release.
pub async fn write_notes(releaser: &Releaser, at: ProductAt) -> Result<ActionResult> {
    let view = in_product(releaser, at).await?;
    let tickets = view.ready.map(|ready| ready.tickets).unwrap_or_default();
    let notes = unreleased(at);
    answered(write_notes_for(&releaser.pool, releaser.llm.as_ref(), &notes, &tickets).await)
}

/// `POST /api/releases/{product}/notes/edit`.
pub async fn edit_note(
    releaser: &Releaser,
    at: ProductAt,
    request: NoteEditRequest,
) -> Result<ActionResult> {
    in_product(releaser, at).await?;
    let edit = ItemEdit {
        title: request.title,
        text: request.text,
        area: request.area,
    };
    edit_item(&releaser.pool, &unreleased(at), &request.item, &edit).await?;
    Ok(ActionResult::default())
}

/// `POST /api/releases/{product}/notes/add`.
pub async fn add_note(
    releaser: &Releaser,
    at: ProductAt,
    request: NoteAddRequest,
) -> Result<ActionResult> {
    let view = in_product(releaser, at).await?;
    let kind = match request.kind.as_str() {
        "new" => Kind::New,
        "fixed" => Kind::Fixed,
        _ => return Ok(ActionResult::default()),
    };
    let edit = ItemEdit {
        title: request.title,
        text: request.text,
        area: request.area,
    };
    let release: Vec<i64> = view
        .ready
        .map(|ready| ready.tickets.iter().map(|ticket| ticket.number).collect())
        .unwrap_or_default();
    answered(add_item(&releaser.pool, &unreleased(at), kind, &edit, &release).await)
}

/// `POST /api/releases/{product}/notes/remove`.
pub async fn remove_note(
    releaser: &Releaser,
    at: ProductAt,
    request: &NoteRef,
) -> Result<ActionResult> {
    in_product(releaser, at).await?;
    remove_item(&releaser.pool, &unreleased(at), &request.item).await?;
    Ok(ActionResult::default())
}

/// `POST /api/releases/{product}/start`: starts the release of the version. `public_url` is the address
/// people open Bauherr at: the forge release links to the notes there.
pub async fn start_release(
    releaser: &Releaser,
    at: ProductAt,
    request: &ReleaseStartRequest,
    public_url: &str,
) -> Result<ActionResult> {
    in_product(releaser, at).await?;
    let input = StartInput {
        at,
        version: request.version.trim().to_owned(),
        notes_link: format!("{public_url}/releases?product={}#notes", at.product),
    };
    answered(releaser.start(&input).await.map(|_| ()))
}

/// `POST /api/releases/{product}/answer`: the owner's answer to a failed run.
pub async fn answer_release(
    releaser: &Releaser,
    at: ProductAt,
    request: &ReleaseAnswerRequest,
) -> Result<ActionResult> {
    in_product(releaser, at).await?;
    let run = request.run.trim().parse::<i64>().ok().filter(|id| *id > 0);
    let (Some(run), Some(option)) = (run, RunOption::from_word(&request.option)) else {
        return Ok(ActionResult::default());
    };
    answered(releaser.answer(at, run, option).await)
}
