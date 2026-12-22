use bauherr_core::decisions::Person;
use bauherr_server::store::memory::{
    DocumentReason, DocumentScope, DocumentTarget, MemoryPart, document_versions, read_document,
    save_document, select_document_parts,
};
use sqlx::PgPool;

use crate::common::{self, World};
use crate::support::refusal;

fn person(id: &str, role: &str, workspaces: &[i64]) -> Person {
    Person {
        id: id.to_owned(),
        role: role.to_owned(),
        workspace_ids: workspaces.to_vec(),
        name: None,
    }
}

fn lines(count: usize) -> String {
    let lines: Vec<String> = (0..count).map(|n| format!("line {n}")).collect();
    lines.join("\n")
}

async fn save(
    pool: &PgPool,
    person: &Person,
    target: DocumentTarget,
    body: &str,
) -> Result<String, bauherr_server::store::StoreError> {
    let mut conn = pool.acquire().await.unwrap();
    let saved = save_document(&mut conn, person, target, body, DocumentReason::Edited).await?;
    Ok(saved.body)
}

#[sqlx::test]
async fn only_an_admin_saves_the_factory_document(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let admin = person("a1", "admin", &[]);
    let bauherr = person("u7", "bauherr", &[world.workspace]);

    save(&pool, &admin, DocumentTarget::Factory, "ok")
        .await
        .unwrap();
    let refused = save(&pool, &bauherr, DocumentTarget::Factory, "no").await;

    assert_eq!(
        refusal(refused),
        "NotAllowedToChangeMemory: Person u7 may not change the factory document: ask an Admin."
    );
    assert_eq!(
        read_document(&pool, DocumentTarget::Factory).await.unwrap(),
        "ok"
    );
}

#[sqlx::test]
async fn who_may_decide_in_the_workspace_saves_its_documents(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let workspace = DocumentTarget::Workspace {
        workspace: world.workspace,
    };
    let product = DocumentTarget::Product {
        workspace: world.workspace,
        product: world.product,
    };
    let bauherr = person("u7", "bauherr", &[world.workspace]);
    let admin_here = person("a1", "admin", &[world.workspace]);

    save(&pool, &bauherr, workspace, "w").await.unwrap();
    save(&pool, &bauherr, product, "p").await.unwrap();
    save(&pool, &admin_here, product, "p2").await.unwrap();

    assert_eq!(read_document(&pool, workspace).await.unwrap(), "w");
    assert_eq!(read_document(&pool, product).await.unwrap(), "p2");
    let strangers = [
        person("po", "product-owner", &[world.workspace]),
        person("b2", "bauherr", &[world.workspace + 1000]),
    ];
    for stranger in strangers {
        assert_eq!(
            refusal(save(&pool, &stranger, workspace, "no").await),
            format!(
                "NotAllowedToChangeMemory: Person {} may not change this document: ask a Bauherr of it.",
                stranger.id
            )
        );
    }
    assert_eq!(read_document(&pool, workspace).await.unwrap(), "w");
}

#[sqlx::test]
async fn a_product_of_another_workspace_or_none_does_not_exist(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    let foreign = common::product(&pool, elsewhere, "q").await;
    let bauherr = person("u7", "bauherr", &[world.workspace]);

    for product in [foreign, world.product + 1000] {
        let target = DocumentTarget::Product {
            workspace: world.workspace,
            product,
        };
        assert_eq!(
            refusal(save(&pool, &bauherr, target, "no").await),
            "MemoryNotFound: This Product does not exist."
        );
    }
}

#[sqlx::test]
async fn every_save_is_kept_with_who_when_and_why(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let target = DocumentTarget::Product {
        workspace: world.workspace,
        product: world.product,
    };
    let bauherr = person("u7", "bauherr", &[world.workspace]);
    let mut conn = pool.acquire().await.unwrap();

    assert_eq!(read_document(&pool, target).await.unwrap(), "");
    let one = save_document(&mut conn, &bauherr, target, "one", DocumentReason::Edited)
        .await
        .unwrap();
    let two = save_document(&mut conn, &bauherr, target, "two", DocumentReason::Retro)
        .await
        .unwrap();

    let versions = document_versions(&pool, target).await.unwrap();
    assert_eq!(versions, [two, one]);
    let seen: Vec<_> = versions
        .iter()
        .map(|v| (v.body.as_str(), v.author.as_str(), v.reason))
        .collect();
    assert_eq!(
        seen,
        [
            ("two", "u7", DocumentReason::Retro),
            ("one", "u7", DocumentReason::Edited)
        ]
    );
    assert_eq!(read_document(&pool, target).await.unwrap(), "two");
    let workspace = DocumentTarget::Workspace {
        workspace: world.workspace,
    };
    assert_eq!(document_versions(&pool, workspace).await.unwrap(), []);
}

#[sqlx::test]
async fn a_document_has_at_most_200_lines(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let target = DocumentTarget::Workspace {
        workspace: world.workspace,
    };
    let bauherr = person("u7", "bauherr", &[world.workspace]);

    assert_eq!(
        refusal(save(&pool, &bauherr, target, &lines(203)).await),
        "MemoryInvalid: The document has 203 lines, 3 too many: keep it to 200."
    );
    save(&pool, &bauherr, target, &format!("{}\n", lines(200)))
        .await
        .unwrap();
    assert_eq!(document_versions(&pool, target).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_run_is_told_the_parts_of_factory_workspace_and_product_in_that_order(pool: PgPool) {
    let world = World::seed(&pool, "alpha").await;
    let elsewhere = common::workspace(&pool, "beta").await;
    let admin = person("a1", "admin", &[world.workspace, elsewhere]);
    let product = DocumentTarget::Product {
        workspace: world.workspace,
        product: world.product,
    };
    let workspace = DocumentTarget::Workspace {
        workspace: world.workspace,
    };
    let saves = [
        (product, "P old"),
        (DocumentTarget::Factory, "F"),
        (
            DocumentTarget::Workspace {
                workspace: elsewhere,
            },
            "other",
        ),
        (product, "P"),
        (workspace, "skip me"),
    ];
    for (target, body) in saves {
        save(&pool, &admin, target, body).await.unwrap();
    }
    let parts_for = |body: &str| {
        if body == "skip me" {
            String::new()
        } else {
            format!("{body} build")
        }
    };

    let parts = select_document_parts(&pool, world.workspace, world.product, parts_for)
        .await
        .unwrap();

    let part = |scope, text: &str| MemoryPart {
        scope,
        text: text.to_owned(),
    };
    assert_eq!(
        parts,
        [
            part(DocumentScope::Factory, "F build"),
            part(DocumentScope::Product, "P build")
        ]
    );
    save(&pool, &admin, workspace, "W").await.unwrap();
    let scopes: Vec<DocumentScope> =
        select_document_parts(&pool, world.workspace, world.product, parts_for)
            .await
            .unwrap()
            .into_iter()
            .map(|part| part.scope)
            .collect();
    assert_eq!(scopes, DocumentScope::ALL);
}
