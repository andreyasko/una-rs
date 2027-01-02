//! Each agent acts under a service account of its own: what one keeps to
//! itself another can't reach, and what one uses up another still has.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_core::Id;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_agents::AgentsModule),
        ],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss)
}

/// An agent, and the session its tools act with.
struct Agent {
    id: String,
    profile: Id,
    auth: Auth,
}

async fn provider(app: &TestApp, boss: &Member) -> Value {
    let made = app
        .post(
            "/api/v1/admin/agents/providers",
            &boss.auth,
            json!({ "name": "Claude", "kind": "anthropic", "model": "claude-test" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    made.body["id"].clone()
}

async fn agent(app: &TestApp, boss: &Member, provider: &Value, name: &str) -> Agent {
    let made = app
        .post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({ "name": name, "provider_id": provider, "active": true }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["id"].as_str().unwrap().to_owned();
    let (profile, sealed): (i64, Vec<u8>) =
        sqlx::query_as("SELECT profile_id, session_token FROM agents WHERE id = $1")
            .bind(id.parse::<i64>().unwrap())
            .fetch_one(app.state().db().rw())
            .await
            .unwrap();
    let token = una_identity::open_secret(app.state(), &sealed).unwrap();
    Agent {
        id,
        profile: Id::from_raw(profile),
        auth: Auth::Bearer(String::from_utf8(token).unwrap()),
    }
}

/// Writes a feed post with `audience`, which its author can open; its path.
async fn post(app: &TestApp, author: &Agent, audience: &str) -> String {
    let made = app
        .post(
            "/api/v1/feed-posts",
            &author.auth,
            json!({ "body_html": "<p>Some words</p>", "audience": audience }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let path = format!(
        "/api/v1/feed-posts/{}",
        made.body["object"]["id"].as_str().unwrap()
    );
    assert_eq!(app.get(&path, &author.auth).await.status, StatusCode::OK);
    path
}

/// `other` can't open, edit or delete what `author` keeps to itself, nor
/// edit or delete what it shows everyone; `author` still can.
async fn assert_apart(app: &TestApp, author: &Agent, other: &Agent) {
    let private = post(app, author, "private").await;
    let public = post(app, author, "public").await;
    let edit = json!({ "body_html": "<p>Edited</p>" });

    let read = app.get(&private, &other.auth).await.status;
    let edited = app.patch(&private, &other.auth, edit.clone()).await.status;
    let deleted = app.delete(&private, &other.auth).await.status;
    assert_eq!(
        [read, edited, deleted],
        [StatusCode::NOT_FOUND; 3],
        "another agent's private post"
    );
    let read = app.get(&public, &other.auth).await.status;
    let edited = app.patch(&public, &other.auth, edit.clone()).await.status;
    let deleted = app.delete(&public, &other.auth).await.status;
    assert_eq!(
        [read, edited, deleted],
        [StatusCode::OK, StatusCode::NOT_FOUND, StatusCode::FORBIDDEN],
        "another agent's public post"
    );

    assert_eq!(
        app.patch(&private, &author.auth, edit).await.status,
        StatusCode::OK
    );
    for post in [private, public] {
        assert_eq!(
            app.delete(&post, &author.auth).await.status,
            StatusCode::NO_CONTENT
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_agent_cant_reach_what_another_keeps_to_itself(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let provider = provider(&app, &boss).await;
    let one = agent(&app, &boss, &provider, "One").await;
    let two = agent(&app, &boss, &provider, "Two").await;
    assert_apart(&app, &one, &two).await;
    assert_apart(&app, &two, &one).await;
}

/// Members may write `count` feed posts an hour.
async fn allow_posts(app: &TestApp, count: u32) {
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "member",
            una_timeline::permissions::POST,
            Some(una_acl::Grant {
                allowed: true,
                quota: Some(una_kernel::Quota {
                    count,
                    period_secs: 3_600,
                }),
            }),
        )
        .await
        .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_agents_posts_leave_anothers_quota_alone(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let provider = provider(&app, &boss).await;
    let one = agent(&app, &boss, &provider, "One").await;
    let two = agent(&app, &boss, &provider, "Two").await;
    allow_posts(&app, 1).await;
    post(&app, &one, "public").await;
    let again = app
        .post(
            "/api/v1/feed-posts",
            &one.auth,
            json!({ "body_html": "<p>One more</p>" }),
        )
        .await;
    assert_eq!(again.status, StatusCode::TOO_MANY_REQUESTS);
    post(&app, &two, "public").await;
}

/// The account a profile is under: its id, address and status, and how
/// many profiles it has.
async fn account_of(pool: &PgPool, profile: Id) -> (i64, String, String, i64) {
    sqlx::query_as(
        "SELECT a.id, a.email::text, a.status::text,
                (SELECT count(*) FROM profiles o WHERE o.account_id = a.id)
         FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1",
    )
    .bind(profile.get())
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn status_of(pool: &PgPool, account: i64) -> (String, String, bool) {
    sqlx::query_as(
        "SELECT status::text, email::text, erased_at IS NOT NULL FROM accounts WHERE id = $1",
    )
    .bind(account)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn name_of(app: &TestApp, profile: Id) -> Value {
    app.get(&format!("/api/v1/profiles/{profile}"), &Auth::None)
        .await
        .body["display_name"]
        .clone()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_agents_account_is_renamed_and_closed_with_it(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let provider = provider(&app, &boss).await;
    let one = agent(&app, &boss, &provider, "One").await;
    let two = agent(&app, &boss, &provider, "Two").await;
    let (account, email, status, profiles) = account_of(&pool, one.profile).await;
    assert_eq!(email, format!("service-{account}@una.invalid"));
    assert_eq!((status.as_str(), profiles), ("active", 1));

    let path = format!("/api/v1/admin/agents/{}", one.id);
    let renamed = app
        .patch(&path, &boss.auth, json!({ "name": "First" }))
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(name_of(&app, one.profile).await, "First");
    assert_eq!(name_of(&app, two.profile).await, "Two");

    let kept = post(&app, &two, "public").await;
    assert_eq!(
        app.delete(&path, &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let me = app.get("/api/v1/me", &one.auth).await.status;
    assert_eq!(me, StatusCode::UNAUTHORIZED, "its session is over");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM profiles WHERE account_id = $1")
        .bind(account)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let (status, email, erased) = status_of(&pool, account).await;
    assert_eq!((status.as_str(), erased), ("deleted", true));
    assert_eq!(email, format!("deleted-{account}@deleted.invalid"));
    app.kernel.run_pending().await.unwrap();
    // The other goes on.
    assert_eq!(app.get(&kept, &two.auth).await.status, StatusCode::OK);
    post(&app, &two, "private").await;
}

const SPLIT: &str =
    include_str!("../../../migrations/20261230000162_identity_service_accounts.sql");

/// Puts `agents` under one account, as releases before the migration did;
/// its id.
async fn share_an_account(app: &TestApp, agents: &[&Agent]) -> i64 {
    let profiles: Vec<i64> = agents.iter().map(|a| a.profile.get()).collect();
    let shared = app.state().new_id().unwrap().get();
    let mut tx = app.state().db().rw().begin().await.unwrap();
    let own: Vec<i64> = sqlx::query_scalar("SELECT account_id FROM profiles WHERE id = ANY($1)")
        .bind(&profiles)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO accounts (id, email, email_verified_at, locale)
         VALUES ($1, 'services@una.invalid', now(), 'ru')",
    )
    .bind(shared)
    .execute(&mut *tx)
    .await
    .unwrap();
    for table in ["profiles", "sessions", "media"] {
        let sql = format!("UPDATE {table} SET account_id = $1 WHERE account_id = ANY($2)");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(shared)
            .bind(&own)
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM accounts WHERE id = ANY($1)")
        .bind(&own)
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    shared
}

/// Every `table.column` that refers to `account` by a foreign key.
async fn refer_to(pool: &PgPool, account: i64) -> Vec<String> {
    let columns: Vec<(String, String)> = sqlx::query_as(
        "SELECT t.relname::text, a.attname::text
         FROM pg_constraint c
         JOIN pg_class t ON t.oid = c.conrelid
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
         WHERE c.contype = 'f' AND c.confrelid = 'accounts'::regclass
         ORDER BY 1, 2",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert!(columns.len() > 30, "{columns:?}");
    let mut found = Vec::new();
    for (table, column) in columns {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM {table} WHERE {column} = $1)");
        let refers: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
            .bind(account)
            .fetch_one(pool)
            .await
            .unwrap();
        if refers {
            found.push(format!("{table}.{column}"));
        }
    }
    found
}

/// Agents made before each had an account of its own: the migration gives
/// them one, with their files, their sessions and what they were granted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn agents_under_one_account_are_moved_to_their_own(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let provider = provider(&app, &boss).await;
    let one = agent(&app, &boss, &provider, "One").await;
    let two = agent(&app, &boss, &provider, "Two").await;
    let shared = share_an_account(&app, &[&one, &two]).await;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "INSERT INTO account_roles (account_id, role, expires_at)
         VALUES ({shared}, 'premium', '2036-12-01T00:00:00Z');
         INSERT INTO account_studio_roles (account_id, role) VALUES ({shared}, 'operator');
         INSERT INTO profile_roles (profile_id, account_id, role) VALUES ({one}, {shared}, 'moderator');
         INSERT INTO media (id, account_id, owner_id, kind, mime, size, storage_key, state)
         VALUES (1, {shared}, {one}, 'image', 'image/jpeg', 700, 'one', 'ready'),
                (2, {shared}, {two}, 'image', 'image/jpeg', 30, 'two', 'ready'),
                (3, {shared}, {two}, 'image', 'image/jpeg', 5, 'three', 'ready');
         INSERT INTO profiles (id, account_id, kind, display_name) VALUES (4, {shared}, 'group', 'Club');
         INSERT INTO sessions (id, account_id, token_hash, kind, expires_at)
         VALUES (5, {shared}, 'x', 'native', now() + interval '1 day');",
        one = one.profile,
        two = two.profile,
    )))
    .execute(&pool)
    .await
    .unwrap();
    let mine = post(&app, &one, "private").await;
    assert_eq!(
        app.get(&mine, &two.auth).await.status,
        StatusCode::OK,
        "as it was"
    );

    sqlx::raw_sql(SPLIT).execute(&pool).await.unwrap();

    // The sessions they had go on, each as itself, and apart from then on.
    app.sync().await;
    assert_eq!(app.get(&mine, &one.auth).await.status, StatusCode::OK);
    assert_eq!(
        app.get(&mine, &two.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_apart(&app, &one, &two).await;

    for (agent, bytes, files) in [(&one, 700, 1), (&two, 35, 2)] {
        let (account, email, status, profiles) = account_of(&pool, agent.profile).await;
        assert_eq!(email, format!("service-{account}@una.invalid"));
        assert_eq!((status.as_str(), profiles), ("active", 1));
        let held: (String, String, String, i64, i32, bool) = sqlx::query_as(
            "SELECT a.locale,
                    (SELECT string_agg(role || ' ' || extract(year FROM expires_at), ',') FROM account_roles
                     WHERE account_id = a.id),
                    (SELECT string_agg(role, ',') FROM account_studio_roles WHERE account_id = a.id),
                    s.bytes, s.files, a.created_at = p.created_at
             FROM accounts a JOIN account_storage s ON s.account_id = a.id
             JOIN profiles p ON p.account_id = a.id
             WHERE a.id = $1",
        )
        .bind(account)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(
            held,
            (
                "ru".into(),
                "premium 2036".into(),
                "operator".into(),
                bytes,
                files,
                true
            )
        );
    }
    let moderator: Vec<(i64, i64)> =
        sqlx::query_as("SELECT profile_id, account_id FROM profile_roles WHERE role = 'moderator'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        moderator,
        [(one.profile.get(), account_of(&pool, one.profile).await.0)]
    );

    // The shared account is closed. The group it made outlives it, as any
    // group does; the rest is what erasing an account removes or leaves.
    let (status, email, _) = status_of(&pool, shared).await;
    assert_eq!(
        (status, email),
        (
            "deleted".into(),
            format!("deleted-{shared}@deleted.invalid")
        )
    );
    assert_eq!(
        refer_to(&pool, shared).await,
        [
            "account_roles.account_id",
            "account_storage.account_id",
            "account_studio_roles.account_id",
            "permission_usage.account_id",
            "profiles.account_id",
            "sessions.account_id",
        ]
    );
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sessions WHERE account_id = $1 AND revoked_at IS NULL",
    )
    .bind(shared)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(open, 0);

    // Run again, it moves nobody.
    let before = (
        account_of(&pool, one.profile).await,
        account_of(&pool, two.profile).await,
    );
    sqlx::raw_sql(SPLIT).execute(&pool).await.unwrap();
    let after = (
        account_of(&pool, one.profile).await,
        account_of(&pool, two.profile).await,
    );
    assert_eq!(after, before);
}

/// A server of the release before, still running during the upgrade, puts
/// the agents it makes under one account again: they are renamed and
/// deleted here one by one, and the migration's statement moves them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn agents_an_older_server_makes_meanwhile_are_handled(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let provider = provider(&app, &boss).await;
    let one = agent(&app, &boss, &provider, "One").await;
    let two = agent(&app, &boss, &provider, "Two").await;
    let three = agent(&app, &boss, &provider, "Three").await;
    let shared = share_an_account(&app, &[&one, &two, &three]).await;

    let path = |agent: &Agent| format!("/api/v1/admin/agents/{}", agent.id);
    app.patch(&path(&one), &boss.auth, json!({ "name": "First" }))
        .await;
    assert_eq!(name_of(&app, one.profile).await, "First");
    assert_eq!(
        app.delete(&path(&one), &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(status_of(&pool, shared).await.0, "active", "two are left");
    post(&app, &two, "private").await;

    sqlx::raw_sql(SPLIT).execute(&pool).await.unwrap();
    app.sync().await;
    assert_apart(&app, &two, &three).await;
    assert_eq!(account_of(&pool, two.profile).await.3, 1);
    assert_eq!(status_of(&pool, shared).await.0, "deleted");
}
