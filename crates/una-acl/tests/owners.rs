//! Studio's owners: a site that has one keeps one, by taking the role away,
//! by giving it an end date or by the account going, also when two such
//! changes run at once; and the accounts that held `admin` before Studio
//! roles became owners.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use sqlx::PgPool;
use sqlx::migrate::Migrator;
use una_core::{Error, Id};

const STUDIO_ROLES: i64 = 20261121000271;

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
) -> una_core::Result<bool> {
    let mut tx = pool.begin().await.unwrap();
    let new = una_acl::grant_studio_role_in(&mut tx, account, role, expires, None).await?;
    tx.commit().await.unwrap();
    Ok(new)
}

const DAY: Option<Duration> = Some(Duration::from_secs(86_400));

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
    assert!(!grant(&pool, ada, "owner", None).await.unwrap());

    // A temporary second owner doesn't count: the permanent one stays.
    owner(&pool, bea, Some("1 day")).await;
    assert!(last_owner(revoke(&pool, ada).await));
    assert!(revoke(&pool, bea).await.unwrap());

    // With a second permanent owner, either may go, once.
    assert!(grant(&pool, cy, "owner", None).await.unwrap());
    assert!(revoke(&pool, ada).await.unwrap());
    assert!(last_owner(revoke(&pool, cy).await));
    assert_eq!(owners(&pool).await, [3]);

    // A suspended owner isn't one the site can rely on.
    assert!(grant(&pool, ada, "owner", None).await.unwrap());
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ada.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(last_owner(revoke(&pool, cy).await));

    // Other Studio roles aren't held to it, and an unknown one is refused.
    assert!(grant(&pool, cy, "operator", DAY).await.unwrap());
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
/// ended roles aside, and the admin API's two-factor switch becomes
/// Studio's.
#[sqlx::test(migrations = false)]
async fn admins_become_owners(pool: PgPool) {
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
}
