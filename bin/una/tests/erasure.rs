//! What a deleted account or profile leaves behind across the modules: no
//! words about the person and none of the rows that were only theirs, for
//! deletions now and for those from before, while what others still see of
//! them (a comment's author) goes on rendering. Every job runs twice.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

const PASSWORD: &str = "a long passphrase";

/// Rows that are one profile's or one account's alone, each counted by the
/// id it is kept under: `$1` the profile, `$2` its account.
const THEIRS: &[&str] = &[
    "notification_prefs WHERE profile_id = $1",
    "notifications WHERE recipient_id = $1",
    "layout_saved_views WHERE profile_id = $1",
    "profile_tabs WHERE profile_id = $1",
    "content_defaults WHERE profile_id = $1",
    "discussion_subscriptions WHERE profile_id = $1",
    "discussion_reads WHERE profile_id = $1",
    "thread_channel_follows WHERE profile_id = $1",
    "thread_follows WHERE profile_id = $1",
    "thread_marks WHERE profile_id = $1",
    "dismissed_profiles WHERE $1 IN (profile_id, dismissed_id)",
    "profile_roles WHERE profile_id = $1",
    "studio_bookmarks WHERE account_id = $2",
    "permission_usage WHERE account_id = $2",
    "account_roles WHERE account_id = $2",
    "account_studio_roles WHERE account_id = $2",
    "contact_messages WHERE account_id = $2",
    "agent_threads WHERE account_id = $2",
    "invites WHERE inviter_id = $1 AND email IS NOT NULL",
];

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_modules(pool, modules::all(), |_| {}).await
}

async fn created(app: &TestApp, uri: &str, who: &Member, body: Value) -> Value {
    let reply = app.post(uri, &who.auth, body).await;
    assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    reply.body
}

async fn run(pool: &PgPool, sql: &str, who: &Member) {
    sqlx::query(sqlx::AssertSqlSafe(sql.to_owned()))
        .bind(who.profile_id.get())
        .bind(who.account_id.get())
        .execute(pool)
        .await
        .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The rows of [`THEIRS`] there are for `who`.
async fn theirs(pool: &PgPool, who: &Member) -> Vec<(&'static str, i64)> {
    let mut found = Vec::new();
    for rows in THEIRS {
        // Both ids are bound whichever the row is kept under.
        let sql = format!("SELECT count(*) FROM {rows} AND $1::bigint > 0 AND $2::bigint > 0");
        let n: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(who.profile_id.get())
            .bind(who.account_id.get())
            .fetch_one(pool)
            .await
            .unwrap_or_else(|e| panic!("{rows}: {e}"));
        found.push((*rows, n));
    }
    found
}

/// Gives `who` a row of each kind in [`THEIRS`], and words of their own.
async fn fill(app: &TestApp, pool: &PgPool, who: &Member, other: &Member) {
    let category: i64 = sqlx::query_scalar("SELECT id FROM discussion_categories LIMIT 1")
        .fetch_optional(pool)
        .await
        .unwrap()
        .unwrap_or_default();
    let mut discussion = json!({ "title": "Boats", "body_html": "<p>Which?</p>" });
    if category != 0 {
        discussion["category_id"] = json!(category.to_string());
    }
    created(app, "/api/v1/discussions", other, discussion).await;
    created(
        app,
        "/api/v1/invites",
        who,
        json!({ "email": "friend@example.org" }),
    )
    .await;
    for sql in [
        "UPDATE profiles SET about = 'I sail at dawn' WHERE id = $1 AND $2::bigint > 0",
        "INSERT INTO notification_prefs (profile_id, kind, channel, enabled)
         SELECT $1, 'timeline.reposted', 'email', false WHERE $2::bigint > 0",
        "INSERT INTO notifications (id, recipient_id, kind, group_key, last_event)
         SELECT $1, $1, 'graph.followed', 'x', 1 WHERE $2::bigint > 0",
        "INSERT INTO layout_saved_views (id, profile_id, path, name)
         SELECT $1, $1, '/groups', 'My clinic' WHERE $2::bigint > 0",
        "INSERT INTO profile_tabs (id, profile_id, name, kind, position)
         SELECT $1, $1, 'My clinic', 'posts.list', 0 WHERE $2::bigint > 0",
        "INSERT INTO content_defaults (profile_id, audience)
         SELECT $1, 'friends' WHERE $2::bigint > 0 ON CONFLICT DO NOTHING",
        "INSERT INTO discussion_subscriptions (discussion_id, profile_id)
         SELECT id, $1 FROM discussions WHERE $2::bigint > 0 ON CONFLICT DO NOTHING",
        "INSERT INTO discussion_reads (profile_id, discussion_id)
         SELECT $1, id FROM discussions WHERE $2::bigint > 0 ON CONFLICT DO NOTHING",
        "INSERT INTO thread_channels (id, context_id, slug, name)
         SELECT $1, min(id), 'c' || $1, 'News' FROM profiles WHERE id <> $1 AND $2::bigint > 0",
        "INSERT INTO thread_messages (id, channel_id, root_id) SELECT $1, $1, $1 WHERE $2::bigint > 0",
        "INSERT INTO thread_channel_follows (channel_id, profile_id) SELECT $1, $1 WHERE $2::bigint > 0",
        "INSERT INTO thread_follows (message_id, profile_id, following) SELECT $1, $1, true WHERE $2::bigint > 0",
        "INSERT INTO thread_marks (thread_id, profile_id, following, last_at) SELECT $1, $1, true, now() WHERE $2::bigint > 0",
        "INSERT INTO studio_bookmarks (account_id, app) SELECT $2, 'jobs' WHERE $1::bigint > 0",
        "INSERT INTO permission_usage (account_id, permission, window_start, used)
         SELECT $2, 'groups.create', 'epoch', 1 WHERE $1::bigint > 0",
        "INSERT INTO account_roles (account_id, role) SELECT $2, 'moderator' WHERE $1::bigint > 0",
        "INSERT INTO profile_roles (profile_id, account_id, role) VALUES ($1, $2, 'moderator')",
        "INSERT INTO contact_messages (id, account_id, name, email, subject, body)
         SELECT $1, $2, 'Zoe', 'zoe@example.net', 'My clinic', 'I sail at dawn'",
        "INSERT INTO account_studio_roles (account_id, role)
         SELECT $2, min(key) FROM studio_roles WHERE key <> 'owner' AND $1::bigint > 0",
    ] {
        run(pool, sql, who).await;
    }
    for (me, them) in [(who, other), (other, who)] {
        sqlx::query("INSERT INTO dismissed_profiles (profile_id, dismissed_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(me.profile_id.get())
            .bind(them.profile_id.get())
            .execute(pool)
            .await
            .unwrap();
    }
    sqlx::query(
        "WITH p AS (INSERT INTO agent_providers (id, name, kind, model)
                    VALUES (901, 'None', 'scripted', 'none') ON CONFLICT DO NOTHING),
              a AS (INSERT INTO agents (id, name, profile_id, session_token, provider_id)
                    VALUES (902, 'Helper', $1, 'x', 901) ON CONFLICT DO NOTHING)
         INSERT INTO agent_threads (id, agent_id, account_id, title)
         VALUES ($2, 902, $2, 'About my health')",
    )
    .bind(other.profile_id.get())
    .bind(who.account_id.get())
    .execute(pool)
    .await
    .unwrap();
    let held = theirs(pool, who).await;
    assert!(held.iter().all(|(_, n)| *n > 0), "{held:?}");
}

async fn delete_account(app: &TestApp, who: &Member, password: &str) -> StatusCode {
    app.post(
        "/api/v1/me/delete",
        &who.auth,
        json!({ "current_password": password }),
    )
    .await
    .status
}

/// Runs the job that goes back over earlier deletions.
async fn sweep(app: &TestApp, pool: &PgPool) {
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload) VALUES ($1, 'identity.erase_earlier', 'null')",
    )
    .bind(app.state().new_id().unwrap().get())
    .execute(pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    app.sync().await;
}

/// What a profile's row says: its handle, name and about.
async fn words(pool: &PgPool, who: &Member) -> (Option<String>, String, String) {
    sqlx::query_as("SELECT handle::text, display_name, about FROM profiles WHERE id = $1")
        .bind(who.profile_id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

fn neutral() -> (Option<String>, String, String) {
    (None, "Deleted profile".into(), String::new())
}

/// A deleted account keeps none of its private rows and no words, its
/// comment still has an author others can render, and nobody can take the
/// handle that texts written before still name.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_account_leaves_no_words_and_no_rows(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    fill(&app, &pool, &ana, &bob).await;
    fill(&app, &pool, &bob, &ana).await;
    let post = created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's", "body_html": "<p>Hello @ana</p>", "audience": "public" }),
    )
    .await;
    let comments = format!("/api/v1/content/{}/comments", post["id"].as_str().unwrap());
    created(&app, &comments, &ana, json!({ "body": "Nice" })).await;
    let author = async || {
        let list = app.get(&comments, &bob.auth).await;
        assert_eq!(list.status, StatusCode::OK, "{}", list.body);
        list.body["items"][0]["author"].clone()
    };
    assert_eq!(author().await["handle"], "ana");
    let bobs = theirs(&pool, &bob).await;

    assert_eq!(
        delete_account(&app, &ana, PASSWORD).await,
        StatusCode::NO_CONTENT
    );
    app.kernel.run_pending().await.unwrap();
    app.sync().await;

    let left = theirs(&pool, &ana).await;
    assert!(left.iter().all(|(_, n)| *n == 0), "{left:?}");
    assert_eq!(words(&pool, &ana).await, neutral());
    let shown = author().await;
    assert_eq!(shown["id"], json!(ana.profile_id));
    assert_eq!(shown["display_name"], "Deleted profile");
    assert_eq!(shown["handle"], Value::Null);
    assert_eq!(shown["about"], "");

    // Nobody becomes the `@ana` others wrote of.
    app.get("/api/v1/profiles/by-handle/ana", &bob.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);
    let signup = json!({ "email": "ana2@example.com", "password": PASSWORD,
                         "display_name": "Ana", "handle": "ana" });
    app.post("/api/v1/auth/register", &Auth::None, signup)
        .await
        .assert_problem(StatusCode::CONFLICT, "handle_taken");
    let taken = json!({ "display_name": "Ana", "handle": "ana" });
    app.post("/api/v1/groups", &bob.auth, taken.clone())
        .await
        .assert_problem(StatusCode::CONFLICT, "handle_taken");
    app.patch(
        &format!("/api/v1/profiles/{}", bob.profile_id),
        &bob.auth,
        json!({ "handle": "ana" }),
    )
    .await
    .assert_problem(StatusCode::CONFLICT, "handle_taken");

    // The importer gives a profile no handle rather than such a one.
    let mut conn = pool.acquire().await.unwrap();
    let asked = ["Ana".to_owned(), "bob".to_owned()];
    let retired =
        una_identity::retired_handles(&mut conn, una_identity::HOME_WORKSPACE, &asked).await;
    assert_eq!(retired.unwrap().into_iter().collect::<Vec<_>>(), ["Ana"]);
    drop(conn);

    // What goes on around what she wrote is told to nobody: a row about it
    // would stay for good, its reader gone.
    let comment = app.get(&comments, &bob.auth).await.body["items"][0]["id"].clone();
    created(
        &app,
        &comments,
        &bob,
        json!({ "body": "Thanks", "parent_id": comment }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    let told: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE recipient_id = $1")
            .bind(ana.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(told, 0, "a deleted account is notified of a reply");

    // Another's rows are theirs, but what they had with the one who went.
    for ((rows, before), (_, now)) in bobs.iter().zip(theirs(&pool, &bob).await) {
        if !rows.starts_with("dismissed_profiles") && !rows.starts_with("notifications") {
            assert!(now >= *before, "{rows}: {before}, now {now}");
        }
    }
    assert_eq!(words(&pool, &bob).await.0.as_deref(), Some("bob"));
}

/// A deletion refused for its password takes nothing, nor does one that
/// was never committed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_refused_deletion_leaves_everything(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    fill(&app, &pool, &ana, &bob).await;
    app.kernel.run_pending().await.unwrap();
    let before = (theirs(&pool, &ana).await, words(&pool, &ana).await);
    assert_eq!(
        delete_account(&app, &ana, "not the passphrase").await,
        StatusCode::UNAUTHORIZED
    );
    let mut tx = pool.begin().await.unwrap();
    sqlx::query(
        "UPDATE accounts SET status = 'deleted', email = 'gone@deleted.invalid' WHERE id = $1",
    )
    .bind(ana.account_id.get())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    sweep(&app, &pool).await;
    assert_eq!(
        (theirs(&pool, &ana).await, words(&pool, &ana).await),
        before
    );
}

/// The accounts and profiles deleted before any of this was erased lose the
/// same: one the importer only marked deleted, its profile left active and
/// its email and password in place, one with no profile at all, and a
/// profile deleted alone. Suspended people and groups keep what they have.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn earlier_deletions_lose_the_same(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    for who in [&ana, &cyd, &dee] {
        fill(&app, &pool, who, &bob).await;
    }
    created(
        &app,
        "/api/v1/groups",
        &ana,
        json!({ "display_name": "Sailing", "handle": "sailing" }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    let dees = (theirs(&pool, &dee).await, words(&pool, &dee).await);
    for sql in [
        "UPDATE accounts SET status = 'deleted', updated_at = now() - interval '1 year' WHERE id = $2 AND $1::bigint > 0",
        "INSERT INTO recovery_codes (account_id, code_hash) SELECT $2, 'x' WHERE $1::bigint > 0",
    ] {
        run(&pool, sql, &ana).await;
    }
    run(
        &pool,
        "UPDATE profiles SET status = 'deleted', updated_at = now() - interval '1 year' WHERE id = $1 AND account_id = $2",
        &cyd,
    )
    .await;
    run(
        &pool,
        "UPDATE profiles SET status = 'suspended', updated_at = now() - interval '1 year' WHERE id = $1 AND account_id = $2",
        &dee,
    )
    .await;
    // An account that never had a profile, and its chat.
    for sql in [
        "INSERT INTO accounts (id, email, status, updated_at) VALUES (5, 'eve@example.com', 'deleted', now() - interval '1 year')",
        "INSERT INTO agent_threads (id, agent_id, account_id) VALUES (6, 902, 5)",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }

    sweep(&app, &pool).await;

    let left = theirs(&pool, &ana).await;
    assert!(left.iter().all(|(_, n)| *n == 0), "{left:?}");
    // A profile deleted alone: its account goes on, with what is its own.
    for (rows, n) in theirs(&pool, &cyd).await {
        assert_eq!(n == 0, !rows.contains("account_id = $2"), "{rows}: {n}");
    }
    assert_eq!(words(&pool, &ana).await, neutral());
    assert_eq!(words(&pool, &cyd).await, neutral());
    assert_eq!((theirs(&pool, &dee).await, words(&pool, &dee).await), dees);
    let accounts: Vec<(String, bool)> = sqlx::query_as(
        "SELECT email::text, password_hash IS NULL FROM accounts WHERE status = 'deleted' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(accounts.len(), 2);
    for (email, no_password) in accounts {
        assert!(
            email.ends_with("@deleted.invalid") && no_password,
            "{email}"
        );
    }
    let rest: (i64, i64, i64, String) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM recovery_codes),
                (SELECT count(*) FROM agent_threads WHERE id = 6),
                (SELECT count(*) FROM sessions WHERE account_id = $1 AND revoked_at IS NULL),
                (SELECT handle::text FROM profiles WHERE kind = 'group')",
    )
    .bind(ana.account_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rest, (0, 0, 0, "sailing".into()));

    // Nothing is told of them again.
    let told = app
        .published::<una_identity::events::ProfileDeleted>()
        .await
        .len();
    sweep(&app, &pool).await;
    let again = app
        .published::<una_identity::events::ProfileDeleted>()
        .await
        .len();
    assert_eq!((told, again), (2, 2));
}
