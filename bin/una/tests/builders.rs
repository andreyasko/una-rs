//! What tests are set up with (`una_testkit`'s builders) against every
//! module's own routes. The test kit can't depend on those modules, so a
//! route that changed under a shorthand fails here.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Made, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_modules(pool, modules::all(), |_| {}).await
}

async fn read(app: &TestApp, who: &Member, path: String) -> Value {
    app.get(&path, &who.auth).await.assert_ok().clone()
}

fn titles(made: &[Made]) -> Vec<&str> {
    made.iter()
        .map(|m| m.body["title"].as_str().unwrap())
        .collect()
}

/// Each is made with nothing said of it, and its id opens it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_shorthand_is_valid_as_it_starts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for (route, builder) in [
        ("posts", app.post_by(&ana)),
        ("discussions", app.discussion_by(&ana)),
        ("events", app.event_by(&ana)),
        ("albums", app.album_by(&ana)),
        ("photos", app.photo_by(&ana)),
        ("files", app.file_by(&ana)),
        ("groups", app.group_by(&ana)),
        ("profiles", app.organization_by(&ana)),
        ("conversations", app.conversation_by(&ana, &[&bob])),
    ] {
        let made = builder.create().await;
        let opened = read(&app, &ana, format!("/api/v1/{route}/{made}")).await;
        assert_eq!(opened["id"], made.id, "{route}: {opened}");
    }
    // A feed post is answered with its activity, and opened by its own id.
    let said = app.feed_post_by(&ana).create().await;
    let opened = read(&app, &ana, format!("/api/v1/feed-posts/{said}")).await;
    assert_eq!(opened["object"]["id"], said.id);
    assert_eq!(opened["id"], said.body["id"]);
    let upcoming = read(&app, &ana, "/api/v1/events".into()).await;
    assert_eq!(upcoming["items"][0]["title"], "An event");

    let post = app.post_by(&ana).create().await;
    let comment = app.comment_by(&bob, &post).create().await;
    assert_eq!(comment.body["target_id"], post.id);
    let talk = app.conversation_by(&bob, &[&ana]).attempt().await;
    talk.assert_status(StatusCode::OK);
    let talk = talk.body["id"].as_str().unwrap().to_owned();
    let message = app.message_by(&bob, &talk).create().await;
    assert_eq!(message.body["conversation_id"], talk);
    let picture = app.media(&ana).await;
    assert_eq!(picture.body["mime"], "image/png");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_builder_is_told_reaches_the_item(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let club = app
        .group_by(&ana)
        .title("Sailors")
        .text("We sail")
        .set("visibility", "closed")
        .with_cover()
        .create()
        .await;
    assert_eq!(club.body["display_name"], "Sailors");
    assert_eq!(club.body["about"], "We sail");
    assert_eq!(club.body["visibility"], "closed");
    assert!(club.body["cover"].is_string(), "{}", club.body);

    let post = app
        .post_by(&ana)
        .title("Tides")
        .text("<p>High at noon</p>")
        .audience("members")
        .with_cover()
        .with_pictures(2)
        .with_poll()
        .create()
        .await;
    assert_eq!(post.body["title"], "Tides");
    assert_eq!(post.body["body_html"], "<p>High at noon</p>");
    assert_eq!(post.body["audience"], "members");
    assert!(post.body["cover"].is_object(), "{}", post.body);
    assert_eq!(post.body["media"].as_array().unwrap().len(), 2);
    assert_eq!(post.body["poll"]["options"][1]["title"], "Coffee");

    for (kind, builder) in [
        ("post", app.post_by(&ana)),
        ("discussion", app.discussion_by(&ana)),
        ("event", app.event_by(&ana)),
        ("album", app.album_by(&ana)),
    ] {
        let made = builder.in_group(&club).create().await;
        assert_eq!(made.body["context_id"], club.id, "{kind}");
    }
    app.befriend(&ana, &bob).await;
    let shown = app.post_by(&ana).selected(&[&bob]).create().await;
    assert_eq!(shown.body["audience"], "selected");
    let friends = &shown.body["selected"]["profiles"];
    assert_eq!(friends[0]["id"], json!(bob.profile_id));

    let event = app.event_by(&ana).with_cover().create().await;
    assert!(event.body["cover"].is_object(), "{}", event.body);
    let album = app.album_by(&ana).text("<p>Summer</p>").with_pictures(2);
    let album = album.create().await;
    assert_eq!(album.body["text_html"], "<p>Summer</p>");
    assert_eq!(album.body["stats"]["items"], 2);
    let (one, two) = (app.media(&ana).await, app.media(&ana).await);
    let photos = app.photo_by(&ana).attach(&one).attach(&two).create().await;
    let photos = photos.body.as_array().unwrap();
    let media: Vec<_> = photos.iter().map(|p| &p["media"]["id"]).collect();
    assert_eq!(media, [&json!(one.id), &json!(two.id)]);

    let first = app.comment_by(&bob, &post).text("Lovely").create().await;
    assert_eq!(first.body["body"], "Lovely");
    let reply = app.comment_by(&ana, &post).in_reply_to(&first);
    assert_eq!(reply.create().await.body["parent_id"], first.id);
    let talk = app.conversation_by(&ana, &[&bob]).text("Hi Bob");
    let talk = talk.create().await;
    assert_eq!(talk.body["last_message"]["text"], "Hi Bob");
    let asked = app.message_by(&bob, &talk).text("Well?").create().await;
    assert_eq!(asked.body["text"], "Well?");
    let reply = app.message_by(&ana, &talk).in_reply_to(&asked);
    assert_eq!(reply.create().await.body["reply_to"]["id"], asked.id);
}

/// What the test above leaves out. A field that a builder takes for its kind
/// and the route doesn't know would be lost without a word.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_kind_keeps_what_its_builder_takes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let club = app.group_by(&ana).create().await;
    for builder in [app.photo_by(&ana), app.file_by(&ana)] {
        let own = builder.clone().audience("members").create().await;
        assert_eq!(own.body[0]["audience"], "members", "{}", own.body);
        let theirs = builder.in_group(&club).create().await;
        assert_eq!(theirs.body[0]["context_id"], club.id, "{}", theirs.body);
    }
    for (kind, builder) in [
        ("discussion", app.discussion_by(&ana)),
        ("event", app.event_by(&ana)),
        ("album", app.album_by(&ana)),
    ] {
        let made = builder.audience("members").create().await;
        assert_eq!(made.body["audience"], "members", "{kind}");
    }
    let asked = app.discussion_by(&ana).with_poll().create().await;
    assert_eq!(asked.body["poll"]["options"][1]["title"], "Coffee");
    let event = app.event_by(&ana).with_pictures(1).create().await;
    assert_eq!(event.body["media"].as_array().unwrap().len(), 1);

    let said = app.feed_post_by(&ana).with_poll().with_pictures(1);
    let said = said.in_group(&club).create().await;
    let shown = &said.body["object"];
    assert_eq!(shown["poll"]["options"][1]["title"], "Coffee", "{shown}");
    assert_eq!(shown["media"].as_array().unwrap().len(), 1, "{shown}");
    assert_eq!(shown["context_id"], club.id, "{shown}");
    let said = app.feed_post_by(&ana).audience("members").create().await;
    let shown = &said.body["object"];
    assert_eq!(shown["audience"], "members", "{shown}");

    let talk = app.conversation_by(&ana, &[&bob]).with_pictures(1);
    let talk = talk.create().await;
    app.message_by(&bob, &talk).with_pictures(1).create().await;
    let path = format!("/api/v1/conversations/{talk}/messages");
    for message in app.get(&path, &ana.auth).await.assert_page_len(2) {
        assert_eq!(message["media"].as_array().unwrap().len(), 1, "{message}");
    }
}

/// Work in the background makes the sizes of a picture, and one it can't
/// decode is refused from then on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pictures_are_ready_after_background_work(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let upload = app.media(&ana).await;
    let post = app.post_by(&ana).with_cover().create().await;
    app.kernel.run_pending().await.unwrap();
    let post = read(&app, &ana, format!("/api/v1/posts/{post}")).await;
    assert_eq!(post["cover"]["state"], "ready", "{post}");
    let post = app.post_by(&ana).attach(&upload).create().await;
    assert_eq!(post.body["media"][0]["state"], "ready", "{}", post.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_goes_in_a_category_or_waits_for_its_time(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for (table, builder) in [
        ("post_categories", app.post_by(&ana)),
        ("discussion_categories", app.discussion_by(&ana)),
    ] {
        // Making one through its route takes an administrator with a second
        // factor, which this isn't about.
        let sql = format!("INSERT INTO {table} (id, slug, name) VALUES (42, 'sea', 'Sea')");
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
        let made = builder.in_category(42).create().await;
        assert_eq!(made.body["category"]["name"], "Sea", "{table}");
    }

    let later = app.post_by(&ana).scheduled(Duration::from_hours(2));
    let later = later.create().await;
    assert_eq!(later.body["state"], "scheduled");
    app.travel(Duration::from_hours(2)).await;
    app.kernel.run_pending().await.unwrap();
    let post = read(&app, &ana, format!("/api/v1/posts/{later}")).await;
    assert_eq!(post["state"], "published");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn many_are_numbered_oldest_first(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let tips = app.post_by(&ana).title("Tip").with_cover();
    let tips = tips.create_many(3).await;
    assert_eq!(titles(&tips), ["Tip 1", "Tip 2", "Tip 3"]);
    let covers: Vec<_> = tips.iter().map(|t| &t.body["cover"]["id"]).collect();
    assert!(covers[0] != covers[1] && covers[1] != covers[2]);
    let listed = app.get("/api/v1/posts", &ana.auth).await;
    assert_eq!(listed.assert_page_len(3)[0]["id"], tips[2].id);
    // What has no title is made as often, saying the same.
    let comments = app.comment_by(&ana, &tips[0]).create_many(2).await;
    assert_ne!(comments[0].id, comments[1].id);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_join_and_tie(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let open = app.group_by(&ana).create().await;
    assert_eq!(open.body["visibility"], "public");
    assert_eq!(app.join(&bob, &open).await, "active");
    app.post_by(&bob).in_group(&open).create().await;
    let asks = app.group_by(&ana).set("join_policy", "approval");
    let asks = asks.create().await;
    assert_eq!(app.join(&bob, &asks).await, "pending");
    let refused = app.post_by(&bob).in_group(&asks).attempt().await;
    refused.assert_status(StatusCode::FORBIDDEN);

    app.follow(&bob, &ana).await;
    app.befriend(&ana, &cyd).await;
    let followers = app.post_by(&ana).audience("followers").create().await;
    let friends = app.post_by(&ana).audience("friends").create().await;
    let seen = async |who: &Member, post: &Made| {
        let path = format!("/api/v1/posts/{post}");
        app.get(&path, &who.auth).await.status == StatusCode::OK
    };
    assert!(seen(&bob, &followers).await && !seen(&bob, &friends).await);
    assert!(seen(&cyd, &friends).await);
    app.block(&ana, &cyd).await;
    assert!(!seen(&cyd, &friends).await);
}
