#![cfg(feature = "fake-forge")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::relations::Edge;
use bauherr_forge::ForgeRead;
use bauherr_forge::fake::{Failure, Op};
use common::REPO;
use sqlx::PgPool;
use writer_support::{Bench, failing, github};

struct LinkCase {
    name: &'static str,
    gitlab: bool,
    status: u16,
    times: Option<u32>,
    after_effect: bool,
    /// The sentence the write ends in, `None` when it succeeds.
    error: Option<&'static str>,
    writes: usize,
    linked: bool,
}

#[sqlx::test]
async fn a_link_write_github_answers_with_a_server_error_is_read_again_and_tried_once_more(
    pool: PgPool,
) {
    let base = LinkCase {
        name: "",
        gitlab: false,
        status: 500,
        times: Some(1),
        after_effect: false,
        error: None,
        writes: 2,
        linked: true,
    };
    let cases = [
        LinkCase {
            name: "the link is there after the error",
            after_effect: true,
            writes: 1,
            ..base
        },
        LinkCase {
            name: "the second try succeeds",
            ..base
        },
        LinkCase {
            name: "the second try fails too",
            times: None,
            error: Some(
                "GitHub did not take the link (error 500) twice. Nothing was saved; try again in a minute.",
            ),
            linked: false,
            ..base
        },
        LinkCase {
            name: "any other error is passed on",
            status: 422,
            error: Some("GitHub POST /repos/acme/app/x -> 422: cycle"),
            writes: 1,
            linked: false,
            ..base
        },
        LinkCase {
            name: "another forge is not read again",
            gitlab: true,
            error: Some("GitHub POST /repos/acme/app/x -> 500: cycle"),
            writes: 1,
            linked: false,
            ..base
        },
    ];
    let bench = Bench::new(pool).await;
    bench.issues(&["ticket"; 10]).await;
    bench.sync().await;
    let record = bench.record(1).await.id;
    let forge = &bench.app.forge;
    let mut stored = 0;
    for (case, blocker) in cases.iter().zip([1, 3, 5, 7, 9]) {
        let blocked = blocker + 1;
        if case.gitlab {
            sqlx::query("UPDATE connections SET kind = 'gitlab' WHERE id = $1")
                .bind(bench.world.connection)
                .execute(&bench.app.pool)
                .await
                .unwrap();
        }
        forge.fail(Failure {
            number: Some(blocked),
            after_effect: case.after_effect,
            ..failing(
                Op::AddBlockedBy,
                github("POST", case.status, "cycle"),
                case.times,
            )
        });
        let edge = Edge {
            from: bench.item(blocker).await,
            to: bench.item(blocked).await,
            kind: "blocks".to_owned(),
        };

        let done = bench.writer.add_relation(record, edge).await;

        let error = done.err().map(|error| error.to_string());
        assert_eq!(error.as_deref(), case.error, "{}", case.name);
        let key = Some(blocked.to_string());
        let calls = forge.calls();
        let writes = calls
            .iter()
            .filter(|call| call.op == Op::AddBlockedBy && call.key == key);
        assert_eq!(writes.count(), case.writes, "{}", case.name);
        let linked = forge.get_issue(REPO, blocked).await.unwrap().blocked_by == [blocker];
        assert_eq!(linked, case.linked, "{}", case.name);
        stored += usize::from(case.linked);
        assert_eq!(bench.edges().await.len(), stored, "{}", case.name);
    }
}
