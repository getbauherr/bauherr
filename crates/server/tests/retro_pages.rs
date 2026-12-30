#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod retro_support;
mod writer_support;

use bauherr_core::insights::range::{RangeError, RangeInput};
use bauherr_core::retro::schema::{Counts, RetroError, RetroState};
use bauherr_server::error::ApiError;
use bauherr_server::forge_io::writer::WriteError;
use bauherr_server::retro::actions::{StartRetroRequest, start_retro_action};
use bauherr_server::retro::converse::{prepare_opening, start_retro};
use bauherr_server::retro::range::range_of;
use bauherr_server::retro::store::load_retro;
use bauherr_server::retro::views::{
    RetroStartQuery, retro_outcome_view, retro_start_view, retro_view,
};
use bauherr_server::retro::{Error, Who};
use common::{NOW, at, product, workspace};
use retro_support::{Model, Rig, ago};
use sqlx::PgPool;

const REPO: &str = "acme/app";

fn query(pairs: &[(&str, &str)]) -> RetroStartQuery {
    let get = |key: &str| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
    };
    RetroStartQuery {
        product: get("product"),
        range: get("range"),
        tag: get("tag"),
        from: get("from"),
        to: get("to"),
        since: get("since"),
    }
}

fn release(rig: &Rig, tag: &str, days_ago: i64) {
    rig.app
        .forge
        .add_release(REPO, tag, "abc", "", Some(ago(days_ago)));
}

#[sqlx::test]
async fn the_conversation_page_lists_the_messages_with_the_figures_on_the_first(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let who = rig.bauherr();
    let id = start_retro(&rig.state, &who, &rig.input()).await.unwrap();
    prepare_opening(&rig.state, &who, id).await.unwrap();
    bauherr_server::retro::converse::send_message(&rig.state, &who, id, "Right.")
        .await
        .unwrap();
    let view = retro_view(&rig.state, &who, id).await.unwrap();
    assert_eq!(
        (view.id, view.label.as_str(), view.state),
        (id, "last ten days", RetroState::Open)
    );
    assert_eq!(view.agreed, ["p2"]);
    assert_eq!(
        view.agreed_proposals
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["p2"]
    );
    assert_eq!(view.entries.len(), 3);
    assert!(view.entries[0].opening.is_some() && view.entries[1].opening.is_none());
    assert!(view.entries[1].proposals.is_empty());
    assert_eq!(view.entries[0].proposals[0].id, "p1");
    assert_eq!(
        view.titles
            .get(&rig.outlier.to_string())
            .map(String::as_str),
        Some("The outlier")
    );
    let json = serde_json::to_value(&view).unwrap();
    assert!(json["entries"][0]["id"].is_string());
    assert_eq!(json["agreedProposals"][0]["id"], "p2");
}

#[sqlx::test]
async fn the_conversation_page_of_another_workspace_or_without_an_opening_is_missing(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let id = start_retro(&rig.state, &rig.bauherr(), &rig.input())
        .await
        .unwrap();
    let other = Who {
        person: rig.person("bauherr"),
        workspace: rig.workspace() + 1,
    };
    assert!(matches!(
        retro_view(&rig.state, &other, id).await,
        Err(Error::Retro(RetroError::NotFound(_)))
    ));
    sqlx::query("UPDATE retros SET opening = NULL WHERE id = $1")
        .bind(id)
        .execute(rig.pool())
        .await
        .unwrap();
    assert!(matches!(
        retro_view(&rig.state, &rig.bauherr(), id).await,
        Err(Error::Retro(RetroError::NotFound(_)))
    ));
    assert!(matches!(
        ApiError::from(Error::Retro(RetroError::NotFound(String::new()))),
        ApiError::NotFound
    ));
}

#[sqlx::test]
async fn the_outcome_page_builds_the_outcome_when_there_is_none(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let who = rig.bauherr();
    let id = start_retro(&rig.state, &who, &rig.input()).await.unwrap();
    prepare_opening(&rig.state, &who, id).await.unwrap();
    let view = retro_outcome_view(&rig.state, &who, id).await.unwrap();
    assert_eq!(
        (view.label.as_str(), view.applied, view.day.as_str()),
        ("last ten days", false, "2026-11-19")
    );
    assert_eq!(
        (view.repos.product.as_str(), view.repos.factory.as_str()),
        (REPO, "acme/factory")
    );
    assert_eq!(view.outcome.documents.len(), 3);
    let retro = load_retro(rig.pool(), rig.workspace(), id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (retro.state, retro.outcome.is_some()),
        (RetroState::Outcome, true)
    );
}

#[sqlx::test]
async fn the_start_page_offers_the_products_with_a_repository_their_tags_and_what_the_range_holds(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let who = rig.bauherr();
    for (tag, days) in [("v1.2.0", 3), ("v1.10.0", 2), ("v1.0.0", 9), ("nightly", 1)] {
        release(&rig, tag, days);
    }
    let view = retro_start_view(
        &rig.state,
        &who,
        &query(&[("product", &rig.world.product.to_string())]),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        view.products
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>(),
        ["factory", "p"]
    );
    assert_eq!(view.product.id, rig.world.product);
    assert_eq!(view.tags, ["v1.10.0", "v1.2.0", "v1.0.0"]);
    assert!(view.last.is_none() && view.since.is_none());
    let range = view.range.unwrap();
    assert_eq!(
        (range.from.as_str(), range.to.as_str()),
        ("2026-10-20T10:00:00.000Z", "2026-11-19T10:00:00.000Z")
    );
    assert_eq!(
        view.preview,
        Some(Counts {
            accepted: 6,
            runs: 6,
            questions: 0
        })
    );
    let by_tag = retro_start_view(
        &rig.state,
        &who,
        &query(&[
            ("product", &rig.world.product.to_string()),
            ("range", "tag"),
            ("tag", "v1.2.0"),
        ]),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        by_tag.preview,
        Some(Counts {
            accepted: 3,
            runs: 3,
            questions: 0
        })
    );
    let default_tag = retro_start_view(
        &rig.state,
        &who,
        &query(&[
            ("product", &rig.world.product.to_string()),
            ("range", "tag"),
        ]),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        default_tag.preview,
        Some(Counts {
            accepted: 2,
            runs: 2,
            questions: 0
        })
    );
    let first = retro_start_view(&rig.state, &who, &query(&[]))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.product.name, "factory");
    assert!(first.tags.is_empty());
}

#[sqlx::test]
async fn the_start_page_runs_on_from_the_last_retro(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let who = rig.bauherr();
    let id = start_retro(&rig.state, &who, &rig.input()).await.unwrap();
    let asked = query(&[("product", &rig.world.product.to_string())]);
    let view = retro_start_view(&rig.state, &who, &asked)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(view.last.as_ref().map(|last| last.id), Some(id));
    assert_eq!(view.since.as_deref(), Some("2026-11-19"));
    assert_eq!(view.range.unwrap().from, "2026-11-19T00:00:00.000Z");
    assert_eq!(
        view.preview,
        Some(Counts {
            accepted: 0,
            runs: 0,
            questions: 0
        })
    );
    let json = serde_json::to_value(view.last.unwrap()).unwrap();
    assert_eq!(json["from"], "2026-11-09T10:00:00.000Z");
    assert_eq!(json["createdBy"], "bauherr-1");
}

#[sqlx::test]
async fn the_start_page_is_empty_when_no_product_has_a_repository(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let empty = workspace(rig.pool(), "empty").await;
    product(rig.pool(), empty, "bare").await;
    let who = Who {
        person: rig.person("bauherr"),
        workspace: empty,
    };
    assert!(
        retro_start_view(&rig.state, &who, &query(&[]))
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test]
async fn a_tag_or_the_last_release_is_read_from_the_repository(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let (ws, product) = (rig.workspace(), rig.world.product);
    release(&rig, "v1.0.0", 8);
    release(&rig, "v1.1.0", 4);
    let now = at(NOW);
    let tag = range_of(
        &rig.state,
        ws,
        product,
        &RangeInput::Tag("v1.0.0".into()),
        now,
    )
    .await
    .unwrap();
    assert_eq!((tag.from, tag.to), (ago(8), now));
    let last = range_of(&rig.state, ws, product, &RangeInput::LastRelease, now)
        .await
        .unwrap();
    assert_eq!(last.from, ago(4));
    let missing = range_of(&rig.state, ws, product, &RangeInput::Tag("v9".into()), now)
        .await
        .unwrap_err();
    assert!(matches!(missing, Error::Range(RangeError::NoDate(tag)) if tag == "v9"));
    let bare = product_without_repository(&rig).await;
    let error = range_of(&rig.state, ws, bare, &RangeInput::LastRelease, now)
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Write(WriteError::TargetNotFound(_))));
    let dates = RangeInput::Dates {
        from: ago(1),
        to: ago(2),
    };
    let backwards = range_of(&rig.state, ws, product, &dates, now)
        .await
        .unwrap_err();
    assert_eq!(backwards.to_string(), "a range must start before it ends");
}

async fn product_without_repository(rig: &Rig) -> i64 {
    product(rig.pool(), rig.workspace(), "bare").await
}

#[sqlx::test]
async fn the_start_action_reads_its_form_names_the_retro_and_answers_neither_for_an_unusable_one(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let who = rig.bauherr();
    release(&rig, "v1.2.0", 3);
    let form = |range: &str, tag: &str, from: &str, to: &str| StartRetroRequest {
        product: rig.world.product.to_string(),
        range: range.to_owned(),
        tag: tag.to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
        since: String::new(),
    };
    let by_tag = start_retro_action(&rig.state, &who, &form("tag", "v1.2.0", "", ""))
        .await
        .unwrap();
    let by_dates = start_retro_action(
        &rig.state,
        &who,
        &form("dates", "", "2026-11-05", "2026-11-19"),
    )
    .await
    .unwrap();
    let since = start_retro_action(&rig.state, &who, &form("last", "", "", ""))
        .await
        .unwrap();
    let ws = rig.workspace();
    let label = |id: Option<i64>| {
        let pool = rig.pool().clone();
        async move {
            load_retro(&pool, ws, id.unwrap())
                .await
                .unwrap()
                .unwrap()
                .label
        }
    };
    assert_eq!(label(by_tag.id).await, "Since v1.2.0");
    assert_eq!(label(by_dates.id).await, "5 Nov to 19 Nov");
    assert_eq!(label(since.id).await, "Last 30 days (no earlier Retro)");
    for unusable in [
        form("dates", "", "2026-11-19", "2026-11-05"),
        form("dates", "", "", ""),
        StartRetroRequest {
            product: "x".into(),
            ..form("tag", "v1.2.0", "", "")
        },
    ] {
        let result = start_retro_action(&rig.state, &who, &unusable)
            .await
            .unwrap();
        assert_eq!((result.id, result.error), (None, None));
    }
    let owner = rig.who("product-owner");
    let refused = start_retro_action(&rig.state, &owner, &form("tag", "v1.2.0", "", ""))
        .await
        .unwrap();
    assert_eq!(
        refused.error.as_deref(),
        Some("Only a Bauherr of this Workspace holds a Retro.")
    );
    let undated = start_retro_action(&rig.state, &who, &form("tag", "v9", "", "")).await;
    assert!(matches!(undated, Err(ApiError::Internal(_))));
}
