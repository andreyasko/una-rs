//! Studio's owners: a site that has one keeps one, by taking the role away,
//! by giving it an end date or by the account going, also when two such
//! changes run at once; and the accounts that held `admin` before Studio
//! roles became owners.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use sqlx::PgPool;
use sqlx::migrate::Migrator;
use una_acl::Granted;
use una_core::{Error, Id};

const STUDIO_ROLES: i64 = 20261121000271;

/// The database as `CREATE DATABASE` makes it from an untouched template: CI's
/// template1 holds the migrations (scripts/ci-template.sh).
async fn empty(pool: &PgPool) {
    sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
        .execute(pool)
        .await
        .unwrap();
}

async fn account(pool: &PgPool, id: i64) -> Id {
    sqlx::query("INSERT INTO accounts (id, email) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("a{id}@example.com"))
        .execute(pool)
        .await
        .unwrap();
    Id::from_raw(id)
}

async fn owner(pool: &PgPool, account: Id, expires: Option<&str>) {
    sqlx::query(
        "INSERT INTO account_studio_roles (account_id, role, expires_at) VALUES ($1, 'owner', now() + $2::interval)",
    )
    .bind(account.get())
    .bind(expires)
    .execute(pool)
    .await
    .unwrap();
}

async fn owners(pool: &PgPool) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT account_id FROM account_studio_roles WHERE role = 'owner' ORDER BY account_id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

fn last_owner<T: std::fmt::Debug>(result: una_core::Result<T>) -> bool {
    matches!(
        result,
        Err(Error::Conflict {
            reason: "last_owner"
        })
    )
}

async fn revoke(pool: &PgPool, account: Id) -> una_core::Result<bool> {
    let mut tx = pool.begin().await.unwrap();
    let held = una_acl::revoke_studio_role_in(&mut tx, account, "owner").await?;
    tx.commit().await.unwrap();
    Ok(held)
}

async fn grant(
    pool: &PgPool,
    account: Id,
    role: &str,
    expires: Option<Duration>,
) -> una_core::Result<Granted> {
    let expires = expires.map(|d| chrono::Utc::now() + d);
    let mut tx = pool.begin().await.unwrap();
    let granted = una_acl::grant_studio_role_in(&mut tx, account, role, expires, None).await?;
    tx.commit().await.unwrap();
    Ok(granted)
}

const DAY: Option<Duration> = Some(Duration::from_hours(24));

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_owner_keeps_the_role(pool: PgPool) {
    let (ada, bea, cy) = (
        account(&pool, 1).await,
        account(&pool, 2).await,
        account(&pool, 3).await,
    );
    owner(&pool, ada, None).await;
    // The only owner can't go, nor be given an end date.
    assert!(last_owner(revoke(&pool, ada).await));
    assert!(last_owner(grant(&pool, ada, "owner", DAY).await));
    // Giving it again with no end is no change of the owners.
    assert_eq!(
        grant(&pool, ada, "owner", None).await.unwrap(),
        Granted::Kept
    );

    // A temporary second owner doesn't count: the permanent one stays.
    owner(&pool, bea, Some("1 day")).await;
    assert!(last_owner(revoke(&pool, ada).await));
    assert!(revoke(&pool, bea).await.unwrap());

    // With a second permanent owner, either may go, once.
    assert_eq!(
        grant(&pool, cy, "owner", None).await.unwrap(),
        Granted::Added
    );
    assert!(revoke(&pool, ada).await.unwrap());
    assert!(last_owner(revoke(&pool, cy).await));
    assert_eq!(owners(&pool).await, [3]);

    // A suspended owner isn't one the site can rely on.
    assert_eq!(
        grant(&pool, ada, "owner", None).await.unwrap(),
        Granted::Added
    );
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ada.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(last_owner(revoke(&pool, cy).await));
    // Nor is one given a Studio role: it couldn't sign in to use it.
    for role in ["owner", "operator"] {
        assert!(
            matches!(
                grant(&pool, ada, role, None).await,
                Err(Error::Conflict {
                    reason: "account_not_active"
                })
            ),
            "{role}"
        );
    }

    // Other Studio roles aren't held to it, and an unknown one is refused.
    assert_eq!(
        grant(&pool, cy, "operator", DAY).await.unwrap(),
        Granted::Added
    );
    let mut tx = pool.begin().await.unwrap();
    assert!(
        una_acl::revoke_studio_role_in(&mut tx, cy, "operator")
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    assert!(matches!(
        grant(&pool, cy, "nobody", None).await,
        Err(Error::NotFound {
            entity: "studio role"
        })
    ));
}

/// A site keeps an owner with no end date: owners that all have one can't
/// be taken away or run out one by one, nor can a first owner come with
/// one; with a permanent owner beside them they can.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn owners_with_end_dates_need_a_permanent_one(pool: PgPool) {
    let (ada, bea, cy) = (
        account(&pool, 1).await,
        account(&pool, 2).await,
        account(&pool, 3).await,
    );
    // No owner yet: the first can't come with an end.
    assert!(last_owner(grant(&pool, ada, "owner", DAY).await));
    // Owners that all end (as a migration could leave them): neither goes.
    owner(&pool, ada, Some("1 day")).await;
    owner(&pool, bea, Some("2 days")).await;
    assert!(last_owner(revoke(&pool, ada).await));
    assert!(last_owner(revoke(&pool, bea).await));
    assert!(last_owner(grant(&pool, cy, "owner", DAY).await));
    // With a permanent owner beside them, they may.
    assert_eq!(
        grant(&pool, cy, "owner", None).await.unwrap(),
        Granted::Added
    );
    assert!(revoke(&pool, ada).await.unwrap());
    assert!(revoke(&pool, bea).await.unwrap());
    assert_eq!(owners(&pool).await, [3]);
}

/// Giving an owner an end date, or an earlier one, is a change of the
/// owners ([`Granted::Ends`]); a later end, or the same, isn't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_end_for_an_owner_is_a_change(pool: PgPool) {
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    owner(&pool, ada, None).await;
    assert_eq!(
        grant(&pool, bea, "owner", None).await.unwrap(),
        Granted::Added
    );
    let week = Some(Duration::from_hours(7 * 24));
    assert!(matches!(
        grant(&pool, bea, "owner", week).await.unwrap(),
        Granted::Ends(_)
    ));
    assert!(matches!(
        grant(&pool, bea, "owner", DAY).await.unwrap(),
        Granted::Ends(_)
    ));
    assert_eq!(
        grant(&pool, bea, "owner", week).await.unwrap(),
        Granted::Kept
    );
    assert_eq!(
        grant(&pool, bea, "owner", None).await.unwrap(),
        Granted::Kept
    );
}

/// Two owners taken away at once: the second change waits for the first,
/// then counts without it, and is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_changes_at_once_leave_one_owner(pool: PgPool) {
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    owner(&pool, ada, None).await;
    owner(&pool, bea, None).await;

    let mut first = pool.begin().await.unwrap();
    una_acl::revoke_studio_role_in(&mut first, ada, "owner")
        .await
        .unwrap();
    let second = tokio::spawn({
        let pool = pool.clone();
        async move { revoke(&pool, bea).await }
    });
    waits_for_a_lock(&pool).await;
    first.commit().await.unwrap();
    assert!(last_owner(second.await.unwrap()));
    assert_eq!(owners(&pool).await, [2]);
}

/// An account that goes keeps an owner: it can't be the only owner of any
/// kind, nor the only permanent one; and one that holds none doesn't wait
/// for the owners' locks.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_that_goes_keeps_an_owner(pool: PgPool) {
    let (ada, bea, cy) = (
        account(&pool, 1).await,
        account(&pool, 2).await,
        account(&pool, 3).await,
    );
    let check = |losing: Id| {
        let pool = pool.clone();
        async move {
            let mut tx = pool.begin().await.unwrap();
            una_acl::keep_an_owner(&mut tx, losing).await
        }
    };
    owner(&pool, ada, Some("1 day")).await;
    assert!(last_owner(check(ada).await));
    owner(&pool, bea, None).await;
    check(ada).await.unwrap();
    assert!(last_owner(check(bea).await));

    let mut changing = pool.begin().await.unwrap();
    una_acl::lock_owners(&mut changing).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), check(cy))
        .await
        .expect("no wait for the owners' locks")
        .unwrap();
    changing.rollback().await.unwrap();
}

/// Until a session of this test's database waits for a lock.
async fn waits_for_a_lock(pool: &PgPool) {
    let waiting = async {
        loop {
            let blocked: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            if blocked > 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), waiting)
        .await
        .expect("the second change waits for the first");
}

/// Whoever had Studio before Studio roles keeps it: every account holding
/// `admin` (for as long as it does) becomes an owner, deleted accounts and
/// ended roles aside, the holders of a member role a site gave
/// `admin.manage` get a Studio role holding every part, and the admin
/// API's two-factor switch becomes Studio's.
#[sqlx::test(migrations = false)]
async fn admins_become_owners(pool: PgPool) {
    empty(&pool).await;
    let before = Migrator::with_migrations(
        una_db::MIGRATOR
            .iter()
            .filter(|m| m.version < STUDIO_ROLES)
            .cloned()
            .collect(),
    );
    before.run(&pool).await.unwrap();
    for id in 1..=5 {
        account(&pool, id).await;
    }
    sqlx::query("UPDATE accounts SET status = 'deleted' WHERE id = 4")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO account_roles (account_id, role, expires_at) VALUES
             (1, 'admin', NULL), (2, 'admin', now() + interval '1 day'), (3, 'admin', now() - interval '1 day'),
             (4, 'admin', NULL), (5, 'moderator', NULL)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES ('admin', '{\"require_two_factor\": false}')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO role_permissions (role, permission, allowed) VALUES ('moderator', 'admin.manage', true)",
    )
    .execute(&pool)
    .await
    .unwrap();

    una_db::MIGRATOR.run(&pool).await.unwrap();
    let held: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT account_id, expires_at IS NULL FROM account_studio_roles WHERE role = 'owner' ORDER BY account_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(held, [(1, true), (2, false)]);
    let setting: serde_json::Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'studio'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(setting["require_two_factor"], false);
    let manage: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM role_permissions WHERE permission = 'admin.manage'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(manage, 0);
    let operator: Vec<String> = sqlx::query_scalar(
        "SELECT permission FROM studio_role_permissions WHERE role = 'operator' ORDER BY permission",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(operator.len(), 7);
    assert!(!operator.contains(&"studio.roles".to_owned()));
    // Moderators had all of Studio through `admin.manage`: they keep it, as
    // a Studio role of theirs holding every part.
    let moderators: Vec<(i64, String)> = sqlx::query_as(
        "SELECT account_id, role FROM account_studio_roles WHERE role <> 'owner' ORDER BY account_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(moderators, [(5, "moderator".to_owned())]);
    let parts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM studio_role_permissions WHERE role = 'moderator'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(parts, 9);
}

/// Where every admin's role ends, the owners can't all run out: the one
/// whose role lasts longest is an owner with no end, the others keep
/// theirs.
#[sqlx::test(migrations = false)]
async fn temporary_admins_leave_a_permanent_owner(pool: PgPool) {
    empty(&pool).await;
    let before = Migrator::with_migrations(
        una_db::MIGRATOR
            .iter()
            .filter(|m| m.version < STUDIO_ROLES)
            .cloned()
            .collect(),
    );
    before.run(&pool).await.unwrap();
    for id in 1..=3 {
        account(&pool, id).await;
    }
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = 3")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO account_roles (account_id, role, expires_at) VALUES
             (1, 'admin', now() + interval '2 days'), (2, 'admin', now() + interval '5 days'),
             (3, 'admin', now() + interval '9 days')",
    )
    .execute(&pool)
    .await
    .unwrap();
    una_db::MIGRATOR.run(&pool).await.unwrap();
    let held: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT account_id, expires_at IS NULL FROM account_studio_roles WHERE role = 'owner' ORDER BY account_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(held, [(1, false), (2, true), (3, false)]);
}
