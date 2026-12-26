//! A site that has an active account holding `admin` with no end date
//! keeps one: taking the role away or giving it an end date can't leave
//! none, also when two such changes run at once.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use sqlx::PgPool;
use una_core::{Error, Id};
use una_db::Db;

async fn account(pool: &PgPool, id: i64) -> Id {
    sqlx::query("INSERT INTO accounts (id, email) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("a{id}@example.com"))
        .execute(pool)
        .await
        .unwrap();
    Id::from_raw(id)
}

async fn admin(pool: &PgPool, account: Id, expires: Option<&str>) {
    sqlx::query(
        "INSERT INTO account_roles (account_id, role, expires_at) VALUES ($1, 'admin', now() + $2::interval)",
    )
    .bind(account.get())
    .bind(expires)
    .execute(pool)
    .await
    .unwrap();
}

async fn roles(pool: &PgPool, account: Id) -> Vec<String> {
    sqlx::query_scalar("SELECT role FROM account_roles WHERE account_id = $1 ORDER BY role")
        .bind(account.get())
        .fetch_all(pool)
        .await
        .unwrap()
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

fn last_admin(result: una_core::Result<()>) -> bool {
    matches!(
        result,
        Err(Error::Conflict {
            reason: "last_admin"
        })
    )
}

/// Takes `admin` away from a profile alone, as Studio does.
async fn take_from_profile(pool: &PgPool, profile: Id) -> una_core::Result<()> {
    let mut tx = pool.begin().await?;
    una_acl::take_role_in(&mut tx, una_acl::Grantee::Profile(profile), "admin").await?;
    tx.commit().await?;
    Ok(())
}

const DAY: Option<Duration> = Some(Duration::from_hours(24));

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_permanent_admin_keeps_the_role(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let (ada, bea, cy) = (
        account(&pool, 1).await,
        account(&pool, 2).await,
        account(&pool, 3).await,
    );
    admin(&pool, ada, None).await;
    // A temporary admin doesn't count, and can always go.
    admin(&pool, bea, Some("1 day")).await;

    assert!(last_admin(una_acl::revoke_role(&db, ada, "admin").await));
    assert!(last_admin(
        una_acl::assign_role(&db, ada, "admin", DAY, None).await
    ));
    assert_eq!(roles(&pool, ada).await, ["admin"]);
    let permanent: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
        "SELECT expires_at FROM account_roles WHERE account_id = $1 AND role = 'admin'",
    )
    .bind(ada.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(permanent, None);
    // Giving it again with no end, and other roles, are not held to it.
    una_acl::assign_role(&db, ada, "admin", None, None)
        .await
        .unwrap();
    una_acl::assign_role(&db, ada, "moderator", DAY, None)
        .await
        .unwrap();
    una_acl::revoke_role(&db, ada, "moderator").await.unwrap();
    una_acl::revoke_role(&db, bea, "admin").await.unwrap();

    // With a second permanent admin, either one may go, once.
    admin(&pool, cy, None).await;
    una_acl::assign_role(&db, ada, "admin", DAY, None)
        .await
        .unwrap();
    assert!(last_admin(una_acl::revoke_role(&db, cy, "admin").await));
    una_acl::assign_role(&db, ada, "admin", None, None)
        .await
        .unwrap();
    una_acl::revoke_role(&db, cy, "admin").await.unwrap();
    assert!(last_admin(una_acl::revoke_role(&db, ada, "admin").await));

    // A suspended admin isn't one the site can rely on.
    admin(&pool, cy, None).await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(cy.get())
        .execute(&pool)
        .await
        .unwrap();
    assert!(last_admin(una_acl::revoke_role(&db, ada, "admin").await));
    una_acl::revoke_role(&db, cy, "admin").await.unwrap();
}

/// A site with no permanent admin isn't held to the rule.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_without_a_permanent_admin_is_not_held(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let ada = account(&pool, 1).await;
    admin(&pool, ada, Some("1 day")).await;
    una_acl::assign_role(&db, ada, "admin", DAY, None)
        .await
        .unwrap();
    una_acl::revoke_role(&db, ada, "admin").await.unwrap();
    assert!(roles(&pool, ada).await.is_empty());
}

/// Two permanent admins taken away at once: the second change waits for
/// the first, then counts without it, and is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_changes_at_once_leave_one_admin(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    admin(&pool, ada, None).await;
    admin(&pool, bea, None).await;

    let mut first = pool.begin().await.unwrap();
    una_acl::revoke_role_in(&mut first, ada, "admin")
        .await
        .unwrap();
    // Bea's revoke starts while Ada's is open, and waits on its locks.
    let second = tokio::spawn({
        let db = db.clone();
        async move { una_acl::revoke_role(&db, bea, "admin").await }
    });
    waits_for_a_lock(&pool).await;
    first.commit().await.unwrap();
    assert!(last_admin(second.await.unwrap()));
    assert!(roles(&pool, ada).await.is_empty());
    assert_eq!(roles(&pool, bea).await, ["admin"]);

    // The same with an end date given while a revoke is open.
    let cy = account(&pool, 3).await;
    admin(&pool, cy, None).await;
    let mut first = pool.begin().await.unwrap();
    una_acl::revoke_role_in(&mut first, cy, "admin")
        .await
        .unwrap();
    let second = tokio::spawn({
        let db = db.clone();
        async move { una_acl::assign_role(&db, bea, "admin", DAY, None).await }
    });
    waits_for_a_lock(&pool).await;
    first.commit().await.unwrap();
    assert!(last_admin(second.await.unwrap()));
}

/// An account that goes altogether keeps both rules: it can't be the last
/// admin of any kind, nor the last permanent one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_that_goes_keeps_an_admin(pool: PgPool) {
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    let check = |losing: Id| {
        let pool = pool.clone();
        async move {
            let mut tx = pool.begin().await.unwrap();
            una_acl::keep_an_admin(&mut tx, losing).await
        }
    };
    // Ada is the only admin, with an end date.
    admin(&pool, ada, Some("1 day")).await;
    assert!(last_admin(check(ada).await));
    // Bea, a permanent one, joins: Ada may go, Bea not.
    admin(&pool, bea, None).await;
    check(ada).await.unwrap();
    assert!(last_admin(check(bea).await));
}

/// Deleting an account that holds no admin role doesn't wait for a change
/// of the admins.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_goes_without_waiting_for_the_admins(pool: PgPool) {
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    admin(&pool, ada, None).await;
    let mut changing = pool.begin().await.unwrap();
    una_acl::lock_admins(&mut changing).await.unwrap();
    let mut going = pool.begin().await.unwrap();
    tokio::time::timeout(
        Duration::from_secs(3),
        una_acl::keep_an_admin(&mut going, bea),
    )
    .await
    .expect("no wait for the admins' locks")
    .unwrap();
    changing.rollback().await.unwrap();
}

async fn person(pool: &PgPool, account: Id, id: i64) -> Id {
    sqlx::query(
        "INSERT INTO profiles (id, account_id, kind, display_name) VALUES ($1, $2, 'person', 'P')",
    )
    .bind(id)
    .bind(account.get())
    .execute(pool)
    .await
    .unwrap();
    Id::from_raw(id)
}

/// `admin` given to profiles counts for their account, once: the account
/// stays a permanent admin while any of its grants (its own or another
/// profile's) has no end date, and the last one can't go or be given one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_on_profiles_count_for_their_account(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    let (first, second) = (person(&pool, ada, 11).await, person(&pool, ada, 12).await);
    una_acl::assign_profile_role(&db, first, "admin", None, None)
        .await
        .unwrap();
    una_acl::assign_profile_role(&db, second, "admin", None, None)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let guarded = una_acl::lock_guarded(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(
        guarded.admins,
        [una_acl::Holder {
            account: ada,
            permanent: true
        }]
    );
    assert_eq!(guarded.admin_grants.len(), 2);
    // Another of Ada's profiles still holds it: the first may end, or go.
    una_acl::assign_profile_role(&db, first, "admin", DAY, None)
        .await
        .unwrap();
    take_from_profile(&pool, first).await.unwrap();
    // The last of them can't.
    assert!(last_admin(take_from_profile(&pool, second).await));
    assert!(last_admin(
        una_acl::assign_profile_role(&db, second, "admin", DAY, None).await
    ));
    // Her account's own grant keeps her one: then the profile's may go.
    una_acl::assign_role(&db, ada, "admin", None, None)
        .await
        .unwrap();
    take_from_profile(&pool, second).await.unwrap();
    assert!(last_admin(una_acl::revoke_role(&db, ada, "admin").await));
    // Bea's profile is a permanent admin too: Ada's may go.
    let bea_person = person(&pool, bea, 21).await;
    una_acl::assign_profile_role(&db, bea_person, "admin", None, None)
        .await
        .unwrap();
    una_acl::revoke_role(&db, ada, "admin").await.unwrap();
    // Deleting Bea's account would leave none.
    let mut tx = pool.begin().await.unwrap();
    assert!(last_admin(una_acl::keep_an_admin(&mut tx, bea).await));
    tx.rollback().await.unwrap();
    // A group is no profile that holds member roles.
    sqlx::query(
        "INSERT INTO profiles (id, account_id, kind, display_name) VALUES (31, 1, 'group', 'G')",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(matches!(
        una_acl::assign_profile_role(&db, Id::from_raw(31), "premium", None, None).await,
        Err(Error::NotFound { .. })
    ));
}

/// `admin` on a pending or suspended profile doesn't count: that profile
/// acts with `pending` or `suspended` alone, so nobody can use the grant
/// while it lasts. The site's last working admin keeps the role.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_on_inactive_profiles_dont_count(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let (ada, bea) = (account(&pool, 1).await, account(&pool, 2).await);
    let organization = person(&pool, ada, 12).await;
    let bea_person = person(&pool, bea, 21).await;
    admin(&pool, ada, None).await;
    una_acl::assign_profile_role(&db, organization, "admin", None, None)
        .await
        .unwrap();
    una_acl::assign_profile_role(&db, bea_person, "admin", None, None)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET status = 'pending' WHERE id = 12")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = 21")
        .execute(&pool)
        .await
        .unwrap();
    let mut tx = pool.begin().await.unwrap();
    let guarded = una_acl::lock_guarded(&mut tx).await.unwrap();
    tx.rollback().await.unwrap();
    assert_eq!(
        guarded.admins,
        [una_acl::Holder {
            account: ada,
            permanent: true
        }]
    );
    assert_eq!(guarded.admin_grants.len(), 1);
    // Neither Ada's pending organization nor Bea's suspended person keeps
    // the site an admin: Ada's own grant stays, alone or everywhere.
    assert!(last_admin(una_acl::revoke_role(&db, ada, "admin").await));
    let mut tx = pool.begin().await.unwrap();
    assert!(matches!(
        una_acl::take_role_everywhere_in(&mut tx, ada, "admin").await,
        Err(Error::Conflict {
            reason: "last_admin"
        })
    ));
    tx.rollback().await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    assert!(last_admin(una_acl::keep_an_admin(&mut tx, ada).await));
    tx.rollback().await.unwrap();
    // Active again, Bea's profile is an admin: Ada's may go.
    sqlx::query("UPDATE profiles SET status = 'active' WHERE id = 21")
        .execute(&pool)
        .await
        .unwrap();
    una_acl::revoke_role(&db, ada, "admin").await.unwrap();
    // Taking a role from an account everywhere takes its profiles' too.
    let mut tx = pool.begin().await.unwrap();
    assert_eq!(
        una_acl::take_role_everywhere_in(&mut tx, ada, "admin")
            .await
            .unwrap(),
        1
    );
    tx.commit().await.unwrap();
    assert_eq!(roles(&pool, ada).await, Vec::<String>::new());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM profile_roles WHERE account_id = 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

/// Nothing grants a role that follows from an account's state, from
/// Studio or the command line alike.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn derived_roles_are_never_granted(pool: PgPool) {
    let db = Db::from_pool(pool.clone());
    let ada = account(&pool, 1).await;
    let profile = person(&pool, ada, 11).await;
    for role in una_kernel::roles::DERIVED {
        assert!(
            matches!(
                una_acl::assign_role(&db, ada, role, None, None).await,
                Err(Error::Invalid(_))
            ),
            "{role}"
        );
        assert!(
            matches!(
                una_acl::assign_profile_role(&db, profile, role, None, None).await,
                Err(Error::Invalid(_))
            ),
            "{role}"
        );
    }
}
