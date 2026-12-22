#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;
mod writer_support;

use bauherr_core::relations::{ForgeField, RELATION_TYPES, type_of};
use bauherr_forge::fake::{Failure, FakeForge, FakeOptions, Op};
use bauherr_forge::{ForgeKind, ForgeRead, ForgeWrite};
use bauherr_server::relations::forge_link::{Change, Link, sync_forge_link};
use common::REPO;
use writer_support::{failing, github};

async fn three_issues() -> FakeForge {
    let forge = FakeForge::new(FakeOptions::default());
    for title in ["one", "two", "three"] {
        let new = bauherr_forge::NewIssue {
            title: title.to_owned(),
            ..Default::default()
        };
        forge.create_issue(REPO, new).await.unwrap();
    }
    forge
}

struct LinkCase {
    name: &'static str,
    kind: ForgeKind,
    status: u16,
    times: Option<u32>,
    after_effect: bool,
    /// The sentence the write ends in, `None` when it succeeds.
    error: Option<&'static str>,
    writes: usize,
    linked: bool,
}

#[tokio::test]
async fn a_link_write_github_answers_with_a_server_error_is_read_again_and_tried_once_more() {
    let base = LinkCase {
        name: "",
        kind: ForgeKind::Github,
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
            kind: ForgeKind::Gitlab,
            error: Some("GitHub POST /repos/acme/app/x -> 500: cycle"),
            writes: 1,
            linked: false,
            ..base
        },
    ];
    let blocks = type_of("blocks", &RELATION_TYPES).unwrap();
    let link = Link {
        field: ForgeField::BlockedBy,
        mine: 3,
        other: 2,
    };
    for case in cases {
        let forge = three_issues().await;
        forge.fail(Failure {
            after_effect: case.after_effect,
            ..failing(
                Op::AddBlockedBy,
                github("POST", case.status, "cycle"),
                case.times,
            )
        });

        let done = sync_forge_link(&forge, case.kind, REPO, blocks, link, Change::Add).await;

        let error = done.err().map(|error| error.to_string());
        assert_eq!(error.as_deref(), case.error, "{}", case.name);
        let calls = forge.calls();
        let writes = calls.iter().filter(|call| call.op == Op::AddBlockedBy);
        assert_eq!(writes.count(), case.writes, "{}", case.name);
        let linked = forge.get_issue(REPO, 3).await.unwrap().blocked_by == [2];
        assert_eq!(linked, case.linked, "{}", case.name);
    }
}
