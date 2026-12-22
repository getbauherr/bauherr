#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use bauherr_server::api::extract::{Account, Role};
use bauherr_server::auth::access::{self, Assignment, AssignmentRow};
use bauherr_server::auth::people::{
    self, ACCOUNT_CHANGED, ANOTHER_ADMIN_FIRST, AccountChange, EMAIL_INVALID, EMAIL_TAKEN,
    FORGE_LOGIN_TAKEN, NewAccount, ONE_ASSIGNMENT_PER_WORKSPACE,
    ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS, PRODUCTS_OF_ANOTHER_WORKSPACE, VALUE_TAKEN,
};
use bauherr_server::auth::{accounts, keys};
use bauherr_server::error::ApiError;
use common::{NOW, at, product, workspace};
use sqlx::PgPool;

/// Workspaces `a` (Product `a1`) and `b` (Product `b1`), and the first account: an Admin.
struct World {
    a: i64,
    b: i64,
    a1: i64,
    b1: i64,
    admin: Account,
}

impl World {
    async fn seed(pool: &PgPool) -> Self {
        let a = workspace(pool, "a").await;
        let b = workspace(pool, "b").await;
        Self {
            a,
            b,
            a1: product(pool, a, "a1").await,
            b1: product(pool, b, "b1").await,
            admin: create(pool, "admin@example.com", Role::ProductOwner, &[], &[])
                .await
                .unwrap(),
        }
    }
}

fn whole(workspace_id: i64) -> AssignmentRow {
    AssignmentRow {
        workspace_id,
        reach: Assignment::Workspace,
    }
}

fn products(workspace_id: i64, products: &[i64]) -> AssignmentRow {
    AssignmentRow {
        workspace_id,
        reach: Assignment::Products(products.to_vec()),
    }
}

async fn create(
    pool: &PgPool,
    email: &str,
    role: Role,
    workspaces: &[i64],
    assignments: &[AssignmentRow],
) -> Result<Account, ApiError> {
    let new = NewAccount {
        email,
        role,
        password_hash: None,
        oidc_subject: None,
        workspaces,
        assignments,
    };
    people::create(pool, &new, at(NOW)).await
}

async fn change(pool: &PgPool, id: i64, change: AccountChange) -> Result<Account, ApiError> {
    people::update(pool, id, &change, at(NOW)).await
}

fn assign(rows: &[AssignmentRow]) -> AccountChange {
    AccountChange {
        assignments: Some(rows.to_vec()),
        ..AccountChange::default()
    }
}

fn role(role: Role) -> AccountChange {
    AccountChange {
        role: Some(role),
        ..AccountChange::default()
    }
}

fn refusal<T>(result: Result<T, ApiError>) -> Option<(u16, String)> {
    result
        .err()
        .map(|error| (error.status().as_u16(), error.to_string()))
}

fn refused(sentence: &str) -> (u16, String) {
    (400, sentence.to_owned())
}

/// The stored role and memberships of an account.
async fn stored(pool: &PgPool, id: i64) -> (Role, Vec<AssignmentRow>) {
    let account = accounts::find(pool, id).await.unwrap().unwrap();
    (account.role, access::assignments(pool, id).await.unwrap())
}

fn sso<'a>(email: &'a str, subject: &'a str) -> NewAccount<'a> {
    NewAccount {
        email,
        role: Role::Bauherr,
        password_hash: None,
        oidc_subject: Some(subject),
        workspaces: &[],
        assignments: &[],
    }
}

#[sqlx::test]
async fn the_first_account_becomes_admin_unless_it_comes_from_oidc(pool: PgPool) {
    let first = people::create(&pool, &sso("sso@example.com", "idp|1"), at(NOW))
        .await
        .unwrap();
    assert_eq!(first.role, Role::Bauherr);
    let twin = people::create(&pool, &sso("twin@example.com", "idp|1"), at(NOW)).await;
    assert_eq!(refusal(twin), Some(refused(VALUE_TAKEN)));
    sqlx::query("DELETE FROM accounts")
        .execute(&pool)
        .await
        .unwrap();

    let cases = [
        (
            "  First@Example.com ",
            Ok(("first@example.com", Role::Admin)),
        ),
        (
            "second@example.com",
            Ok(("second@example.com", Role::ProductOwner)),
        ),
        ("FIRST@example.com", Err(EMAIL_TAKEN)),
        ("  ", Err(EMAIL_INVALID)),
        ("third@localhost", Err(EMAIL_INVALID)),
    ];
    for (email, expected) in cases {
        let created = create(&pool, email, Role::ProductOwner, &[], &[]).await;
        let created = created
            .map(|account| (account.email, account.role))
            .map_err(|error| error.to_string());
        let expected = expected
            .map(|(email, role)| (email.to_owned(), role))
            .map_err(str::to_owned);
        assert_eq!(created, expected, "{email}");
    }
}

#[sqlx::test]
async fn a_product_owner_is_a_member_exactly_where_they_have_an_assignment(pool: PgPool) {
    let w = World::seed(&pool).await;
    let assigned = [products(w.a, &[w.a1])];
    let owner = create(
        &pool,
        "po@example.com",
        Role::ProductOwner,
        &[w.b],
        &assigned,
    )
    .await
    .unwrap();
    assert_eq!(stored(&pool, owner.id).await.1, assigned);

    let wider = [whole(w.a), products(w.b, &[w.b1])];
    change(&pool, owner.id, assign(&wider)).await.unwrap();
    assert_eq!(stored(&pool, owner.id).await.1, wider);

    let memberships = AccountChange {
        workspaces: Some(vec![w.a]),
        ..AccountChange::default()
    };
    change(&pool, owner.id, memberships).await.unwrap();
    assert_eq!(
        stored(&pool, owner.id).await,
        (Role::ProductOwner, wider.to_vec())
    );
}

#[sqlx::test]
async fn assignments_that_break_the_rules_are_refused_and_nothing_is_stored(pool: PgPool) {
    let w = World::seed(&pool).await;
    let owner = create(
        &pool,
        "po@example.com",
        Role::ProductOwner,
        &[],
        &[whole(w.a)],
    )
    .await
    .unwrap();
    let bauherr = create(&pool, "b@example.com", Role::Bauherr, &[w.a], &[])
        .await
        .unwrap();
    let foreign = [products(w.a, &[w.b1])];
    let twice = [whole(w.a), products(w.a, &[w.a1])];
    let cases = [
        (
            Role::ProductOwner,
            owner.id,
            &foreign[..],
            PRODUCTS_OF_ANOTHER_WORKSPACE,
        ),
        (
            Role::ProductOwner,
            owner.id,
            &twice[..],
            ONE_ASSIGNMENT_PER_WORKSPACE,
        ),
        (
            Role::Bauherr,
            bauherr.id,
            &twice[..1],
            ONLY_PRODUCT_OWNERS_HAVE_ASSIGNMENTS,
        ),
    ];
    for (new_role, existing, rows, sentence) in cases {
        let created = create(&pool, "new@example.com", new_role, &[], rows).await;
        assert_eq!(
            refusal(created),
            Some(refused(sentence)),
            "create: {sentence}"
        );
        let changed = change(&pool, existing, assign(rows)).await;
        assert_eq!(
            refusal(changed),
            Some(refused(sentence)),
            "change: {sentence}"
        );
    }
    assert_eq!(
        accounts::find_by_email(&pool, "new@example.com")
            .await
            .unwrap(),
        None
    );
    assert_eq!(stored(&pool, owner.id).await.1, [whole(w.a)]);
    assert_eq!(stored(&pool, bauherr.id).await.1, [whole(w.a)]);
}

#[sqlx::test]
async fn a_role_change_clears_the_assignments_and_a_product_owner_holds_no_key(pool: PgPool) {
    let w = World::seed(&pool).await;
    let assigned = [products(w.a, &[w.a1])];
    let owner = create(&pool, "po@example.com", Role::ProductOwner, &[], &assigned)
        .await
        .unwrap();

    change(&pool, owner.id, role(Role::Bauherr)).await.unwrap();

    assert_eq!(
        stored(&pool, owner.id).await,
        (Role::Bauherr, vec![whole(w.a)])
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM assignments")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);

    let keyed = create(&pool, "keyed@example.com", Role::Bauherr, &[w.a, w.b], &[])
        .await
        .unwrap();
    keys::rotate_api_key(&pool, keyed.id, at(NOW))
        .await
        .unwrap();

    change(&pool, keyed.id, role(Role::ProductOwner))
        .await
        .unwrap();

    assert_eq!(stored(&pool, keyed.id).await, (Role::ProductOwner, vec![]));
    assert!(!keys::has_api_key(&pool, keyed.id).await.unwrap());
}

#[sqlx::test]
async fn of_two_writers_that_race_one_is_refused_and_the_account_is_the_winners(pool: PgPool) {
    let w = World::seed(&pool).await;
    let assigned = [products(w.a, &[w.a1])];
    let owner = create(&pool, "po@example.com", Role::ProductOwner, &[], &assigned)
        .await
        .unwrap();
    let mut gate = pool.acquire().await.unwrap();
    sqlx::query("SELECT pg_advisory_lock(144, hashtext($1::text))")
        .bind(owner.id)
        .execute(&mut *gate)
        .await
        .unwrap();
    let open = async {
        let waiting = "SELECT count(*) FROM pg_locks l JOIN pg_database d ON d.oid = l.database
                       WHERE d.datname = current_database() AND l.locktype = 'advisory' AND NOT l.granted";
        while sqlx::query_scalar::<_, i64>(waiting)
            .fetch_one(&pool)
            .await
            .unwrap()
            < 2
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        sqlx::query("SELECT pg_advisory_unlock(144, hashtext($1::text))")
            .bind(owner.id)
            .execute(&mut *gate)
            .await
            .unwrap();
    };

    let (assignment, demotion, ()) = tokio::join!(
        change(&pool, owner.id, assign(&[whole(w.a)])),
        change(&pool, owner.id, role(Role::Bauherr)),
        open,
    );

    let after = stored(&pool, owner.id).await;
    let (winner, loser) = if assignment.is_ok() {
        assert_eq!(after, (Role::ProductOwner, vec![whole(w.a)]));
        (assignment, demotion)
    } else {
        assert_eq!(after, (Role::Bauherr, vec![whole(w.a)]));
        (demotion, assignment)
    };
    assert_eq!(refusal(winner), None);
    assert_eq!(refusal(loser), Some((409, ACCOUNT_CHANGED.to_owned())));
}

#[sqlx::test]
async fn a_forge_login_belongs_to_one_account(pool: PgPool) {
    let w = World::seed(&pool).await;
    let bob = create(&pool, "bob@example.com", Role::Bauherr, &[], &[])
        .await
        .unwrap();
    let login = |login: Option<&str>| AccountChange {
        github_login: Some(login.map(str::to_owned)),
        ..AccountChange::default()
    };
    let steps = [
        (w.admin.id, Some("Ada, ada-gl"), None),
        (w.admin.id, Some("Ada, ada-gl"), None),
        (bob.id, Some("bob, ADA-GL"), Some(FORGE_LOGIN_TAKEN)),
        (bob.id, Some("bob"), None),
        (w.admin.id, None, None),
        (bob.id, Some("bob, ada"), None),
    ];
    for (step, (id, logins, sentence)) in steps.into_iter().enumerate() {
        if step == 4 {
            let found = accounts::find_by_forge_login(&pool, " ADA-gl ")
                .await
                .unwrap();
            assert_eq!(found.map(|account| account.id), Some(w.admin.id));
            for unknown in ["ad", ""] {
                assert_eq!(
                    accounts::find_by_forge_login(&pool, unknown).await.unwrap(),
                    None
                );
            }
        }
        let changed = change(&pool, id, login(logins)).await;
        assert_eq!(refusal(changed), sentence.map(refused), "step {step}");
    }
    let found = accounts::find_by_forge_login(&pool, "ada").await.unwrap();
    assert_eq!(found.map(|account| account.id), Some(bob.id));
}

#[sqlx::test]
async fn the_only_admin_is_protected_and_a_lock_can_be_lifted(pool: PgPool) {
    let w = World::seed(&pool).await;
    let only = people::assert_another_admin(&pool, w.admin.id).await;
    assert_eq!(refusal(only), Some(refused(ANOTHER_ADMIN_FIRST)));
    let second = create(&pool, "second@example.com", Role::Admin, &[], &[])
        .await
        .unwrap();
    for id in [w.admin.id, second.id] {
        assert_eq!(refusal(people::assert_another_admin(&pool, id).await), None);
    }

    sqlx::query("UPDATE accounts SET login_attempts = 5, lock_until = $2 WHERE id = $1")
        .bind(second.id)
        .bind(at(NOW) + chrono::TimeDelta::minutes(10))
        .execute(&pool)
        .await
        .unwrap();
    people::unlock(&pool, second.id, at(NOW)).await.unwrap();
    let lock: (i32, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as("SELECT login_attempts, lock_until FROM accounts WHERE id = $1")
            .bind(second.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(lock, (0, None));
}
