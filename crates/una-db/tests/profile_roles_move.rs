//! The move of member roles from accounts to their profiles
//! (`20261121000320_acl_profile_roles.sql`, docs/upgrade.md), run on a
//! database that has rows: what each account's roles become, and what the
//! importer remembers of the ones it gave.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use sqlx::migrate::Migrator;
use sqlx::{ConnectOptions, PgPool};
use una_db::{Db, DbConfig, MIGRATOR};

const MOVE: i64 = 20261121000320;

fn config(pool: &PgPool) -> DbConfig {
    DbConfig {
        url: pool.connect_options().to_url_lossy().to_string(),
        min_connections: 0,
        ..DbConfig::default()
    }
}

/// The database as `CREATE DATABASE` makes it from an untouched template: CI's
/// template1 holds the migrations (scripts/ci-template.sh).
async fn empty(pool: &PgPool) {
    sqlx::raw_sql("DROP SCHEMA public CASCADE; CREATE SCHEMA public")
        .execute(pool)
        .await
        .unwrap();
}

async fn run(pool: &PgPool, sql: &'static str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

/// Ada (an admin, with premium ending soon) has a person, an organization
/// and a group. Brook was imported: the importer gave his account
/// `moderator` (UNA's level 7 on one of his profiles), and an admin here
/// gave him `premium`; his person and organization came from UNA, and he
/// made a second organization here. Cy has no profile.
#[sqlx::test(migrations = false)]
async fn account_roles_move_to_profiles(pool: PgPool) {
    empty(&pool).await;
    let db = Db::connect(&config(&pool), "una-test").await.unwrap();
    let before = Migrator::with_migrations(
        MIGRATOR
            .iter()
            .filter(|m| m.version < MOVE)
            .cloned()
            .collect(),
    );
    db.migrate(&before).await.unwrap();
    run(
        &pool,
        "INSERT INTO accounts (id, email) VALUES
           (1, 'ada@example.test'), (2, 'brook@example.test'), (3, 'cy@example.test');
         INSERT INTO profiles (id, account_id, kind, display_name) VALUES
           (11, 1, 'person', 'Ada'), (12, 1, 'organization', 'Quill'), (13, 1, 'group', 'Club'),
           (21, 2, 'person', 'Brook'), (22, 2, 'organization', 'Kiln'),
           (23, 2, 'organization', 'Made here');
         INSERT INTO account_roles (account_id, role, granted_at, expires_at, granted_by) VALUES
           (1, 'admin', '2026-01-01T00:00:00Z', NULL, NULL),
           (1, 'premium', '2026-01-01T00:00:00Z', now() + interval '3 days', 1),
           (2, 'moderator', '2026-02-01T00:00:00Z', NULL, NULL),
           (2, 'premium', '2026-03-01T00:00:00Z', NULL, 1),
           (3, 'premium', '2026-01-01T00:00:00Z', NULL, 1);
         INSERT INTO import_ids (entity, legacy_id, id, written) VALUES
           ('account', 200, 2, NULL),
           ('profile', 2100, 21, NULL), ('profile', 2200, 22, NULL),
           ('account_role', 200, 2,
            '{\"roles\": {\"moderator\": \"2026-02-01T00:00:00Z\"}, \"removed\": [\"premium\"]}');",
    )
    .await;

    db.migrate(&MIGRATOR).await.unwrap();

    let held: Vec<(String, String, bool)> = sqlx::query_as(
        "SELECT 'account ' || account_id, role, reminded_at IS NOT NULL FROM account_roles
         UNION ALL
         SELECT 'profile ' || profile_id, role, reminded_at IS NOT NULL FROM profile_roles
         ORDER BY 1, 2",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let row =
        |holder: &str, role: &str, reminded: bool| (holder.to_owned(), role.to_owned(), reminded);
    assert_eq!(
        held,
        [
            // Admin stays the account's.
            row("account 1", "admin", false),
            // An account with no profile keeps its roles.
            row("account 3", "premium", false),
            // Ada's premium is on her person and her organization, not her
            // group, and its one term is reminded about once.
            row("profile 11", "premium", false),
            row("profile 12", "premium", true),
            // The importer's moderator goes only to Brook's profiles from
            // UNA; the premium given here goes to every one.
            row("profile 21", "moderator", false),
            row("profile 21", "premium", false),
            row("profile 22", "moderator", false),
            row("profile 22", "premium", false),
            row("profile 23", "premium", false),
        ]
    );
    // The copies keep the grant as it was.
    let (granted_at, granted_by): (String, Option<i64>) = sqlx::query_as(
        "SELECT to_char(granted_at AT TIME ZONE 'UTC', 'YYYY-MM-DD'), granted_by
         FROM profile_roles WHERE profile_id = 23 AND role = 'premium'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((granted_at.as_str(), granted_by), ("2026-03-01", Some(1)));

    // What the importer remembers follows: each imported profile has the
    // record, with the `granted_at` of the row copied there, so that `una
    // import --full` takes moderator from the one UNA gives no level; the
    // account's record is gone, as nothing of it is left on the account.
    let records: Vec<(String, i64, i64, serde_json::Value)> = sqlx::query_as(
        "SELECT entity, legacy_id, id, written FROM import_ids
         WHERE entity IN ('account_role', 'profile_role') ORDER BY entity, legacy_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let record =
        json!({ "roles": { "moderator": "2026-02-01T00:00:00Z" }, "removed": ["premium"] });
    assert_eq!(
        records,
        [
            ("profile_role".to_owned(), 2100, 21, record.clone()),
            ("profile_role".to_owned(), 2200, 22, record),
        ]
    );
    // `account` comes before `member`, with no two roles in one place.
    let order: Vec<(String, i32)> =
        sqlx::query_as("SELECT key, position FROM roles ORDER BY position")
            .fetch_all(&pool)
            .await
            .unwrap();
    let keys: Vec<&str> = order.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        keys,
        [
            "guest",
            "unconfirmed",
            "pending",
            "suspended",
            "account",
            "member",
            "premium",
            "moderator",
            "admin",
            "workspace_guest",
            "workspace_admin",
        ]
    );
    let mut positions: Vec<i32> = order.iter().map(|(_, p)| *p).collect();
    positions.dedup();
    assert_eq!(positions.len(), order.len());
    // Nothing gives a group a member role, however it is written.
    let refused =
        sqlx::query("INSERT INTO profile_roles (profile_id, role) VALUES (13, 'premium')")
            .execute(&pool)
            .await;
    assert!(refused.is_err());
}
