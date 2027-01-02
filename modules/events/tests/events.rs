#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Clock;
use una_events::EventsSettings;
use una_testkit::{Auth, Member, TestApp, meanwhile};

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

fn at(app: &TestApp, hours: i64) -> DateTime<Utc> {
    app.clock.now() + Duration::hours(hours)
}

/// An event `hours` from now (negative: ago), with nothing else set.
fn simple(app: &TestApp, title: &str, hours: i64) -> Value {
    json!({ "title": title, "starts_at": at(app, hours), "timezone": "Europe/Berlin" })
}

async fn create(app: &TestApp, who: &Member, body: Value) -> String {
    let reply = app.post("/api/v1/events", &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["title"].as_str().unwrap().to_owned())
        .collect()
}

async fn list(app: &TestApp, auth: &Auth, query: &str) -> Vec<String> {
    let reply = app.get(&format!("/api/v1/events?{query}"), auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    titles(&reply.body)
}

fn error_fields(reply: &una_testkit::Reply) -> Vec<String> {
    reply.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn creating_editing_and_deleting(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    let starts = at(&app, 48);
    let created = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({
                "title": "  Rust meetup  ",
                "body_html": "<p onclick=\"x()\">Talks and pizza</p><script>alert(1)</script>",
                "starts_at": starts,
                "ends_at": starts + Duration::hours(3),
                "timezone": "Europe/Berlin",
                "location": " Main hall ",
                "online_url": "https://meet.example.com/rust",
                "capacity": 30,
            }),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let event = &created.body;
    assert_eq!(
        (
            event["title"].as_str(),
            event["summary"].as_str(),
            event["location"].as_str(),
            event["capacity"].as_i64(),
            event["going_count"].as_i64(),
            event["state"].as_str(),
            event["author"]["handle"].as_str(),
        ),
        (
            Some("Rust meetup"),
            Some("Talks and pizza"),
            Some("Main hall"),
            Some(30),
            Some(0),
            Some("published"),
            Some("ana"),
        )
    );
    let html = event["body_html"].as_str().unwrap();
    assert!(!html.contains("script") && !html.contains("onclick"));
    assert_eq!(
        event["viewer"],
        json!({ "rsvp": null, "reaction": null, "favorited": false, "can_react": true,
                "can_comment": true, "can_edit": true, "can_delete": true })
    );
    let id = event["id"].as_str().unwrap();
    let uri = format!("/api/v1/events/{id}");

    // Guests see it, without a viewer block, but can't create.
    let as_guest = app.get(&uri, &Auth::None).await.body;
    assert!(as_guest["viewer"].is_null());
    assert_eq!(as_guest["timezone"], "Europe/Berlin");
    let guest = app
        .post("/api/v1/events", &Auth::None, simple(&app, "Mine", 1))
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    // An empty description is fine; bad fields are refused together.
    create(&app, &bob, simple(&app, "Bare", 5)).await;
    let invalid = app
        .post(
            "/api/v1/events",
            &ana.auth,
            json!({
                "title": "",
                "starts_at": starts,
                "ends_at": starts - Duration::hours(1),
                "timezone": "Europe Berlin",
                "online_url": "http://meet.example.com",
                "capacity": 0,
            }),
        )
        .await;
    assert_eq!(invalid.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        error_fields(&invalid),
        ["title", "ends_at", "timezone", "online_url", "capacity"]
    );
    let codes: Vec<&Value> = invalid.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["code"])
        .collect();
    assert_eq!(codes[2..4], ["invalid_timezone", "https_required"]);

    // Only the author, or staff, edits it.
    let refused = app.patch(&uri, &bob.auth, json!({ "title": "Mine" })).await;
    assert_eq!(refused.code(), Some("permission_denied"));
    let guest_edit = app.patch(&uri, &Auth::None, json!({ "title": "x" })).await;
    assert_eq!(guest_edit.status, StatusCode::UNAUTHORIZED);
    let edited = app
        .patch(
            &uri,
            &ana.auth,
            json!({ "title": "Rust meetup #2", "location": null, "capacity": null, "all_day": true }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(
        (
            edited.body["title"].as_str(),
            edited.body["location"].clone(),
            edited.body["capacity"].clone(),
            edited.body["all_day"].as_bool(),
            edited.body["online_url"].as_str(),
        ),
        (
            Some("Rust meetup #2"),
            Value::Null,
            Value::Null,
            Some(true),
            Some("https://meet.example.com/rust")
        )
    );
    let backwards = app
        .patch(
            &uri,
            &ana.auth,
            json!({ "starts_at": starts + Duration::hours(10) }),
        )
        .await;
    assert_eq!(
        backwards.body["errors"][0]["code"], "ends_before_start",
        "the end it has is checked against the new start"
    );
    let staff = app
        .patch(&uri, &boss.auth, json!({ "summary": "Fixed" }))
        .await;
    assert_eq!(staff.body["summary"], "Fixed");
    let draft = app
        .patch(&uri, &ana.auth, json!({ "status": "draft" }))
        .await;
    assert_eq!(
        (draft.status, draft.code()),
        (StatusCode::CONFLICT, Some("already_published"))
    );

    // Only the author, or staff, deletes it.
    assert_eq!(
        app.delete(&uri, &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&uri, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(list(&app, &Auth::None, "").await, ["Bare"]);
}

/// A time zone is one the world's database of them has, under any of its
/// names; an event that has another from before can still be edited.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_time_zone_is_a_real_one(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = create(&app, &ana, simple(&app, "Fair", 5)).await;
    let uri = format!("/api/v1/events/{id}");
    for zone in ["Mars/Phobos", "posixrules", "Factory", "Europe"] {
        let mut new = simple(&app, "Fair", 5);
        new["timezone"] = json!(zone);
        let refused = [
            app.post("/api/v1/events", &ana.auth, new).await,
            app.patch(&uri, &ana.auth, json!({ "timezone": zone }))
                .await,
        ];
        for reply in refused {
            assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{zone}");
            assert_eq!(
                (
                    &reply.body["errors"][0]["field"],
                    &reply.body["errors"][0]["code"]
                ),
                (&json!("timezone"), &json!("invalid_timezone"))
            );
        }
    }
    for (sent, kept) in [
        ("Asia/Calcutta", "Asia/Calcutta"),
        ("Asia/Saigon", "Asia/Saigon"),
        ("America/Buenos_Aires", "America/Buenos_Aires"),
        ("Europe/Kiev", "Europe/Kiev"),
        ("Europe/Kyiv", "Europe/Kyiv"),
        ("Etc/GMT+3", "Etc/GMT+3"),
        ("europe/berlin", "Europe/Berlin"),
        ("UTC", "UTC"),
    ] {
        let edited = app
            .patch(&uri, &ana.auth, json!({ "timezone": sent }))
            .await;
        assert_eq!(edited.body["timezone"], kept, "{}", edited.body);
    }
    sqlx::query("UPDATE events SET timezone = 'Mars/Phobos'")
        .execute(&pool)
        .await
        .unwrap();
    let edited = app
        .patch(
            &uri,
            &ana.auth,
            json!({ "title": "Faire", "timezone": "Mars/Phobos" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
}

/// One grey pixel.
const PNG: &[u8] = b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\
\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00\x3a\x7e\x9b\x55\x00\x00\x00\
\x0a\x49\x44\x41\x54\x78\x9c\x63\x68\x00\x00\x00\x82\x00\x81\x77\xcd\x72\
\xb6\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";

/// An edit keeps a summary its author wrote and makes anew one that was the
/// start of the old description; the cover it replaces goes, and only an
/// image is one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_keeps_the_summary_and_drops_the_old_cover(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let upload = async |name: &str, bytes: &[u8]| {
        app.upload(&ana.auth, name, bytes).await.body["id"].clone()
    };
    let one = upload("one.png", PNG).await;
    let two = upload("two.png", PNG).await;
    let pdf = upload("doc.pdf", b"%PDF-1.4\n%%EOF\n").await;
    let mut new = simple(&app, "Fair", 5);
    new["body_html"] = json!("<p>Old</p>");
    new["cover_media_id"] = pdf.clone();
    let refused = app.post("/api/v1/events", &ana.auth, new.clone()).await;
    assert_eq!(refused.body["errors"][0]["code"], "not_an_image");
    new["cover_media_id"] = one;
    let uri = format!("/api/v1/events/{}", create(&app, &ana, new).await);

    let edit = async |changes: Value| app.patch(&uri, &ana.auth, changes).await.body;
    let edited = edit(json!({ "cover_media_id": two, "body_html": "<p>New</p>" })).await;
    assert_eq!(edited["cover"]["id"], two);
    assert_eq!(edited["media"], json!([]));
    assert_eq!(edited["summary"], "New");
    let refused = edit(json!({ "cover_media_id": pdf })).await;
    assert_eq!(refused["errors"][0]["code"], "not_an_image");
    edit(json!({ "summary": "Mine" })).await;
    let edited = edit(json!({ "body_html": "<p>Newer</p>" })).await;
    assert_eq!(edited["summary"], "Mine");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn drafts_and_moderation(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let mut body = simple(&app, "Plans", 24);
    body["status"] = json!("draft");
    let id = create(&app, &ana, body).await;
    let uri = format!("/api/v1/events/{id}");
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(list(&app, &ana.auth, "").await, Vec::<String>::new());
    let answer = app
        .put(
            &format!("{uri}/rsvp"),
            &ana.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(answer.code(), Some("event_not_published"));
    let published = app
        .patch(&uri, &ana.auth, json!({ "status": "published" }))
        .await;
    assert!(published.body["published_at"].is_string());
    assert_eq!(list(&app, &bob.auth, "").await, ["Plans"]);

    app.state()
        .settings()
        .update(
            app.state().db(),
            EventsSettings {
                moderate_new_events: true,
                ..EventsSettings::default()
            },
        )
        .await
        .unwrap();
    let held = app
        .post("/api/v1/events", &ana.auth, simple(&app, "Held", 30))
        .await;
    assert_eq!(held.body["moderation"], "pending");
    assert_eq!(list(&app, &bob.auth, "").await, ["Plans"]);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        app.published::<una_content::ItemPublished>().await.len(),
        1,
        "only the published, approved event"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn audiences_decide_who_sees_an_event(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    // Ana and bob are friends; cyd is a stranger.
    let friend = |m: &Member| format!("/api/v1/profiles/{}/friend", m.profile_id);
    app.post(&friend(&bob), &ana.auth, json!({})).await;
    app.post(&friend(&ana), &bob.auth, json!({})).await;
    for (title, audience) in [
        ("Open", "public"),
        ("Members", "members"),
        ("Friends", "friends"),
        ("Secret", "private"),
    ] {
        let mut body = simple(&app, title, 24);
        body["audience"] = json!(audience);
        create(&app, &ana, body).await;
    }
    let seen = |auth: Auth| {
        let app = &app;
        async move {
            let mut titles = list(app, &auth, "").await;
            titles.sort();
            titles
        }
    };
    assert_eq!(seen(Auth::None).await, ["Open"]);
    assert_eq!(seen(cyd.auth.clone()).await, ["Members", "Open"]);
    assert_eq!(seen(bob.auth.clone()).await, ["Friends", "Members", "Open"]);
    assert_eq!(
        seen(ana.auth.clone()).await,
        ["Friends", "Members", "Open", "Secret"]
    );
    let secret = app.get("/api/v1/events?limit=10", &ana.auth).await.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["title"] == "Secret")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let uri = format!("/api/v1/events/{secret}");
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    for (auth, status) in [
        (&bob.auth, StatusCode::NOT_FOUND),
        (&Auth::None, StatusCode::UNAUTHORIZED),
    ] {
        let answer = app
            .put(&format!("{uri}/rsvp"), auth, json!({ "status": "going" }))
            .await;
        assert_eq!(answer.status, status);
        assert_eq!(
            app.get(&format!("{uri}/attendees"), auth).await.status,
            StatusCode::NOT_FOUND
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_in_groups(pool: PgPool) {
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
            json!({ "display_name": "Rustaceans", "handle": "rustaceans", "visibility": "closed" }),
        )
        .await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    let group = group.body["id"].as_str().unwrap().to_owned();
    let mut inside = simple(&app, "Inside", 24);
    inside["context_id"] = json!(group);
    let outside = app.post("/api/v1/events", &bob.auth, inside.clone()).await;
    assert_eq!(outside.code(), Some("not_a_member"));
    let joined = app
        .post(
            &format!("/api/v1/groups/{group}/membership"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(joined.status.is_success(), "{}", joined.body);
    let id = create(&app, &bob, inside).await;
    let uri = format!("/api/v1/events/{id}");
    let seen = app.get(&uri, &bob.auth).await.body;
    assert_eq!(seen["audience"], "context");
    assert_eq!(app.get(&uri, &cyd.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        list(&app, &bob.auth, &format!("context={group}")).await,
        ["Inside"]
    );
    assert_eq!(
        list(&app, &cyd.auth, &format!("context={group}")).await,
        Vec::<String>::new()
    );
    // The group's owner moderates it, so may delete the event.
    assert_eq!(
        app.get(&uri, &ana.auth).await.body["viewer"]["can_delete"],
        true
    );
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn upcoming_and_past_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for (title, hours) in [
        ("Later", 72),
        ("Soon", 2),
        ("Next week", 168),
        ("Tomorrow", 24),
    ] {
        create(&app, &ana, simple(&app, title, hours)).await;
    }
    for (title, hours) in [
        ("Last month", -720),
        ("Yesterday", -24),
        ("Last week", -168),
    ] {
        create(&app, &bob, simple(&app, title, hours)).await;
    }
    // Started an hour ago and still going: upcoming until it ends.
    let mut running = simple(&app, "Running", -1);
    running["ends_at"] = json!(at(&app, 2));
    create(&app, &bob, running).await;

    assert_eq!(
        list(&app, &Auth::None, "").await,
        ["Running", "Soon", "Tomorrow", "Later", "Next week"]
    );
    assert_eq!(
        list(&app, &Auth::None, "when=past").await,
        ["Yesterday", "Last week", "Last month"]
    );
    assert_eq!(
        list(&app, &Auth::None, &format!("author={}", ana.profile_id)).await,
        ["Soon", "Tomorrow", "Later", "Next week"]
    );
    // Searched, the same order and the same half of time.
    assert_eq!(list(&app, &Auth::None, "q=week").await, ["Next week"]);
    assert_eq!(
        list(&app, &Auth::None, "when=past&q=last").await,
        ["Last week", "Last month"]
    );
    assert_eq!(
        app.get("/api/v1/events?q=w", &Auth::None).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let first = app.get("/api/v1/events?limit=2", &Auth::None).await.body;
    assert_eq!(titles(&first), ["Running", "Soon"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = app
        .get(
            &format!("/api/v1/events?limit=2&cursor={cursor}"),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(titles(&second), ["Tomorrow", "Later"]);
    let cursor = second["next_cursor"].as_str().unwrap();
    let third = app
        .get(
            &format!("/api/v1/events?limit=2&cursor={cursor}"),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(titles(&third), ["Next week"]);
    assert!(third["next_cursor"].is_null());

    let past = app
        .get("/api/v1/events?when=past&limit=2", &Auth::None)
        .await
        .body;
    assert_eq!(titles(&past), ["Yesterday", "Last week"]);
    let cursor = past["next_cursor"].as_str().unwrap();
    let rest = app
        .get(
            &format!("/api/v1/events?when=past&limit=2&cursor={cursor}"),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(titles(&rest), ["Last month"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn answering_and_capacity(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let mut body = simple(&app, "Workshop", 24);
    body["capacity"] = json!(2);
    let id = create(&app, &ana, body).await;
    let uri = format!("/api/v1/events/{id}");
    let rsvp = format!("{uri}/rsvp");

    let going = app
        .put(&rsvp, &bob.auth, json!({ "status": "going" }))
        .await;
    assert_eq!(going.status, StatusCode::OK, "{}", going.body);
    assert_eq!(
        (
            going.body["going_count"].as_i64(),
            going.body["viewer"]["rsvp"].as_str()
        ),
        (Some(1), Some("going"))
    );
    // Answering the same again changes nothing.
    let again = app
        .put(&rsvp, &bob.auth, json!({ "status": "going" }))
        .await;
    assert_eq!(again.body["going_count"], 1);
    let maybe = app
        .put(&rsvp, &cyd.auth, json!({ "status": "maybe" }))
        .await;
    assert_eq!(
        (
            maybe.body["going_count"].as_i64(),
            maybe.body["viewer"]["rsvp"].as_str()
        ),
        (Some(1), Some("maybe"))
    );
    let going = app
        .put(&rsvp, &cyd.auth, json!({ "status": "going" }))
        .await;
    assert_eq!(going.body["going_count"], 2);

    // Full: nobody else goes, but a maybe is fine and those going may stay.
    let full = app
        .put(&rsvp, &dan.auth, json!({ "status": "going" }))
        .await;
    assert_eq!(
        (full.status, full.code()),
        (StatusCode::CONFLICT, Some("event_full"))
    );
    let dan_maybe = app
        .put(&rsvp, &dan.auth, json!({ "status": "maybe" }))
        .await;
    assert_eq!(dan_maybe.status, StatusCode::OK);
    let full = app
        .put(&rsvp, &dan.auth, json!({ "status": "going" }))
        .await;
    assert_eq!(full.code(), Some("event_full"));
    assert_eq!(
        app.put(&rsvp, &bob.auth, json!({ "status": "going" }))
            .await
            .status,
        StatusCode::OK
    );

    // Withdrawing frees a place, and is idempotent.
    for _ in 0..2 {
        assert_eq!(
            app.delete(&rsvp, &bob.auth).await.status,
            StatusCode::NO_CONTENT
        );
    }
    let seen = app.get(&uri, &bob.auth).await.body;
    assert_eq!(
        (seen["going_count"].as_i64(), seen["viewer"]["rsvp"].clone()),
        (Some(1), Value::Null)
    );
    let going = app
        .put(&rsvp, &dan.auth, json!({ "status": "going" }))
        .await;
    assert_eq!(going.body["going_count"], 2);
    assert_eq!(
        app.put(&rsvp, &Auth::None, json!({ "status": "going" }))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.delete(&rsvp, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let bad = app
        .put(&rsvp, &bob.auth, json!({ "status": "never" }))
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Over: answers close.
    let mut over = simple(&app, "Yesterday", -30);
    over["ends_at"] = json!(at(&app, -26));
    let over = create(&app, &ana, over).await;
    let ended = app
        .put(
            &format!("/api/v1/events/{over}/rsvp"),
            &bob.auth,
            json!({ "status": "maybe" }),
        )
        .await;
    assert_eq!(
        (ended.status, ended.code()),
        (StatusCode::CONFLICT, Some("event_ended"))
    );
    let count: i32 = sqlx::query_scalar("SELECT going_count FROM events WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn listing_attendees(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = create(&app, &ana, simple(&app, "Party", 24)).await;
    let rsvp = format!("/api/v1/events/{id}/rsvp");
    let mut guests = Vec::new();
    for (name, status) in [
        ("bob", "going"),
        ("cyd", "maybe"),
        ("dan", "going"),
        ("eve", "going"),
    ] {
        let who = app.member(name).await;
        let reply = app.put(&rsvp, &who.auth, json!({ "status": status })).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        guests.push(who);
    }
    let handles = |page: &Value| -> Vec<(String, String)> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| {
                (
                    a["profile"]["handle"].as_str().unwrap().to_owned(),
                    a["status"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    };
    let uri = format!("/api/v1/events/{id}/attendees");
    let first = app.get(&format!("{uri}?limit=3"), &Auth::None).await.body;
    assert_eq!(
        handles(&first),
        [
            ("bob".to_owned(), "going".to_owned()),
            ("cyd".to_owned(), "maybe".to_owned()),
            ("dan".to_owned(), "going".to_owned()),
        ]
    );
    let rest = app
        .get(
            &format!(
                "{uri}?limit=3&cursor={}",
                first["next_cursor"].as_str().unwrap()
            ),
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(handles(&rest), [("eve".to_owned(), "going".to_owned())]);
    assert!(rest["next_cursor"].is_null());
    let maybes = app
        .get(&format!("{uri}?status=maybe"), &Auth::None)
        .await
        .body;
    assert_eq!(handles(&maybes), [("cyd".to_owned(), "maybe".to_owned())]);
    let going = app
        .get(&format!("{uri}?status=going&limit=2"), &Auth::None)
        .await
        .body;
    assert_eq!(handles(&going).len(), 2);
    let missing = app.get("/api/v1/events/123/attendees", &Auth::None).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_reach_the_feed_and_search(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut body = simple(&app, "Tokio workshop", 24);
    body["body_html"] = json!("<p>Async rust, hands on</p>");
    body["location"] = json!("Library");
    let id = create(&app, &ana, body).await;
    app.kernel.run_pending().await.unwrap();

    let feed = app.get("/api/v1/feeds/public", &Auth::None).await.body;
    let item = feed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["object"]["id"].as_str() == Some(&id))
        .expect("the event is in the public feed");
    assert_eq!(item["object"]["card"]["title"], "Tokio workshop");
    assert_eq!(item["object"]["card"]["text"], "Async rust, hands on");

    // A card follows edits.
    app.patch(
        &format!("/api/v1/events/{id}"),
        &ana.auth,
        json!({ "title": "Tokio workshop II" }),
    )
    .await;
    let feed = app.get("/api/v1/feeds/public", &Auth::None).await.body;
    let item = feed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["object"]["id"].as_str() == Some(&id))
        .unwrap();
    assert_eq!(item["object"]["card"]["title"], "Tokio workshop II");

    let found = app
        .get("/api/v1/search/content?q=library", &Auth::None)
        .await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.body);
    let ids: Vec<&str> = found.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|h| h["id"].as_str().or(h["item"]["id"].as_str()))
        .collect();
    assert!(ids.contains(&id.as_str()), "{}", found.body);
}

/// Across a block, neither answers the other's event, and attendees leave
/// out whom the viewer blocks or is blocked by, but for staff.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn across_a_block_attendees_and_answers(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, staff) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("staff").await,
    );
    app.grant(&staff, "moderator").await;
    let cyds = create(&app, &cyd, simple(&app, "Picnic", 24)).await;
    let anas = create(&app, &ana, simple(&app, "Party", 24)).await;
    for who in [&ana, &bob] {
        let reply = app
            .put(
                &format!("/api/v1/events/{cyds}/rsvp"),
                &who.auth,
                json!({ "status": "going" }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    }
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", ana.profile_id),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);

    let answer = app
        .put(
            &format!("/api/v1/events/{anas}/rsvp"),
            &bob.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{}", answer.body);

    let attendees = |auth: Auth| {
        let app = &app;
        let uri = format!("/api/v1/events/{cyds}/attendees");
        async move {
            let page = app.get(&uri, &auth).await.body;
            let mut seen: Vec<String> = page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|a| a["profile"]["handle"].as_str().unwrap().to_owned())
                .collect();
            seen.sort();
            seen
        }
    };
    assert_eq!(attendees(ana.auth.clone()).await, ["ana"]);
    assert_eq!(attendees(bob.auth.clone()).await, ["bob"]);
    for auth in [Auth::None, cyd.auth.clone(), staff.auth.clone()] {
        assert_eq!(attendees(auth).await, ["ana", "bob"]);
    }
}

/// An edit decides on the event as it is when it is written: one that read
/// it before it was deleted or hidden doesn't bring it back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_brings_back_no_event_deleted_or_hidden_meanwhile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let state = |id: String| {
        let pool = &pool;
        async move {
            let of = "SELECT c.state::text, e.title FROM content c JOIN events e USING (id) WHERE c.id = $1";
            let id: i64 = id.parse().unwrap();
            let row: (String, String) = sqlx::query_as(of).bind(id).fetch_one(pool).await.unwrap();
            row
        }
    };
    let edit = json!({ "title": "Again", "status": "published" });
    let mut plan = simple(&app, "Plan", 24);
    plan["status"] = json!("draft");
    for (change, answer, after) in [
        (
            "UPDATE content SET state = 'deleted' WHERE id = $1",
            StatusCode::NOT_FOUND,
            ("deleted", "Plan"),
        ),
        (
            "UPDATE content SET state = 'hidden' WHERE id = $1",
            StatusCode::OK,
            ("hidden", "Again"),
        ),
    ] {
        let id = create(&app, &ana, plan.clone()).await;
        let path = format!("/api/v1/events/{id}");
        let edited = app.patch(&path, &ana.auth, edit.clone());
        let edited = meanwhile(&pool, change, &id, edited).await;
        edited.assert_status(answer);
        let (state, title) = state(id).await;
        assert_eq!((&*state, &*title), after);
    }
    app.kernel.run_pending().await.unwrap();
    assert_eq!(app.published::<una_content::ItemPublished>().await.len(), 0);
}
