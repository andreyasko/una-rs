//! What a member sees while the replica `database.read_url` names is
//! behind the primary. These pin the behaviour as it is: reads that go
//! through `Db::ro` don't see a write until the replica has it, including
//! the writer's own. Whether reads after a viewer's own write should go to
//! the primary for a while is an owner's decision (`load/README.md`,
//! "Reading from a replica"); a change to that routing changes these
//! tests on purpose.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, Replica, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Replica) {
    TestApp::with_replica(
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
            Arc::new(una_timeline::TimelineModule),
        ],
        |_| {},
    )
    .await
}

async fn follow(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

/// The activity ids on the first page of `who`'s home feed.
async fn home(app: &TestApp, who: &Auth) -> Vec<Value> {
    let reply = app.get("/api/v1/feeds/home", who).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["id"].clone())
        .collect()
}

/// Inbox rows on the primary, which is where fan-out writes them.
async fn inbox_rows(app: &TestApp, activity: &Value) -> i64 {
    let id: i64 = activity.as_str().unwrap().parse().unwrap();
    sqlx::query_scalar("SELECT count(*) FROM feed_inbox WHERE activity_id = $1")
        .bind(id)
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_feed_post_reaches_homes_when_the_replica_does(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    app.kernel.run_pending().await.unwrap();

    replica.hold().await;
    let posted = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    // The answer is built from the primary, so the author gets the post.
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    let activity = posted.body["id"].clone();
    let object = posted.body["object"]["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();
    // Fan-out has written both inboxes...
    assert_eq!(inbox_rows(&app, &activity).await, 2);
    // ...but homes are read from the replica, which doesn't have them yet:
    // not the follower's, and not the author's own.
    assert!(home(&app, &bob.auth).await.is_empty());
    assert!(home(&app, &ana.auth).await.is_empty());
    // Opening the post checks visibility on the replica too.
    let opened = app
        .get(&format!("/api/v1/feed-posts/{object}"), &ana.auth)
        .await;
    assert_eq!(opened.status, StatusCode::NOT_FOUND, "{}", opened.body);

    replica.catch_up().await;
    assert_eq!(home(&app, &bob.auth).await, vec![activity.clone()]);
    assert_eq!(home(&app, &ana.auth).await, vec![activity.clone()]);
    let opened = app
        .get(&format!("/api/v1/feed-posts/{object}"), &ana.auth)
        .await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_post_written_while_the_replica_is_behind_is_answered_not_found(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let posts = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT id FROM content WHERE kind = 'post' AND author_id = $1",
        )
        .bind(ana.profile_id.get())
        .fetch_all(app.state().db().rw())
        .await
        .unwrap()
    };
    let write = || async {
        app.call_with(
            Method::POST,
            "/api/v1/posts",
            &ana.auth,
            Some(json!({ "title": "A post", "body_html": "<p>long</p>" })),
            &[("idempotency-key", "first-post")],
        )
        .await
    };

    replica.hold().await;
    let (created, _) = write().await;
    // The post is committed, but the answer reads it back through the
    // replica's visibility check, which can't find it yet.
    assert_eq!(created.status, StatusCode::NOT_FOUND, "{}", created.body);
    assert_eq!(created.code(), Some("not_found"));
    assert_eq!(posts().await.len(), 1);
    // A retry with the same key gets the stored answer again, and doesn't
    // write a second post.
    let (again, headers) = write().await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    assert_eq!(headers["idempotent-replayed"], "true");
    assert_eq!(posts().await.len(), 1);

    replica.catch_up().await;
    let id = posts().await[0];
    let opened = app.get(&format!("/api/v1/posts/{id}"), &ana.auth).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    // The key still answers what it answered first.
    let (later, _) = write().await;
    assert_eq!(later.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_replica_is_held_on_every_connection(pool: PgPool) {
    // What the tests above rely on: every read through `Db::ro`, on a
    // connection opened before the hold or after it, sees the database as
    // it was held, and none of them may write, as on a standby.
    let (app, replica) = app(&pool).await;
    let db = app.state().db();
    let probe = || async {
        let mut conns = Vec::new();
        // More at once than were idle, so that some are opened now.
        for _ in 0..4 {
            conns.push(db.ro().acquire().await.unwrap());
        }
        let mut seen = Vec::new();
        for conn in &mut conns {
            let n: i64 =
                sqlx::query_scalar("SELECT count(*) FROM settings WHERE key = 'replica_probe'")
                    .fetch_one(&mut **conn)
                    .await
                    .unwrap();
            seen.push(n);
        }
        seen
    };
    assert_eq!(probe().await, [0, 0, 0, 0]);

    replica.hold().await;
    sqlx::query("INSERT INTO settings (key, value) VALUES ('replica_probe', '{}')")
        .execute(db.rw())
        .await
        .unwrap();
    assert_eq!(probe().await, [0, 0, 0, 0]);
    let refused = sqlx::query("DELETE FROM settings WHERE key = 'replica_probe'")
        .execute(db.ro())
        .await
        .unwrap_err();
    assert!(
        refused.to_string().contains("read-only transaction"),
        "{refused}"
    );

    replica.catch_up().await;
    assert_eq!(probe().await, [1, 1, 1, 1]);
}
