#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use bauherr_core::intake::{ItemKind, ItemState};
use bauherr_server::mirror::map::ItemRow;
use bauherr_server::mirror::search::query_words;
use bauherr_server::mirror::store::{ItemContext, upsert_item};
use bauherr_server::mirror::{ItemFilter, ItemHit, search_items, similar_items};
use common::{NOW, REPO, World, at, product, workspace};
use sqlx::PgPool;

/// Workspace `alpha` with the Products `web` (the seeded one) and `api`, and a second Workspace.
struct Shelf {
    pool: PgPool,
    world: World,
    api: i64,
    other: (i64, i64),
}

impl Shelf {
    async fn new(pool: PgPool) -> Self {
        let world = World::seed(&pool, "alpha").await;
        let api = product(&pool, world.workspace, "api").await;
        let beta = workspace(&pool, "beta").await;
        let other = (beta, product(&pool, beta, "other").await);
        Self {
            pool,
            world,
            api,
            other,
        }
    }

    async fn filled(pool: PgPool) -> Self {
        let shelf = Self::new(pool).await;
        let web = (shelf.world.workspace, shelf.world.product);
        let safari = ItemRow {
            body: "Safari 17 crashes when I log in.".to_owned(),
            ..row(1, "Login crash on Safari")
        };
        let draft = ItemRow {
            body: "The login page is fine but saving crashes.".to_owned(),
            ..row(2, "Crash when saving a draft")
        };
        let mut theme = row(3, "Dark theme for the dashboard");
        (theme.kind, theme.state) = (ItemKind::Pr, ItemState::Merged);
        let mut closed = row(4, "Crash crash crash");
        closed.state = ItemState::Closed;
        for item in [safari, draft, theme, closed] {
            shelf.store(web, &item).await;
        }
        let api = (shelf.world.workspace, shelf.api);
        shelf.store(api, &row(5, "API crash on login")).await;
        let other = row(6, "Crash in the other workspace");
        shelf.store(shelf.other, &other).await;
        shelf
    }

    async fn store(&self, (workspace, product): (i64, i64), row: &ItemRow) -> i64 {
        let mut context = ItemContext {
            workspace,
            product,
            source: self.world.source,
            repo: REPO.to_owned(),
            now: at(NOW),
            touched: Vec::new(),
        };
        upsert_item(&self.pool, &mut context, row).await.unwrap()
    }

    fn filter<'a>(&self, query: &'a str) -> ItemFilter<'a> {
        ItemFilter {
            workspace: self.world.workspace,
            product: None,
            query,
            kind: None,
            state: None,
            limit: 10,
        }
    }

    async fn search(&self, filter: &ItemFilter<'_>) -> Vec<ItemHit> {
        search_items(&self.pool, filter).await.unwrap()
    }

    async fn web(&self, query: &str) -> Vec<String> {
        let filter = ItemFilter {
            product: Some(self.world.product),
            ..self.filter(query)
        };
        titles(&self.search(&filter).await)
    }

    async fn similar(&self, item: i64) -> Vec<String> {
        let mut conn = self.pool.acquire().await.unwrap();
        titles(&similar_items(&mut conn, item, 10, None).await.unwrap())
    }

    async fn gone(&self, item: i64) {
        sqlx::query("UPDATE mirror_items SET gone_at = now() WHERE id = $1")
            .bind(item)
            .execute(&self.pool)
            .await
            .unwrap();
    }

    /// Stores the titles in Product `api` under the numbers from `first` on and returns the titles similar
    /// to the last one.
    async fn similar_to_last(&self, first: i64, stored: &[&str]) -> Vec<String> {
        let api = (self.world.workspace, self.api);
        let mut last = 0;
        for (number, title) in (first..).zip(stored) {
            last = self.store(api, &row(number, title)).await;
        }
        self.similar(last).await
    }
}

fn row(number: i64, title: &str) -> ItemRow {
    ItemRow {
        kind: ItemKind::Issue,
        number,
        title: title.to_owned(),
        body: String::new(),
        state: ItemState::Open,
        author: "jo".to_owned(),
        author_trusted: true,
        author_is_bot: false,
        labels: Vec::new(),
        assignees: Vec::new(),
        url: format!("https://forge/{number}"),
        forge_created_at: at("2026-11-01T10:00:00Z"),
        forge_updated_at: at("2026-11-01T10:00:00Z"),
        forge_closed_at: None,
        head_sha: None,
        head_ref: None,
        base_ref: None,
        merge_sha: None,
        closes: Vec::new(),
        draft: false,
    }
}

fn titles(hits: &[ItemHit]) -> Vec<String> {
    hits.iter().map(|hit| hit.title.clone()).collect()
}

fn sorted(mut titles: Vec<String>) -> Vec<String> {
    titles.sort();
    titles
}

#[sqlx::test]
async fn the_better_match_ranks_first_and_title_and_body_both_match(pool: PgPool) {
    let shelf = Shelf::filled(pool).await;
    let filter = ItemFilter {
        product: Some(shelf.world.product),
        ..shelf.filter("crash")
    };

    let hits = shelf.search(&filter).await;

    assert_eq!(
        titles(&hits),
        [
            "Crash crash crash",
            "Login crash on Safari",
            "Crash when saving a draft"
        ]
    );
    assert!(hits[0].rank > hits[1].rank);
    assert_eq!(
        (
            hits[0].repo.as_str(),
            hits[0].kind,
            hits[0].state,
            hits[0].url.as_str()
        ),
        (REPO, ItemKind::Issue, ItemState::Closed, "https://forge/4")
    );
    assert_eq!(
        shelf.web("login").await,
        ["Login crash on Safari", "Crash when saving a draft"]
    );
    assert_eq!(shelf.web("zebra").await, [""; 0]);
}

#[sqlx::test]
async fn the_query_reads_like_a_web_search(pool: PgPool) {
    let shelf = Shelf::filled(pool).await;

    assert_eq!(
        sorted(shelf.web("crash -safari").await),
        ["Crash crash crash", "Crash when saving a draft"]
    );
    assert_eq!(
        sorted(shelf.web("dashboard or safari").await),
        ["Dark theme for the dashboard", "Login crash on Safari"]
    );
}

#[sqlx::test]
async fn the_search_filters_by_product_kind_and_state_and_stays_in_the_workspace(pool: PgPool) {
    let shelf = Shelf::filled(pool).await;
    let found = async |filter: ItemFilter<'_>| sorted(titles(&shelf.search(&filter).await));
    let crash = shelf.filter("crash");
    let dark = shelf.filter("dark");

    assert_eq!(
        found(crash.clone()).await,
        [
            "API crash on login",
            "Crash crash crash",
            "Crash when saving a draft",
            "Login crash on Safari"
        ]
    );
    let api = ItemFilter {
        product: Some(shelf.api),
        ..crash.clone()
    };
    assert_eq!(found(api).await, ["API crash on login"]);
    let pulls = ItemFilter {
        kind: Some(ItemKind::Pr),
        ..dark.clone()
    };
    assert_eq!(found(pulls).await, ["Dark theme for the dashboard"]);
    let issues = ItemFilter {
        kind: Some(ItemKind::Issue),
        ..dark
    };
    assert_eq!(found(issues).await, [""; 0]);
    let closed = ItemFilter {
        state: Some(ItemState::Closed),
        ..crash.clone()
    };
    assert_eq!(found(closed).await, ["Crash crash crash"]);
    let elsewhere = ItemFilter {
        workspace: shelf.other.0,
        ..crash.clone()
    };
    assert_eq!(found(elsewhere).await, ["Crash in the other workspace"]);
    let two = ItemFilter { limit: 2, ..crash };
    assert_eq!(shelf.search(&two).await.len(), 2);
}

#[sqlx::test]
async fn a_gone_item_is_found_by_neither_search(pool: PgPool) {
    let shelf = Shelf::filled(pool).await;
    let web = (shelf.world.workspace, shelf.world.product);
    let zebra = shelf
        .store(web, &row(7, "Zebra crash stripes saving"))
        .await;
    assert_eq!(shelf.web("zebra").await, ["Zebra crash stripes saving"]);
    assert!(
        shelf
            .similar(2)
            .await
            .contains(&"Zebra crash stripes saving".to_owned())
    );

    shelf.gone(zebra).await;

    assert_eq!(shelf.web("zebra").await, [""; 0]);
    assert_eq!(shelf.similar(2).await, [""; 0]);
}

#[sqlx::test]
async fn similar_items_are_others_of_the_same_product_that_share_title_words(pool: PgPool) {
    let shelf = Shelf::filled(pool).await;
    let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM mirror_items ORDER BY number")
        .fetch_all(&shelf.pool)
        .await
        .unwrap();

    assert_eq!(shelf.similar(ids[0]).await, ["Crash when saving a draft"]);
    assert_eq!(
        shelf.similar(ids[4]).await,
        [""; 0],
        "the only item of its Product"
    );
    assert_eq!(
        shelf.similar(ids[5]).await,
        [""; 0],
        "the only item of its Workspace"
    );
    assert_eq!(shelf.similar(999_999).await, [""; 0]);
    let web = (shelf.world.workspace, shelf.world.product);
    let bare = shelf.store(web, &row(8, "!! ??")).await;
    assert_eq!(shelf.similar(bare).await, [""; 0]);
    let mut conn = shelf.pool.acquire().await.unwrap();
    let pulls = similar_items(&mut conn, ids[0], 10, Some(ItemKind::Pr)).await;
    assert_eq!(pulls.unwrap(), []);
}

#[sqlx::test]
async fn similarity_needs_shared_content_words(pool: PgPool) {
    let shelf = Shelf::new(pool).await;
    let cases: [(&[&str], &[&str]); 6] = [
        (
            &["Login fails with SSO", "Printer fails with spooler files"],
            &[],
        ),
        (
            &["Das wird nicht eine gute Idee", "Wird nicht eine Loesung"],
            &[],
        ),
        (
            &[
                "Planung mit Kalender fuer Teams",
                "Kalender fuer Teams planen",
            ],
            &["Planung mit Kalender fuer Teams"],
        ),
        (
            &["With that from this when", "With that from this when"],
            &[],
        ),
        (
            &[
                "Billing with the invoices to pay",
                "Backup with the snapshots to restore",
            ],
            &[],
        ),
        (
            &[
                "Telemetry overview",
                "Dashboards overview",
                "Telemetry is on",
            ],
            &["Telemetry overview"],
        ),
    ];
    for (index, (stored, similar)) in (0..).zip(cases) {
        assert_eq!(
            shelf.similar_to_last(index * 10 + 1, stored).await,
            similar,
            "{stored:?}"
        );
    }
}

#[sqlx::test]
async fn two_shared_words_are_needed_and_more_shared_words_rank_first(pool: PgPool) {
    let shelf = Shelf::new(pool).await;
    let stored = [
        "Export notes",
        "Export timeout notes",
        "Large exports and notes",
        "Export timeout large notes",
        "Export timeout large reports",
    ];

    assert_eq!(
        shelf.similar_to_last(1, &stored).await,
        ["Export timeout large notes", "Export timeout notes"]
    );
}

#[test]
fn query_words_are_lower_case_words_of_four_letters_each_once() {
    let cases = [
        (
            "Export the EXPORT of März-Daten, v2!",
            vec!["export", "märz", "daten"],
        ),
        ("a to the", vec![]),
        ("日本語のテキスト abc", vec!["日本語のテキスト"]),
        ("user_name2024 x", vec!["user", "name2024"]),
        ("Ma\u{308}rz export", vec!["export"]),
    ];
    for (text, words) in cases {
        assert_eq!(query_words(text), words, "{text}");
    }
}
