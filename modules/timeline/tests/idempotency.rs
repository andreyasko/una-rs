//! `Idempotency-Key` records belong to the account and are kept a week
//! (`una_kernel::idempotency`): a write sent again from another session of
//! the same account, one signed in since included, gets the first answer
//! back and runs once; another account's same key is a key of its own;
//! sent acting as another profile it is refused; a week later, or after the
//! prune, the key is forgotten; a record left pending by a server that died
//! answers `409` until it is old enough to be taken over.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{HeaderMap, Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, Reply, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await
}

fn once() -> Value {
    json!({ "body_html": "<p>Once</p>" })
}

/// Posts `body` with `key` as `auth`.
async fn post(app: &TestApp, auth: &Auth, body: Value, key: &str) -> (Reply, HeaderMap) {
    app.call_with(
        Method::POST,
        "/api/v1/feed-posts",
        auth,
        Some(body),
        &[("idempotency-key", key)],
    )
    .await
}

fn replayed(headers: &HeaderMap) -> bool {
    headers
        .get("idempotent-replayed")
        .is_some_and(|v| v == "true")
}

/// A new session of the member's account, as signing in again makes.
async fn sign_in_again(app: &TestApp, name: &str) -> Auth {
    let reply = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": format!("{name}@example.com"), "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned())
}

/// How many posts the profile's timeline shows.
async fn posts(app: &TestApp, member: &Member) -> usize {
    let own = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", member.profile_id),
            &member.auth,
        )
        .await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.body);
    own.body["items"].as_array().unwrap().len()
}

async fn kept(app: &TestApp) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM idempotency_keys")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

/// Makes every record of `key` `age` older, as time passing would.
async fn age(app: &TestApp, key: &str, age: &str) {
    sqlx::query(
        "UPDATE idempotency_keys SET created_at = created_at - $2::interval WHERE key = $1",
    )
    .bind(key)
    .bind(age)
    .execute(app.state().db().rw())
    .await
    .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_key_replays_across_sessions_of_one_account(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (first, headers) = post(&app, &ana.auth, once(), "k-1").await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    assert!(!replayed(&headers));

    // Another device of hers, signed in meanwhile, sends it again: the
    // first answer, and no second post.
    let other_device = sign_in_again(&app, "ana").await;
    let (again, headers) = post(&app, &other_device, once(), "k-1").await;
    assert_eq!(again.status, StatusCode::CREATED, "{}", again.body);
    assert!(replayed(&headers));
    assert_eq!(again.body["id"], first.body["id"]);

    // The session that sent it ends, and she signs in anew, days later:
    // still the first answer.
    let out = app.post("/api/v1/auth/logout", &ana.auth, json!({})).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT, "{}", out.body);
    let ana_first = ana.auth.clone();
    age(&app, "k-1", "6 days 23 hours").await;
    let next_day = sign_in_again(&app, "ana").await;
    let (later, headers) = post(&app, &next_day, once(), "k-1").await;
    assert_eq!(later.status, StatusCode::CREATED, "{}", later.body);
    assert!(replayed(&headers));
    assert_eq!(later.body["id"], first.body["id"]);

    let ana = Member {
        auth: next_day.clone(),
        ..ana
    };
    assert_eq!(posts(&app, &ana).await, 1);
    assert_eq!(kept(&app).await, 1, "one record for the account");

    // Another body under the key is still a mistake, from any session.
    let (reused, _) = post(
        &app,
        &next_day,
        json!({ "body_html": "<p>Other</p>" }),
        "k-1",
    )
    .await;
    assert_eq!(reused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reused.body["code"], "idempotency_key_reused");

    // A session that ended gets nothing back, as before.
    let (ended, headers) = post(&app, &ana_first, once(), "k-1").await;
    assert_eq!(ended.status, StatusCode::UNAUTHORIZED);
    assert!(!replayed(&headers));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn another_account_never_sees_or_reuses_a_key(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let (hers, _) = post(&app, &ana.auth, once(), "shared").await;
    assert_eq!(hers.status, StatusCode::CREATED, "{}", hers.body);

    // Bob's same key, same body: his own write, run, not her answer.
    let (his, headers) = post(&app, &bob.auth, once(), "shared").await;
    assert_eq!(his.status, StatusCode::CREATED, "{}", his.body);
    assert!(!replayed(&headers));
    assert_ne!(his.body["id"], hers.body["id"]);
    // Another body from him isn't "reused" either: her record isn't his.
    let (other, headers) = post(
        &app,
        &bob.auth,
        json!({ "body_html": "<p>His</p>" }),
        "mine",
    )
    .await;
    assert_eq!(other.status, StatusCode::CREATED, "{}", other.body);
    assert!(!replayed(&headers));
    assert_eq!(posts(&app, &bob).await, 2);

    // Both records stand, each answering its own account.
    let (again, headers) = post(&app, &ana.auth, once(), "shared").await;
    assert!(replayed(&headers));
    assert_eq!(again.body["id"], hers.body["id"]);
    let (again, headers) = post(&app, &bob.auth, once(), "shared").await;
    assert!(replayed(&headers));
    assert_eq!(again.body["id"], his.body["id"]);
    assert_eq!(posts(&app, &ana).await, 1);
    assert_eq!(kept(&app).await, 3);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_key_sent_as_another_profile_is_refused(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (first, _) = post(&app, &ana.auth, once(), "k-p").await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);

    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana Co", "handle": "anaco" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let org = made.body["id"].clone();
    let act_as = |profile: Value, auth: Auth| {
        let app = &app;
        async move {
            let switched = app
                .put(
                    "/api/v1/me/active-profile",
                    &auth,
                    json!({ "profile_id": profile }),
                )
                .await;
            assert_eq!(switched.status, StatusCode::NO_CONTENT, "{}", switched.body);
        }
    };

    // Another session of hers, acting as the organization: refused, and
    // nothing posted as it.
    let device = sign_in_again(&app, "ana").await;
    act_as(org.clone(), device.clone()).await;
    let (refused, headers) = post(&app, &device, once(), "k-p").await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.body["code"], "idempotency_key_other_profile");
    assert!(!replayed(&headers));
    // The same session that sent it, switched: refused too.
    act_as(org.clone(), ana.auth.clone()).await;
    let (refused, _) = post(&app, &ana.auth, once(), "k-p").await;
    assert_eq!(refused.body["code"], "idempotency_key_other_profile");
    let as_org = app
        .get(
            &format!("/api/v1/profiles/{}/timeline", org.as_str().unwrap()),
            &ana.auth,
        )
        .await;
    assert_eq!(as_org.body["items"].as_array().unwrap().len(), 0);

    // Back as herself, it is her answer again.
    act_as(json!(ana.profile_id), device.clone()).await;
    let (back, headers) = post(&app, &device, once(), "k-p").await;
    assert_eq!(back.status, StatusCode::CREATED);
    assert!(replayed(&headers));
    assert_eq!(back.body["id"], first.body["id"]);

    // A key first sent as the organization is the organization's.
    act_as(org.clone(), device.clone()).await;
    let (theirs, _) = post(&app, &device, once(), "k-org").await;
    assert_eq!(theirs.status, StatusCode::CREATED, "{}", theirs.body);
    act_as(json!(ana.profile_id), device.clone()).await;
    let (refused, _) = post(&app, &device, once(), "k-org").await;
    assert_eq!(refused.body["code"], "idempotency_key_other_profile");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_key_is_forgotten_after_a_week(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (first, _) = post(&app, &ana.auth, once(), "k-w").await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);

    // Just under a week: the first answer.
    age(&app, "k-w", "6 days 23 hours 59 minutes").await;
    let (kept_answer, headers) = post(&app, &ana.auth, once(), "k-w").await;
    assert!(replayed(&headers));
    assert_eq!(kept_answer.body["id"], first.body["id"]);

    // Past it, though the prune hasn't run: the key is this request's, which
    // runs, and is what the key answers from then on.
    age(&app, "k-w", "2 minutes").await;
    let (fresh, headers) = post(&app, &ana.auth, once(), "k-w").await;
    assert_eq!(fresh.status, StatusCode::CREATED, "{}", fresh.body);
    assert!(!replayed(&headers));
    assert_ne!(fresh.body["id"], first.body["id"]);
    let (again, headers) = post(&app, &ana.auth, once(), "k-w").await;
    assert!(replayed(&headers));
    assert_eq!(again.body["id"], fresh.body["id"]);
    assert_eq!(posts(&app, &ana).await, 2);
    assert_eq!(kept(&app).await, 1);

    // A week old and sent with another body: forgotten too, not "reused".
    age(&app, "k-w", "7 days 1 minute").await;
    let (other, headers) = post(&app, &ana.auth, json!({ "body_html": "<p>New</p>" }), "k-w").await;
    assert_eq!(other.status, StatusCode::CREATED, "{}", other.body);
    assert!(!replayed(&headers));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_prune_takes_keys_older_than_a_week(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for key in ["old-1", "old-2", "young"] {
        let (reply, _) = post(&app, &ana.auth, once(), key).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    }
    age(&app, "old-1", "7 days 1 hour").await;
    age(&app, "old-2", "30 days").await;
    age(&app, "young", "6 days").await;
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload) VALUES (1, 'kernel.prune_idempotency_keys', 'null')",
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
    // Every job runs twice here: the second run finds nothing left to do.
    app.kernel.run_pending().await.unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT key FROM idempotency_keys")
        .fetch_all(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(left, ["young"]);
    let (young, headers) = post(&app, &ana.auth, once(), "young").await;
    assert_eq!(young.status, StatusCode::CREATED);
    assert!(replayed(&headers));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_record_left_pending_by_a_crash_is_taken_over_once_abandoned(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (first, _) = post(&app, &ana.auth, once(), "k-c").await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    // The server died after claiming the key, before storing an answer.
    sqlx::query(
        "UPDATE idempotency_keys SET status = NULL, headers = NULL, body = NULL WHERE key = 'k-c'",
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();

    // Sent again from another session meanwhile: still running, come back.
    let device = sign_in_again(&app, "ana").await;
    let (busy, headers) = post(&app, &device, once(), "k-c").await;
    assert_eq!(busy.status, StatusCode::CONFLICT, "{}", busy.body);
    assert_eq!(busy.body["code"], "idempotency_in_progress");
    assert_eq!(headers.get("retry-after").unwrap(), "1");
    // Another body or profile is told so even while it runs.
    let (reused, _) = post(&app, &device, json!({ "body_html": "<p>x</p>" }), "k-c").await;
    assert_eq!(reused.body["code"], "idempotency_key_reused");

    // Past twice the request timeout (a minute at least) it is taken to have
    // died, and the next try runs: the one way a key's write runs twice.
    age(&app, "k-c", "50 seconds").await;
    let (still, _) = post(&app, &device, once(), "k-c").await;
    assert_eq!(still.status, StatusCode::CONFLICT);
    age(&app, "k-c", "11 seconds").await;
    let (taken, headers) = post(&app, &device, once(), "k-c").await;
    assert_eq!(taken.status, StatusCode::CREATED, "{}", taken.body);
    assert!(!replayed(&headers));
    // Its answer is the key's now, for every session of hers.
    let (again, headers) = post(&app, &ana.auth, once(), "k-c").await;
    assert!(replayed(&headers));
    assert_eq!(again.body["id"], taken.body["id"]);
    assert_eq!(kept(&app).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_the_account_forgets_its_keys(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    for (who, key) in [(&ana, "a-1"), (&ana, "a-2"), (&bob, "b-1")] {
        let (reply, _) = post(&app, &who.auth, once(), key).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    }
    app.confirm(&ana).await;
    let gone = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "delete_content": false }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let left: Vec<String> = sqlx::query_scalar("SELECT key FROM idempotency_keys ORDER BY key")
        .fetch_all(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(left, ["b-1"]);

    // Marked deleted by another path (the importer, SQL): the same.
    sqlx::query("UPDATE accounts SET status = 'deleted' WHERE id = $1")
        .bind(bob.account_id.get())
        .execute(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(kept(&app).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_upgrade_moves_a_sessions_records_to_its_account(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (first, _) = post(&app, &ana.auth, once(), "k-u").await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    let Auth::Bearer(token) = &ana.auth else {
        unreachable!()
    };
    // As the last release kept it: by the SHA-256 of the session's token,
    // with no profile; and the same key in another session of hers, older.
    let other = sign_in_again(&app, "ana").await;
    let Auth::Bearer(other_token) = &other else {
        unreachable!()
    };
    let db = app.state().db().rw();
    sqlx::query(
        "UPDATE idempotency_keys SET scope = sha256(convert_to($1, 'UTF8')), profile_id = NULL",
    )
    .bind(token)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO idempotency_keys (scope, key, fingerprint, status, body, created_at)
         VALUES (sha256(convert_to($1, 'UTF8')), 'k-u', '\\x00', 201, '{}', now() - interval '1 hour'),
                (sha256('gone'::bytea), 'k-u', '\\x00', 201, '{}', now())",
    )
    .bind(other_token)
    .execute(db)
    .await
    .unwrap();

    let migration =
        include_str!("../../../migrations/20261201000150_kernel_idempotency_per_account.sql");
    let moving = &migration[migration.find("WITH owned").unwrap()..];
    sqlx::raw_sql(moving).execute(db).await.unwrap();

    // The newer of hers stays, now the account's, acting as her profile; a
    // gone session's stays as it was, for the prune.
    let rows: Vec<(Vec<u8>, Option<i64>)> =
        sqlx::query_as("SELECT scope, profile_id FROM idempotency_keys ORDER BY length(scope)")
            .fetch_all(db)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].0, ana.account_id.get().to_be_bytes());
    assert_eq!(rows[0].1, Some(ana.profile_id.get()));
    assert_eq!(rows[1].0.len(), 32);
    let (again, headers) = post(&app, &other, once(), "k-u").await;
    assert!(replayed(&headers), "{}", again.body);
    assert_eq!(again.body["id"], first.body["id"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_retried_switch_or_deletion_of_the_acting_profile_is_answered_once(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana Co", "handle": "anaco" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let org = made.body["id"].as_str().unwrap().to_owned();
    let switch = |profile: Value, key: &'static str| {
        let app = &app;
        let auth = ana.auth.clone();
        async move {
            app.call_with(
                Method::PUT,
                "/api/v1/me/active-profile",
                &auth,
                Some(json!({ "profile_id": profile })),
                &[("idempotency-key", key)],
            )
            .await
        }
    };

    // The switch's answer was lost; sent again, the session acts as the
    // organization already: the first answer, not "another profile".
    let (first, headers) = switch(json!(org), "switch").await;
    assert_eq!(first.status, StatusCode::NO_CONTENT, "{}", first.body);
    assert!(!replayed(&headers));
    let (again, headers) = switch(json!(org), "switch").await;
    assert_eq!(again.status, StatusCode::NO_CONTENT, "{}", again.body);
    assert!(replayed(&headers));

    // Deleting the profile it acts as moves the session to her person; the
    // deletion sent again from it is answered as the first time.
    app.confirm(&ana).await;
    let path = format!("/api/v1/profiles/{org}");
    let delete = || {
        app.call_with(
            Method::DELETE,
            &path,
            &ana.auth,
            None,
            &[("idempotency-key", "delete")],
        )
    };
    let (gone, headers) = delete().await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    assert!(!replayed(&headers));
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["active_profile_id"], json!(ana.profile_id));
    let (again, headers) = delete().await;
    assert_eq!(again.status, StatusCode::NO_CONTENT, "{}", again.body);
    assert!(replayed(&headers));
}
