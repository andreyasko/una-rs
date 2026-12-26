//! Taking an answer back needs no access to the event: someone who can't
//! see it any more still leaves it, and learns nothing else of it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use chrono::Duration;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Clock;
use una_events::events::AttendanceChanged;
use una_testkit::{Auth, Member, TestApp};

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
            Arc::new(una_search::SearchModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_events::EventsModule),
        ],
    )
    .await
}

/// The path of an event a day ahead, with `more` of its fields.
async fn event(app: &TestApp, who: &Member, more: Value) -> String {
    let mut body = json!({
        "title": "Meetup", "timezone": "Europe/Berlin",
        "starts_at": app.clock.now() + Duration::hours(24),
    });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    let created = app.post("/api/v1/events", &who.auth, body).await;
    created.assert_status(StatusCode::CREATED);
    format!("/api/v1/events/{}", created.body["id"].as_str().unwrap())
}

async fn going(app: &TestApp, event: &str, who: &Member) {
    app.put(
        &format!("{event}/rsvp"),
        &who.auth,
        json!({ "status": "going" }),
    )
    .await
    .assert_ok();
}

async fn withdrawals(app: &TestApp) -> usize {
    app.published::<AttendanceChanged>()
        .await
        .iter()
        .filter(|e| e.status.is_none())
        .count()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_who_left_the_group_can_still_withdraw(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Club", "visibility": "closed", "join_policy": "open" }),
        )
        .await;
    group.assert_status(StatusCode::CREATED);
    let group = group.body["id"].as_str().unwrap();
    let membership = format!("/api/v1/groups/{group}/membership");
    for who in [&bob, &cyd] {
        app.post(&membership, &who.auth, json!({}))
            .await
            .assert_ok();
    }
    let event = event(&app, &ana, json!({ "context_id": group, "capacity": 1 })).await;
    going(&app, &event, &bob).await;
    app.delete(&membership, &bob.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.get(&event, &bob.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);

    let rsvp = format!("{event}/rsvp");
    // Twice: the second finds nothing to take back, and says so to no one.
    for _ in 0..2 {
        app.delete(&rsvp, &bob.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
    assert_eq!(withdrawals(&app).await, 1);
    let seen = app.get(&event, &ana.auth).await;
    assert_eq!(seen.body["going_count"], 0, "{}", seen.body);
    // The place is free again; answering still takes access.
    app.put(&rsvp, &bob.auth, json!({ "status": "going" }))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    going(&app, &event, &cyd).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn withdrawing_tells_nothing_about_an_event(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &cyd.auth,
        json!({}),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    let hidden = event(&app, &ana, json!({ "audience": "followers" })).await;
    going(&app, &hidden, &cyd).await;
    app.get(&hidden, &bob.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);

    let unknown = "/api/v1/events/123";
    let mut answers = Vec::new();
    for event in [hidden.as_str(), unknown] {
        let reply = app.delete(&format!("{event}/rsvp"), &bob.auth).await;
        answers.push((reply.status, reply.body.clone()));
        app.delete(&format!("{event}/rsvp"), &Auth::None)
            .await
            .assert_status(StatusCode::UNAUTHORIZED);
    }
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0].0, StatusCode::NO_CONTENT);
    // Nor does the API's document say there is a 404.
    let document = app.get("/api/v1/openapi.json", &Auth::None).await;
    let answers = &document.assert_ok()["paths"]["/events/{id}/rsvp"]["delete"]["responses"];
    assert!(answers["204"].is_object(), "{answers}");
    assert!(answers["404"].is_null(), "{answers}");
    // Someone else's answer stays, and no one is told anything.
    let seen = app.get(&hidden, &ana.auth).await;
    assert_eq!(seen.body["going_count"], 1, "{}", seen.body);
    assert_eq!(withdrawals(&app).await, 0);
}
