#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

mod common;

use bauherr_forge::ForgeError;
use bauherr_forge::fake::{Failure, Op};
use bauherr_server::knowledge::chunk::{Layer, Placed, chunk, layer_of};
use bauherr_server::knowledge::{Citation, Knowledge};
use chrono::TimeDelta;
use common::{TestApp, World};
use sqlx::PgPool;

const REPO: &str = "acme/knowledge";

fn headings(markdown: &str) -> Vec<String> {
    chunk(markdown, true)
        .into_iter()
        .map(|c| c.heading)
        .collect()
}

#[test]
fn a_document_is_cut_at_headings_outside_code_fences() {
    let md = "# A\nintro\n```\n# not a heading\n```\n## B\nbody\n";
    let chunks = chunk(md, true);
    assert_eq!(headings(md), ["A", "B"]);
    assert_eq!(
        chunks.iter().map(|c| c.text.as_str()).collect::<String>(),
        md
    );

    let cases: [(&str, Vec<&str>); 8] = [
        ("no heading\n# First\n", vec!["", "First"]),
        ("## Closed ##\ntext\n", vec!["Closed"]),
        ("### Trailing   \r\ntext\r\n", vec!["Trailing"]),
        ("####### seven\n", vec![""]),
        ("#nospace\n", vec![""]),
        ("~~~\n# hidden\n~~~\n# shown\n", vec!["", "shown"]),
        ("# One\n\n\n\n# Two\n", vec!["One", "Two"]),
        ("\n\n   \n", vec![]),
    ];
    for (text, expected) in cases {
        assert_eq!(headings(text), expected, "{text:?}");
    }
    assert!(headings("").is_empty());
    assert_eq!(chunk("# not a heading here\n", false)[0].heading, "");
}

#[test]
fn an_oversized_section_is_split_under_the_same_heading() {
    let md = format!("# Big\n{}", "line of text\n".repeat(600));
    let chunks = chunk(&md, true);
    assert!(chunks.len() > 1);
    assert!(
        chunks
            .iter()
            .all(|c| c.heading == "Big" && c.text.len() <= 3200)
    );
    assert_eq!(
        chunks.iter().map(|c| c.text.as_str()).collect::<String>(),
        md
    );

    let wide = format!("# W\n{}", "\u{1F600}\n".repeat(1600));
    let sizes: Vec<usize> = chunk(&wide, true)
        .iter()
        .map(|c| c.text.matches('\n').count())
        .collect();
    assert_eq!(sizes, [1066, 535]);
}

#[test]
fn a_path_belongs_to_the_workspace_or_to_a_product() {
    let placed = |layer, logical: &str, product: Option<&str>| Placed {
        layer,
        logical: logical.to_owned(),
        product: product.map(str::to_owned),
    };
    let cases = [
        (
            "workspace/rules/evidence.md",
            None,
            placed(Layer::Workspace, "rules/evidence.md", None),
        ),
        (
            "handbook.md",
            None,
            placed(Layer::Workspace, "handbook.md", None),
        ),
        (
            "products/web/notes.md",
            None,
            placed(Layer::Product, "notes.md", Some("web")),
        ),
        (
            "products/web/a/b.md",
            None,
            placed(Layer::Product, "a/b.md", Some("web")),
        ),
        (
            "products/web.md",
            None,
            placed(Layer::Workspace, "products/web.md", None),
        ),
        (
            "products//x.md",
            None,
            placed(Layer::Workspace, "products//x.md", None),
        ),
        (
            "docs/setup.md",
            Some("pa"),
            placed(Layer::Product, "repo-docs/docs/setup.md", Some("pa")),
        ),
        (
            "workspace/products/web/n.md",
            None,
            placed(Layer::Workspace, "products/web/n.md", None),
        ),
    ];
    for (path, product, expected) in cases {
        assert_eq!(layer_of(path, product), expected, "{path}");
    }
}

struct Setup {
    app: TestApp,
    workspace: i64,
}

impl Setup {
    async fn new(pool: PgPool) -> Self {
        let app = TestApp::new(pool.clone());
        let world = World::seed(&pool, "a").await;
        sqlx::query(
            "UPDATE workspaces SET knowledge_repo = $2, knowledge_connection_id = $3 WHERE id = $1",
        )
        .bind(world.workspace)
        .bind(REPO)
        .bind(world.connection)
        .execute(&pool)
        .await
        .unwrap();
        let workspace = world.workspace;
        Self { app, workspace }
    }

    fn knowledge(&self) -> Knowledge<'_> {
        Knowledge {
            pool: &self.app.pool,
            forges: &*self.app.state.forges,
            clock: &*self.app.state.clock,
        }
    }

    fn commit(&self, repo: &str, path: &str, text: &str) {
        self.app.forge.commit(repo, "main", path, text).unwrap();
    }

    async fn search(&self, query: &str, product: Option<&str>) -> Vec<Citation> {
        self.knowledge()
            .search(self.workspace, query, 20, product)
            .await
            .unwrap()
    }

    async fn paths(&self, query: &str, product: Option<&str>) -> Vec<String> {
        self.search(query, product)
            .await
            .into_iter()
            .map(|c| format!("{}:{}", c.source, c.path))
            .collect()
    }

    fn fail(&self, repo: &str) {
        self.app.forge.fail(Failure {
            op: Op::ListFiles,
            error: ForgeError::Transient {
                message: "down".to_owned(),
                status: None,
            },
            repo: Some(repo.to_owned()),
            number: None,
            times: None,
            after_effect: false,
        });
    }

    fn listed(&self, repo: &str) -> usize {
        let calls = self.app.forge.calls();
        calls
            .iter()
            .filter(|c| c.op == Op::ListFiles && c.repo == repo)
            .count()
    }

    fn fetched(&self) -> usize {
        self.app
            .forge
            .calls()
            .iter()
            .filter(|c| c.op == Op::GetFile)
            .count()
    }

    async fn sources(&self) -> Vec<String> {
        let mut sources: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT source || ':' || path FROM knowledge_chunks WHERE workspace_id = $1",
        )
        .bind(self.workspace)
        .fetch_all(&self.app.pool)
        .await
        .unwrap();
        sources.sort();
        sources
    }

    async fn add_product(&self, slug: &str, repo: &str) -> i64 {
        let pool = &self.app.pool;
        let connection = common::connection(pool, self.workspace, "github").await;
        let product = common::product(pool, self.workspace, slug).await;
        common::repository(pool, self.workspace, product, repo).await;
        common::ticket_source(pool, self.workspace, product, connection, repo).await;
        product
    }
}

async fn seeded(pool: PgPool) -> Setup {
    let setup = Setup::new(pool).await;
    setup.commit(
        REPO,
        "workspace/rules/evidence.md",
        "# Evidence\n\nHouse rule: giraffe proof.\n",
    );
    setup.commit(
        REPO,
        "products/web/notes.md",
        "# Notes\n\nWeb only okapi note.\n",
    );
    setup.commit(
        REPO,
        "products/api/notes.md",
        "# Notes\n\nApi only okapi note.\n",
    );
    setup.commit(
        REPO,
        "handbook.md",
        "# Handbook\n\nokapi okapi okapi okapi\n\n## Other\n\nokapi\n",
    );
    setup.commit(REPO, "image.png", "okapi binary");
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    setup
}

#[sqlx::test]
async fn a_repository_document_is_found_with_its_source_and_commit(pool: PgPool) {
    let setup = seeded(pool).await;
    let hits = setup.search("giraffe", None).await;
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(
        (hit.source.as_str(), hit.path.as_str(), hit.heading.as_str()),
        (REPO, "workspace/rules/evidence.md", "Evidence")
    );
    assert!(!hit.commit.is_empty());
    assert!(hit.text.contains("giraffe proof"));
    assert!(setup.search("binary", None).await.is_empty());
}

#[sqlx::test]
async fn a_product_layer_is_shown_only_to_that_product_and_the_better_match_ranks_first(
    pool: PgPool,
) {
    let setup = seeded(pool).await;
    assert!(setup.paths("okapi note", None).await.is_empty());
    assert_eq!(
        setup.paths("okapi note", Some("web")).await,
        [format!("{REPO}:products/web/notes.md")]
    );
    let hits = setup.search("okapi", None).await;
    assert_eq!(
        (hits[0].path.as_str(), hits[0].heading.as_str()),
        ("handbook.md", "Handbook")
    );
}

#[sqlx::test]
async fn a_product_chunk_hides_the_workspace_chunk_of_the_same_logical_path(pool: PgPool) {
    let setup = seeded(pool).await;
    setup.commit(REPO, "notes.md", "# Notes\n\nokapi general note\n");
    setup.knowledge().resync(setup.workspace).await.unwrap();

    assert_eq!(
        setup.paths("general", None).await,
        [format!("{REPO}:notes.md")]
    );
    assert_eq!(
        setup.paths("general", Some("web")).await,
        Vec::<String>::new()
    );
    assert_eq!(
        setup.paths("okapi note", Some("api")).await,
        [format!("{REPO}:products/api/notes.md")]
    );
}

#[sqlx::test]
async fn another_workspace_sees_nothing(pool: PgPool) {
    let setup = seeded(pool).await;
    let other = common::workspace(&setup.app.pool, "b").await;
    let hits = setup
        .knowledge()
        .search(other, "giraffe", 20, None)
        .await
        .unwrap();
    assert!(hits.is_empty());
}

#[sqlx::test]
async fn searching_an_unindexed_workspace_indexes_it_first(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.commit(REPO, "handbook.md", "# Handbook\n\nzebra\n");
    assert_eq!(
        setup.paths("zebra", None).await,
        [format!("{REPO}:handbook.md")]
    );
}

#[sqlx::test]
async fn a_source_is_read_again_only_when_its_commit_moved(pool: PgPool) {
    let setup = seeded(pool).await;
    let fetched = setup.fetched();
    assert!(!setup.knowledge().resync(setup.workspace).await.unwrap());
    assert_eq!(setup.fetched(), fetched);

    setup.commit(REPO, "handbook.md", "# Handbook\n\nnarwhal arrives\n");
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    assert!(setup.fetched() > fetched);
    assert_eq!(setup.search("narwhal", None).await[0].path, "handbook.md");
    assert!(
        !setup
            .paths("okapi okapi", None)
            .await
            .contains(&format!("{REPO}:handbook.md"))
    );
    assert!(!setup.knowledge().resync(setup.workspace).await.unwrap());
}

#[sqlx::test]
async fn a_failing_forge_keeps_the_old_index_and_an_unset_repository_drops_it(pool: PgPool) {
    let setup = seeded(pool).await;
    setup.commit(REPO, "extra.md", "# Extra\n\nquokka\n");
    setup.fail(REPO);
    assert!(!setup.knowledge().resync(setup.workspace).await.unwrap());
    setup.app.forge.clear_failures();
    assert_eq!(setup.search("giraffe", None).await.len(), 1);
    let failure: String =
        sqlx::query_scalar("SELECT knowledge_indexed->>'gitFailed' FROM workspaces WHERE id = $1")
            .bind(setup.workspace)
            .fetch_one(&setup.app.pool)
            .await
            .unwrap();
    assert_eq!(failure, format!("{REPO}|2026-11-19T10:00:00.000Z"));

    sqlx::query("UPDATE workspaces SET knowledge_repo = NULL")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    assert!(setup.search("giraffe", None).await.is_empty());
    let keys: Vec<String> =
        sqlx::query_scalar("SELECT jsonb_object_keys(knowledge_indexed) FROM workspaces")
            .fetch_all(&setup.app.pool)
            .await
            .unwrap();
    assert!(!keys.iter().any(|key| key.starts_with("git")));
}

#[sqlx::test]
async fn switching_the_knowledge_repository_drops_the_chunks_of_the_old_one(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.commit("acme/a", "a.md", "# A\n\naardvark\n");
    setup.commit("acme/b", "b.md", "# B\n\nbonobo\n");
    sqlx::query("UPDATE workspaces SET knowledge_repo = 'acme/a'")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert_eq!(setup.search("aardvark", None).await.len(), 1);

    sqlx::query("UPDATE workspaces SET knowledge_repo = 'acme/b'")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert!(setup.search("aardvark", None).await.is_empty());
    assert_eq!(setup.search("bonobo", None).await.len(), 1);
}

#[sqlx::test]
async fn a_failing_repository_is_left_alone_for_ten_minutes(pool: PgPool) {
    let setup = Setup::new(pool).await;
    setup.commit(REPO, "x.md", "# X\n\nx\n");
    setup.fail(REPO);
    setup.knowledge().resync(setup.workspace).await.unwrap();
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert_eq!(setup.listed(REPO), 1);

    setup.app.clock.advance(TimeDelta::minutes(9));
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert_eq!(setup.listed(REPO), 1);

    setup.app.clock.advance(TimeDelta::minutes(1));
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert_eq!(setup.listed(REPO), 2);

    setup.app.forge.clear_failures();
    setup.app.clock.advance(TimeDelta::minutes(10));
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    let failures: i64 =
        sqlx::query_scalar("SELECT count(*) FROM workspaces WHERE knowledge_indexed ? 'gitFailed'")
            .fetch_one(&setup.app.pool)
            .await
            .unwrap();
    assert_eq!(failures, 0);
}

async fn with_products(pool: PgPool) -> (Setup, String, String) {
    let setup = Setup::new(pool).await;
    sqlx::query("UPDATE workspaces SET knowledge_repo = NULL, knowledge_connection_id = NULL")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    setup.commit("acme/pa", "README.md", "# Pa\n\nlemur readme\n");
    setup.commit("acme/pa", "docs/guide/setup.md", "# Setup\n\nlemur setup\n");
    setup.commit("acme/pa", "docs/logo.png", "lemur binary");
    setup.commit("acme/pa", "src/notes.md", "# Notes\n\nlemur outside docs\n");
    setup.commit("acme/pb", "README.md", "# Pb\n\nmeerkat readme\n");
    let pa = setup.add_product("pa", "acme/pa").await;
    let pb = setup.add_product("pb", "acme/pb").await;
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    (setup, format!("acme/pa#{pa}"), format!("acme/pb#{pb}"))
}

#[sqlx::test]
async fn product_docs_are_the_readme_and_docs_with_layer_product_and_logical_path(pool: PgPool) {
    let (setup, pa, pb) = with_products(pool).await;
    assert_eq!(
        setup.sources().await,
        [
            format!("{pa}:README.md"),
            format!("{pa}:docs/guide/setup.md"),
            format!("{pb}:README.md"),
        ]
    );
    let row: (String, String, String) = sqlx::query_as(
        "SELECT layer, product, logical FROM knowledge_chunks WHERE path = 'docs/guide/setup.md'",
    )
    .fetch_one(&setup.app.pool)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            "product".to_owned(),
            "pa".to_owned(),
            "repo-docs/docs/guide/setup.md".to_owned()
        )
    );
}

#[sqlx::test]
async fn a_product_sees_its_own_docs_only(pool: PgPool) {
    let (setup, pa, pb) = with_products(pool).await;
    let mut seen = setup.paths("lemur OR meerkat", Some("pa")).await;
    seen.sort();
    assert_eq!(
        seen,
        [
            format!("{pa}:README.md"),
            format!("{pa}:docs/guide/setup.md")
        ]
    );
    assert_eq!(
        setup.paths("lemur OR meerkat", Some("pb")).await,
        [format!("{pb}:README.md")]
    );
    assert!(setup.paths("lemur OR meerkat", None).await.is_empty());
}

#[sqlx::test]
async fn only_the_product_whose_commit_moved_is_read_again(pool: PgPool) {
    let (setup, _, _) = with_products(pool).await;
    let fetched = setup.fetched();
    assert!(!setup.knowledge().resync(setup.workspace).await.unwrap());
    assert_eq!(setup.fetched(), fetched);

    setup.commit("acme/pb", "docs/new.md", "# New\n\nmeerkat novelty\n");
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    assert_eq!(setup.search("novelty", Some("pb")).await.len(), 1);
    let files: Vec<_> = setup
        .app
        .forge
        .calls()
        .into_iter()
        .filter(|c| c.op == Op::GetFile)
        .skip(fetched)
        .map(|c| c.repo)
        .collect();
    assert!(!files.is_empty() && files.iter().all(|repo| repo == "acme/pb"));
}

#[sqlx::test]
async fn a_failing_product_repository_keeps_its_old_chunks_and_backs_off(pool: PgPool) {
    let (setup, pa, _) = with_products(pool).await;
    setup.commit("acme/pa", "docs/more.md", "# More\n\nlemur more\n");
    setup.fail("acme/pa");
    setup.knowledge().resync(setup.workspace).await.unwrap();
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert_eq!(setup.listed("acme/pa"), 2);
    let sources = setup.sources().await;
    assert!(sources.contains(&format!("{pa}:README.md")));
    assert!(!sources.contains(&format!("{pa}:docs/more.md")));
}

#[sqlx::test]
async fn the_chunks_of_a_removed_product_are_dropped(pool: PgPool) {
    let (setup, pa, pb) = with_products(pool).await;
    sqlx::query("DELETE FROM ticket_sources WHERE repo = 'acme/pb'")
        .execute(&setup.app.pool)
        .await
        .unwrap();
    assert!(setup.knowledge().resync(setup.workspace).await.unwrap());
    let sources = setup.sources().await;
    assert!(sources.iter().all(|s| !s.starts_with(&pb)));
    assert!(sources.contains(&format!("{pa}:README.md")));
    let keys: Vec<String> =
        sqlx::query_scalar("SELECT jsonb_object_keys(knowledge_indexed) FROM workspaces")
            .fetch_all(&setup.app.pool)
            .await
            .unwrap();
    let removed = format!("product:{}", pb.split('#').nth(1).unwrap());
    assert!(!keys.contains(&removed));
}

#[sqlx::test]
async fn products_sharing_a_repository_keep_their_chunks_and_a_product_on_the_knowledge_repository_is_skipped(
    pool: PgPool,
) {
    let setup = seeded(pool).await;
    setup.commit("acme/shared", "README.md", "# Shared\n\nnarwhal readme\n");
    setup.add_product("s1", "acme/shared").await;
    setup.add_product("s2", "acme/shared").await;
    setup.add_product("s3", REPO).await;
    setup.knowledge().resync(setup.workspace).await.unwrap();
    assert!(!setup.knowledge().resync(setup.workspace).await.unwrap());

    let count = async |filter: &str, value: &str| {
        let sql = match filter {
            "source" => {
                "SELECT count(*) FROM knowledge_chunks WHERE workspace_id = $1 AND source LIKE $2"
            }
            _ => {
                "SELECT count(DISTINCT source) FROM knowledge_chunks WHERE workspace_id = $1 AND path = $2"
            }
        };
        sqlx::query_scalar::<_, i64>(sql)
            .bind(setup.workspace)
            .bind(value)
            .fetch_one(&setup.app.pool)
            .await
            .unwrap()
    };
    assert_eq!(count("source", "acme/shared#%").await, 2);
    assert!(count("source", "acme/knowledge").await > 0);
    assert_eq!(count("source", "acme/knowledge#%").await, 0);
    assert_eq!(count("path", "handbook.md").await, 1);
}
