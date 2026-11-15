//! An event's writes answer with what they wrote while the replica
//! `database.read_url` names is behind the primary, and check and build on
//! what the primary has, not what the replica still shows.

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
    event_for(app, who, "public").await
}

async fn event_for(app: &TestApp, who: &Member, audience: &str) -> String {
    let starts = app.clock.now() + Duration::hours(24);
    let created = app
        .post(
            "/api/v1/events",
            &who.auth,
            json!({
                "title": "Meetup",
                "starts_at": starts,
                "timezone": "Europe/Berlin",
                "audience": audience,
            }),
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_edits_while_the_replica_is_behind_keep_both(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let ana = app.member("ana").await;
    let uri = event(&app, &ana).await;

    replica.hold().await;
    let first = app
        .patch(&uri, &ana.auth, json!({ "title": "Rust meetup" }))
        .await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    // The fields this edit leaves out are the event as the first edit left
    // it, not as the replica still has it.
    let second = app
        .patch(&uri, &ana.auth, json!({ "location": "Town hall" }))
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["title"], "Rust meetup");

    replica.catch_up().await;
    let opened = app.get(&uri, &ana.auth).await;
    assert_eq!(opened.body["title"], "Rust meetup");
    assert_eq!(opened.body["location"], "Town hall");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_friendship_ended_on_the_primary_stops_rsvps_while_the_replica_is_behind(pool: PgPool) {
    let (app, replica) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for (from, to) in [(&ana, &bob), (&bob, &ana)] {
        let asked = app
            .post(
                &format!("/api/v1/profiles/{}/friend", to.profile_id),
                &from.auth,
                json!({}),
            )
            .await;
        assert!(asked.status.is_success(), "{}", asked.body);
    }
    let uri = event_for(&app, &ana, "friends").await;
    let answers = format!("{uri}/rsvp");
    let rsvp = |status: &str| app.put(&answers, &bob.auth, json!({ "status": status }));
    assert_eq!(rsvp("maybe").await.status, StatusCode::OK);

    replica.hold().await;
    let ended = app
        .delete(
            &format!("/api/v1/profiles/{}/friend", bob.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(ended.status, StatusCode::NO_CONTENT, "{}", ended.body);
    // The replica still has them as friends; the primary, which the write
    // checks, doesn't.
    let refused = rsvp("going").await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
}
