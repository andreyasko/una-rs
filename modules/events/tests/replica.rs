//! An event's writes answer with what they wrote while the replica
//! `database.read_url` names is behind the primary.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use chrono::Duration;
use serde_json::json;
use sqlx::PgPool;
use una_core::Clock;
use una_testkit::{Member, Replica, TestApp};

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
            Arc::new(una_search::SearchModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_events::EventsModule),
        ],
        |_| {},
    )
    .await
}

/// An event a day ahead, written before the replica is held.
async fn event(app: &TestApp, who: &Member) -> String {
    let starts = app.clock.now() + Duration::hours(24);
    let created = app
        .post(
            "/api/v1/events",
            &who.auth,
            json!({ "title": "Meetup", "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    format!("/api/v1/events/{}", created.body["id"].as_str().unwrap())
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_event_is_answered_with_itself_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let starts = app.clock.now() + Duration::hours(24);

    replica.hold().await;
    let created = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": "Meetup", "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(created.body["title"], "Meetup");
    assert_eq!(created.body["viewer"]["can_edit"], true);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_answers_with_the_event_as_edited_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let uri = event(&app, &ana).await;

    replica.hold().await;
    let edited = app
        .patch(&uri, &ana.auth, json!({ "title": "Rust meetup" }))
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["title"], "Rust meetup");
    // Reads go to the replica, which doesn't have it yet.
    assert_eq!(app.get(&uri, &ana.auth).await.body["title"], "Meetup");

    replica.catch_up().await;
    assert_eq!(app.get(&uri, &ana.auth).await.body["title"], "Rust meetup");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_rsvp_answers_with_the_answer_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let uri = event(&app, &ana).await;

    replica.hold().await;
    let going = app
        .put(
            &format!("{uri}/rsvp"),
            &bob.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(going.status, StatusCode::OK, "{}", going.body);
    assert_eq!(going.body["viewer"]["rsvp"], "going");
    assert_eq!(going.body["going_count"], 1);
    // The same answer again changes nothing, and still shows it.
    let again = app
        .put(
            &format!("{uri}/rsvp"),
            &bob.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(again.body["viewer"]["rsvp"], "going");
    let opened = app.get(&uri, &bob.auth).await;
    assert_eq!(opened.body["viewer"]["rsvp"], json!(null));

    replica.catch_up().await;
    let opened = app.get(&uri, &bob.auth).await;
    assert_eq!(opened.body["viewer"]["rsvp"], "going");
}
