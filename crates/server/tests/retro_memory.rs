#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;
mod retro_support;
mod writer_support;

use bauherr_core::retro::memory::DocumentScope;
use bauherr_server::error::ApiError;
use bauherr_server::retro::memory::{
    MemoryQuery, SaveDocumentRequest, memory_view, save_document_action,
};
use bauherr_server::retro::{Who, memory::DocumentChoice};
use bauherr_server::store::memory::{
    DocumentReason, DocumentTarget, document_versions, read_document,
};
use retro_support::{Model, Rig};
use sqlx::PgPool;

fn query(scope: Option<&str>, product: Option<&str>) -> MemoryQuery {
    MemoryQuery {
        scope: scope.map(str::to_owned),
        product: product.map(str::to_owned),
    }
}

fn save(scope: DocumentScope, product: Option<i64>, body: &str) -> SaveDocumentRequest {
    SaveDocumentRequest {
        scope,
        product,
        body: body.to_owned(),
    }
}

#[sqlx::test]
async fn the_page_picks_the_scope_the_query_names_else_the_first_product_else_the_workspace(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let who = rig.bauherr();
    let current = |q: MemoryQuery| {
        let (state, who) = (&rig.state, &who);
        async move { memory_view(state, who, &q).await.unwrap() }
    };
    let by_default = current(query(None, None)).await;
    assert_eq!(
        by_default.current,
        format!("product-{}", rig.factory_product)
    );
    assert_eq!(by_default.products.len(), 2);
    let own = format!("product-{}", rig.world.product);
    assert_eq!(current(query(Some(&own), None)).await.current, own);
    assert_eq!(
        current(query(None, Some(&rig.world.product.to_string())))
            .await
            .current,
        own
    );
    assert_eq!(
        current(query(Some("factory"), Some("1"))).await.choice,
        DocumentChoice {
            scope: DocumentScope::Factory,
            product: None
        }
    );
    assert_eq!(
        current(query(Some("workspace"), None)).await.current,
        "workspace"
    );
    assert_eq!(
        current(query(Some("product-9999"), None)).await.current,
        format!("product-{}", rig.factory_product)
    );
}

#[sqlx::test]
async fn a_page_without_products_falls_back_to_the_workspace_document(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let empty = common::workspace(rig.pool(), "empty").await;
    let who = Who {
        person: rig.person("bauherr"),
        workspace: empty,
    };
    let view = memory_view(&rig.state, &who, &query(None, None))
        .await
        .unwrap();
    assert_eq!(
        (view.current.as_str(), view.body.as_str()),
        ("workspace", "")
    );
    assert!(view.repo_files.is_none() && view.versions.is_empty());
}

#[sqlx::test]
async fn the_page_shows_the_versions_with_who_saved_them_and_who_may_change_the_document(
    pool: PgPool,
) {
    let rig = Rig::new(pool, Model::Fake).await;
    let mut admin = rig.admin();
    admin.person.id = rig.world.account.to_string();
    let product = rig.world.product;
    let saved = save_document_action(
        &rig.state,
        &admin,
        &save(DocumentScope::Product, Some(product), "one"),
    )
    .await
    .unwrap();
    assert!(saved.error.is_none());
    let mut conn = rig.pool().acquire().await.unwrap();
    bauherr_server::store::memory::save_document(
        &mut conn,
        &rig.person("bauherr"),
        DocumentTarget::Product {
            workspace: rig.workspace(),
            product,
        },
        "two",
        DocumentReason::Retro,
    )
    .await
    .unwrap();
    drop(conn);
    let asked = query(None, Some(&product.to_string()));
    let view = memory_view(&rig.state, &rig.bauherr(), &asked)
        .await
        .unwrap();
    assert_eq!(view.body, "two");
    let versions: Vec<_> = view
        .versions
        .iter()
        .map(|v| {
            (
                v.body.as_str(),
                v.author.as_str(),
                v.author_email.as_deref(),
                v.reason,
            )
        })
        .collect();
    let id = rig.world.account.to_string();
    assert_eq!(
        versions,
        [
            ("two", "bauherr-1", None, DocumentReason::Retro),
            (
                "one",
                id.as_str(),
                Some("alpha@example.com"),
                DocumentReason::Edited
            )
        ]
    );
    assert_eq!((view.max_lines, view.may_change), (200, true));
    assert!(view.repo_files.is_some());
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["versions"][0]["reason"], "retro");
    assert!(json["versions"][0]["at"].as_str().unwrap().ends_with('Z'));
    let factory = memory_view(&rig.state, &rig.bauherr(), &query(Some("factory"), None))
        .await
        .unwrap();
    assert!(!factory.may_change);
    assert!(factory.repo_files.is_none());
    let as_admin = memory_view(&rig.state, &rig.admin(), &query(Some("factory"), None))
        .await
        .unwrap();
    assert!(as_admin.may_change);
    let owner = memory_view(&rig.state, &rig.who("product-owner"), &asked)
        .await
        .unwrap();
    assert!(!owner.may_change);
}

#[sqlx::test]
async fn saving_a_document_stores_an_edit_and_refuses_in_the_editors_words(pool: PgPool) {
    let rig = Rig::new(pool, Model::Fake).await;
    let (who, product) = (rig.bauherr(), rig.world.product);
    let ok = save_document_action(&rig.state, &who, &save(DocumentScope::Workspace, None, "w"))
        .await
        .unwrap();
    assert_eq!(ok.error, None);
    let target = DocumentTarget::Workspace {
        workspace: rig.workspace(),
    };
    assert_eq!(read_document(rig.pool(), target).await.unwrap(), "w");
    assert_eq!(
        document_versions(rig.pool(), target).await.unwrap()[0].reason,
        DocumentReason::Edited
    );
    let factory = save_document_action(&rig.state, &who, &save(DocumentScope::Factory, None, "no"))
        .await
        .unwrap();
    assert_eq!(
        factory.error.as_deref(),
        Some("Person bauherr-1 may not change the factory document: ask an Admin.")
    );
    let long = "line\n".repeat(203);
    let too_long = save_document_action(
        &rig.state,
        &who,
        &save(DocumentScope::Product, Some(product), &long),
    )
    .await
    .unwrap();
    assert_eq!(
        too_long.error.as_deref(),
        Some("The document has 203 lines, 3 too many: keep it to 200.")
    );
    for bad in [
        save(DocumentScope::Product, None, "x"),
        save(DocumentScope::Product, Some(0), "x"),
        save(DocumentScope::Workspace, Some(-1), "x"),
    ] {
        let answer = save_document_action(&rig.state, &who, &bad).await.unwrap();
        assert_eq!(answer.error.as_deref(), Some("Pick a document to save."));
    }
    let unknown = save_document_action(
        &rig.state,
        &who,
        &save(DocumentScope::Product, Some(product + 1000), "x"),
    )
    .await;
    assert!(matches!(unknown, Err(ApiError::NotFound)));
    let owner = rig.who("product-owner");
    let refused = save_document_action(
        &rig.state,
        &owner,
        &save(DocumentScope::Workspace, None, "x"),
    )
    .await
    .unwrap();
    assert_eq!(
        refused.error.as_deref(),
        Some("Person product-owner-1 may not change this document: ask a Bauherr of it.")
    );
    assert_eq!(read_document(rig.pool(), target).await.unwrap(), "w");
}
