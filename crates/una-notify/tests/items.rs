//! What a notification says it is about: the item's kind, page and title
//! and the comment, as the reader may see them when the list is read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
        ],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

async fn post(app: &TestApp, author: &Member, title: &str) -> String {
    let post = app
        .post(
            "/api/v1/posts",
            &author.auth,
            json!({ "title": title, "body_html": "<p>In the garden</p>" }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    post.body["id"].as_str().unwrap().to_owned()
}

async fn comment(app: &TestApp, author: &Member, on: &str, parent: Option<&str>) -> String {
    let reply = app
        .post(
            &format!("/api/v1/content/{on}/comments"),
            &author.auth,
            json!({ "body": "Lovely", "parent_id": parent }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// The reader's notifications, as the list answers them, and its text.
async fn listed(app: &TestApp, member: &Member) -> (Vec<Value>, String) {
    app.kernel.run_pending().await.unwrap();
    let reply = app.get("/api/v1/notifications", &member.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["items"].as_array().unwrap().clone();
    (items, reply.body.to_string())
}

fn of<'a>(list: &'a [Value], kind: &str) -> &'a Value {
    list.iter()
        .find(|n| n["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} in {list:?}"))
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notifications_say_what_item_and_comment_they_are_about(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = post(&app, &ana, "Garden notes").await;
    let first = comment(&app, &bob, &post, None).await;
    let reply = comment(&app, &ana, &post, Some(&first)).await;
    let reacted = app
        .put(
            &format!("/api/v1/content/{first}/reaction"),
            &cyd.auth,
            json!({ "kind": "like" }),
        )
        .await;
    assert!(reacted.status.is_success(), "{}", reacted.body);

    let (ana_list, _) = listed(&app, &ana).await;
    assert_eq!(
        of(&ana_list, "social.comment")["item"],
        json!({
            "id": post,
            "kind": "post",
            "path": format!("/posts/{post}"),
            "title": "Garden notes",
            "comment_id": first,
            "comment_parent_id": null,
        })
    );

    let (bob_list, _) = listed(&app, &bob).await;
    let replied = &of(&bob_list, "social.reply")["item"];
    assert_eq!(replied["id"], post.as_str());
    assert_eq!(replied["comment_id"], reply.as_str());
    assert_eq!(replied["comment_parent_id"], first.as_str());
    // A reaction to a comment is about the item the comment is on.
    let liked = &of(&bob_list, "social.reacted")["item"];
    assert_eq!(liked["id"], post.as_str());
    assert_eq!(liked["path"], format!("/posts/{post}"));
    assert_eq!(liked["comment_id"], first.as_str());
    assert_eq!(liked["comment_parent_id"], Value::Null);

    // A comment deleted since: the item stays, the comment goes.
    let gone = app
        .delete(&format!("/api/v1/comments/{reply}"), &ana.auth)
        .await;
    assert!(gone.status.is_success(), "{}", gone.body);
    app.sync().await;
    let (bob_list, _) = listed(&app, &bob).await;
    let replied = &of(&bob_list, "social.reply")["item"];
    assert_eq!(replied["id"], post.as_str());
    assert_eq!(replied["comment_id"], Value::Null);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_the_reader_may_no_longer_see_is_about_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = post(&app, &ana, "Secret garden").await;
    let first = comment(&app, &bob, &post, None).await;
    app.put(
        &format!("/api/v1/content/{first}/reaction"),
        &cyd.auth,
        json!({ "kind": "like" }),
    )
    .await;
    let (bob_list, _) = listed(&app, &bob).await;
    assert_eq!(
        of(&bob_list, "social.reacted")["item"]["title"],
        "Secret garden"
    );

    // Ana keeps the post to herself: bob still has his notification, but
    // nothing of what it was about.
    let narrowed = app
        .patch(
            &format!("/api/v1/posts/{post}"),
            &ana.auth,
            json!({ "audience": "private" }),
        )
        .await;
    assert!(narrowed.status.is_success(), "{}", narrowed.body);
    app.sync().await;
    let (bob_list, text) = listed(&app, &bob).await;
    let reacted = of(&bob_list, "social.reacted");
    assert_eq!(reacted["item"], Value::Null);
    assert_eq!(reacted["object_id"], first.as_str());
    assert!(!text.contains("Secret garden"), "{text}");
    // Its author still sees it.
    let (ana_list, _) = listed(&app, &ana).await;
    assert_eq!(
        of(&ana_list, "social.comment")["item"]["title"],
        "Secret garden"
    );

    // Deleted, it is about nothing for its author too.
    let deleted = app
        .delete(&format!("/api/v1/posts/{post}"), &ana.auth)
        .await;
    assert!(deleted.status.is_success(), "{}", deleted.body);
    app.sync().await;
    let (ana_list, text) = listed(&app, &ana).await;
    assert_eq!(of(&ana_list, "social.comment")["item"], Value::Null);
    assert!(!text.contains("Secret garden"), "{text}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_blocked_author_s_item_is_about_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    // Cyd's post, where bob comments and ana replies to him.
    let post = post(&app, &cyd, "Cyd's garden").await;
    let first = comment(&app, &bob, &post, None).await;
    comment(&app, &ana, &post, Some(&first)).await;
    let (bob_list, _) = listed(&app, &bob).await;
    assert_eq!(
        of(&bob_list, "social.reply")["item"]["title"],
        "Cyd's garden"
    );

    // Cyd blocks bob: her post is no longer bob's to see.
    let blocked = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &cyd.auth,
            json!({}),
        )
        .await;
    assert!(blocked.status.is_success(), "{}", blocked.body);
    app.sync().await;
    let (bob_list, text) = listed(&app, &bob).await;
    assert_eq!(of(&bob_list, "social.reply")["item"], Value::Null);
    assert!(!text.contains("Cyd's garden"), "{text}");
}
