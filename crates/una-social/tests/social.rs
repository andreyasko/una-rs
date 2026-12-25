#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
        ],
    )
    .await
}

async fn item(app: &TestApp, author: &Member, audience: Audience) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut conn, id, &new).await.unwrap();
    id
}

async fn befriend(app: &TestApp, a: &Member, b: &Member) {
    app.post(
        &format!("/api/v1/profiles/{}/friend", b.profile_id),
        &a.auth,
        json!({}),
    )
    .await;
    app.post(
        &format!("/api/v1/profiles/{}/friend", a.profile_id),
        &b.auth,
        json!({}),
    )
    .await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn comments_follow_the_items_visibility(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cy) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    befriend(&app, &ana, &cy).await;
    let private = item(&app, &ana, Audience::Friends).await;
    let comments = format!("/api/v1/content/{private}/comments");

    for auth in [&bob.auth, &Auth::None] {
        assert_eq!(app.get(&comments, auth).await.status, StatusCode::NOT_FOUND);
    }
    assert_eq!(
        app.post(&comments, &bob.auth, json!({ "body": "hi" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let first = app
        .post(
            &comments,
            &cy.auth,
            json!({ "body": "  Nice one @ana #rust  " }),
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    assert_eq!(
        (
            first.body["body"].as_str(),
            first.body["author"]["handle"].as_str()
        ),
        (Some("Nice one @ana #rust"), Some("cyd"))
    );
    let first_id = first.body["id"].as_str().unwrap().to_owned();
    let reply = app
        .post(
            &comments,
            &ana.auth,
            json!({ "body": "Thanks!", "parent_id": first_id }),
        )
        .await;
    assert_eq!(
        (reply.status, reply.body["depth"].as_i64()),
        (StatusCode::CREATED, Some(1))
    );

    let listed = app.get(&comments, &cy.auth).await.body;
    assert_eq!(
        listed["items"].as_array().unwrap().len(),
        1,
        "only top-level comments"
    );
    assert_eq!(listed["items"][0]["replies"], 1);
    let replies = app
        .get(&format!("/api/v1/comments/{first_id}/replies"), &cy.auth)
        .await
        .body;
    assert_eq!(replies["items"][0]["body"], "Thanks!");
    assert_eq!(
        app.get(&format!("/api/v1/content/{private}/social"), &ana.auth)
            .await
            .body["stats"]["comments"],
        2
    );

    // A comment's id doesn't open the private item it's on.
    for path in [
        format!("/api/v1/content/{first_id}/social"),
        format!("/api/v1/comments/{first_id}/replies"),
    ] {
        assert_eq!(
            app.get(&path, &bob.auth).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        app.post(
            &format!("/api/v1/content/{first_id}/report"),
            &bob.auth,
            json!({ "reason": "spam" })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    let mentioned: i64 =
        sqlx::query_scalar("SELECT count(*) FROM content_mentions WHERE profile_id = $1")
            .bind(ana.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mentioned, 1);

    // Only the author edits; the item's author may delete others' comments.
    let edit = format!("/api/v1/comments/{first_id}");
    assert_eq!(
        app.patch(&edit, &ana.auth, json!({ "body": "hijack" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let edited = app
        .patch(&edit, &cy.auth, json!({ "body": "Nice one" }))
        .await;
    assert!(edited.body["edited_at"].is_string());
    assert_eq!(
        app.delete(&edit, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    // Its reply keeps its place.
    let left = app.get(&comments, &cy.auth).await.body;
    assert_eq!(
        (&left["items"][0]["deleted"], &left["items"][0]["replies"]),
        (&json!(true), &json!(1))
    );
    assert_eq!(
        app.get(&format!("/api/v1/content/{private}/social"), &ana.auth)
            .await
            .body["stats"]["comments"],
        2
    );
}

/// A comment deleted while others answer it keeps its place with no words
/// and no author, so their replies stay readable and the count is of what is
/// shown. It is gone for whoever would delete or edit it again, and goes for
/// good with its last reply.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_comment_keeps_the_replies_to_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cy) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let post = item(&app, &ana, Audience::Public).await;
    let comments = format!("/api/v1/content/{post}/comments");
    let write = async |who: &Member, body: &str, parent: Option<&str>| {
        let made = app
            .post(
                &comments,
                &who.auth,
                json!({ "body": body, "parent_id": parent }),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
        made.body["id"].as_str().unwrap().to_owned()
    };
    let count = async || {
        app.get(&format!("/api/v1/content/{post}/social"), &ana.auth)
            .await
            .body["stats"]["comments"]
            .clone()
    };
    let top = write(&bob, "Secret words for @ana #hush", None).await;
    let middle = write(&cy, "Why?", Some(&top)).await;
    let last = write(&ana, "Because", Some(&middle)).await;

    // Its author's own, and one the item's author takes out.
    let (top_path, middle_path) = (
        format!("/api/v1/comments/{top}"),
        format!("/api/v1/comments/{middle}"),
    );
    app.delete(&top_path, &bob.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.delete(&middle_path, &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    for (list, id) in [
        (comments.clone(), &top),
        (format!("{top_path}/replies"), &middle),
    ] {
        for auth in [&bob.auth, &Auth::None] {
            let page = app.get(&list, auth).await;
            let kept = &page.assert_page_len(1)[0];
            assert_eq!(kept["id"], json!(id));
            assert_eq!(
                (&kept["deleted"], &kept["body"], &kept["replies"]),
                (&json!(true), &json!(""), &json!(1))
            );
            assert!(
                kept["author"].is_null() && kept["edited_at"].is_null(),
                "{kept}"
            );
        }
        let seen = app.get(&list, &ana.auth).await.body["items"][0]["viewer"].clone();
        assert_eq!(
            (&seen["can_edit"], &seen["can_delete"]),
            (&json!(false), &json!(false)),
            "nothing is left to take out"
        );
    }
    let reply = app.get(&format!("{middle_path}/replies"), &bob.auth).await;
    assert_eq!(reply.assert_page_len(1)[0]["body"], "Because");
    assert_eq!(count().await, 3, "the reply and the two places above it");
    let named: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM content_mentions WHERE content_id = $1)
              + (SELECT count(*) FROM content_tags WHERE content_id = $1)
              + (SELECT count(*) FROM content_search WHERE content_id = $1 AND document <> '')",
    )
    .bind(top.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(named, 0, "what was kept of its words goes with them");
    // Words that come back to its row, as an import could bring them, are
    // shown to nobody.
    sqlx::query(
        "UPDATE comments SET body = 'Secret words' WHERE id = $1 AND edited_at IS NOT NULL",
    )
    .bind(top.parse::<i64>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    let shown = app.get(&comments, &ana.auth).await;
    assert_eq!(shown.assert_page_len(1)[0]["body"], "");

    // Deleting or editing it again finds nothing, and changes nothing.
    for who in [&bob, &ana] {
        app.delete(&top_path, &who.auth)
            .await
            .assert_status(StatusCode::NOT_FOUND);
    }
    app.patch(&top_path, &bob.auth, json!({ "body": "Back" }))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    assert_eq!(count().await, 3);

    // The last reply takes the places it held with it.
    app.delete(&format!("/api/v1/comments/{last}"), &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(app.get(&comments, &bob.auth).await.body["items"], json!([]));
    assert_eq!(count().await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reactions_votes_and_favorites(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &ana, Audience::Public).await;
    let base = format!("/api/v1/content/{post}");

    // Anyone can see which reactions the site offers, the default first.
    assert_eq!(
        app.get("/api/v1/reactions", &Auth::None).await.body,
        json!(["like", "love", "laugh", "wow", "sad", "angry"])
    );
    assert_eq!(
        app.put(
            &format!("{base}/reaction"),
            &bob.auth,
            json!({ "kind": "like" })
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    app.put(
        &format!("{base}/reaction"),
        &bob.auth,
        json!({ "kind": "love" }),
    )
    .await;
    app.put(
        &format!("{base}/reaction"),
        &ana.auth,
        json!({ "kind": "love" }),
    )
    .await;
    let bad = app
        .put(
            &format!("{base}/reaction"),
            &bob.auth,
            json!({ "kind": "shrug" }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    app.put(&format!("{base}/vote"), &bob.auth, json!({ "value": 1 }))
        .await;
    app.put(&format!("{base}/vote"), &bob.auth, json!({ "value": -1 }))
        .await;
    app.put(&format!("{base}/favorite"), &bob.auth, json!({}))
        .await;
    app.put(&format!("{base}/favorite"), &bob.auth, json!({}))
        .await;

    let summary = app.get(&format!("{base}/social"), &bob.auth).await.body;
    assert_eq!(summary["stats"]["reactions"], 2);
    assert_eq!(summary["stats"]["reaction_counts"], json!({ "love": 2 }));
    assert_eq!(
        (
            summary["stats"]["score_up"].as_i64(),
            summary["stats"]["score_down"].as_i64()
        ),
        (Some(0), Some(1))
    );
    assert_eq!(summary["stats"]["favorites"], 1);
    assert_eq!(
        summary["mine"],
        json!({ "reaction": "love", "vote": -1, "favorite": true })
    );
    assert!(app.get(&format!("{base}/social"), &Auth::None).await.body["mine"].is_null());

    let people = app
        .get(&format!("{base}/reactions?kind=love"), &Auth::None)
        .await
        .body;
    assert_eq!(people["items"].as_array().unwrap().len(), 2);
    let favorites = app.get("/api/v1/me/favorites", &bob.auth).await.body;
    assert_eq!(favorites["items"][0]["content_id"], post.to_string());

    app.delete(&format!("{base}/reaction"), &bob.auth).await;
    app.delete(&format!("{base}/vote"), &bob.auth).await;
    app.delete(&format!("{base}/favorite"), &bob.auth).await;
    let summary = app.get(&format!("{base}/social"), &bob.auth).await.body;
    assert_eq!(
        (
            summary["stats"]["reactions"].as_i64(),
            summary["stats"]["score_down"].as_i64()
        ),
        (Some(1), Some(0))
    );
    assert_eq!(
        summary["mine"],
        json!({ "reaction": null, "vote": null, "favorite": false })
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reports_reach_moderators(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana, Audience::Public).await;
    let report = format!("/api/v1/content/{post}/report");

    assert_eq!(
        app.post(&report, &ana.auth, json!({ "reason": "spam" }))
            .await
            .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    assert_eq!(
        app.post(
            &report,
            &bob.auth,
            json!({ "reason": "spam", "note": "ads" })
        )
        .await
        .status,
        StatusCode::ACCEPTED
    );
    let again = app
        .post(&report, &bob.auth, json!({ "reason": "abuse" }))
        .await;
    assert_eq!(
        (again.status, again.code()),
        (StatusCode::CONFLICT, Some("already_reported"))
    );

    assert_eq!(
        app.get("/api/v1/moderation/reports", &bob.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await.body;
    assert_eq!(open["items"][0]["reason"], "spam");
    let report_id = open["items"][0]["id"].as_str().unwrap().to_owned();
    let resolve = app
        .post(
            &format!("/api/v1/moderation/reports/{report_id}/resolve"),
            &mod_.auth,
            json!({ "action": "reject" }),
        )
        .await;
    assert_eq!(resolve.status, StatusCode::NO_CONTENT);

    assert_eq!(
        app.get(&format!("/api/v1/content/{post}/social"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get(&format!("/api/v1/content/{post}/social"), &ana.auth)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/moderation/reports", &mod_.auth).await.body["items"],
        json!([])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn views_tags_and_featuring(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, admin) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&admin, "admin").await;
    let post = item(&app, &ana, Audience::Members).await;
    let base = format!("/api/v1/content/{post}");

    for _ in 0..3 {
        assert_eq!(
            app.post(&format!("{base}/view"), &bob.auth, json!({}))
                .await
                .status,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        app.post(&format!("{base}/view"), &Auth::None, json!({}))
            .await
            .status,
        StatusCode::NOT_FOUND,
        "members only"
    );
    app.post(&format!("{base}/view"), &ana.auth, json!({}))
        .await;
    assert_eq!(
        app.get(&format!("{base}/social"), &bob.auth).await.body["stats"]["views"],
        2
    );

    let mut tx = app.state().db().rw().begin().await.unwrap();
    una_social::index_text(
        &mut tx,
        app.state(),
        post,
        ana.profile_id,
        "Learning #Rust with #tokio",
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    let tagged = app.get("/api/v1/tags/rust/content", &bob.auth).await.body;
    assert_eq!(tagged["items"][0]["content_id"], post.to_string());
    assert_eq!(
        app.get("/api/v1/tags/rust/content", &Auth::None).await.body["items"],
        json!([])
    );

    assert_eq!(
        app.put(&format!("{base}/featured"), &bob.auth, json!({}))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.put(&format!("{base}/featured"), &admin.auth, json!({}))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get(&format!("{base}/social"), &bob.auth).await.body["featured"],
        true
    );
}

/// Across a block neither may comment on, reply to, react to, vote on or
/// favorite the other's items, nor list their comments or see their
/// reactions; both are answered as for an item that isn't there. The one
/// who blocks may still report what the other wrote, which the other may
/// not do back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn across_a_block_items_are_out_of_reach_but_reportable_by_the_blocker(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let anas = item(&app, &ana, Audience::Public).await;
    let bobs = item(&app, &bob, Audience::Public).await;
    let cyds = item(&app, &cyd, Audience::Public).await;
    // Both comment and react on cyd's item, and bob on ana's.
    let comment = |on: Id, who: &Member, body: &str| {
        let (app, auth, body) = (&app, who.auth.clone(), body.to_owned());
        async move {
            let reply = app
                .post(
                    &format!("/api/v1/content/{on}/comments"),
                    &auth,
                    json!({ "body": body }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
            reply.body["id"].as_str().unwrap().to_owned()
        }
    };
    let bobs_comment = comment(cyds, &bob, "Bob here").await;
    comment(cyds, &ana, "Ana here").await;
    let on_anas = comment(anas, &bob, "Hi ana").await;
    for who in [&ana, &bob] {
        let reply = app
            .put(
                &format!("/api/v1/content/{cyds}/reaction"),
                &who.auth,
                json!({ "kind": "like" }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }

    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);

    for (who, theirs) in [(&ana, bobs), (&bob, anas)] {
        let at = |rest: &str| format!("/api/v1/content/{theirs}{rest}");
        let tries = [
            app.post(&at("/comments"), &who.auth, json!({ "body": "x" }))
                .await,
            app.put(&at("/reaction"), &who.auth, json!({ "kind": "like" }))
                .await,
            app.put(&at("/vote"), &who.auth, json!({ "value": 1 }))
                .await,
            app.put(&at("/favorite"), &who.auth, json!({})).await,
            app.get(&at("/comments"), &who.auth).await,
            app.get(&at("/reactions"), &who.auth).await,
        ];
        for reply in tries {
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
        }
    }
    // Bob can't answer ana's comment under cyd's item; ana doesn't see his.
    let anas_comment = app
        .get(&format!("/api/v1/content/{cyds}/comments"), &ana.auth)
        .await;
    let bodies: Vec<&str> = anas_comment.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["body"].as_str().unwrap_or_default())
        .collect();
    assert!(!bodies.iter().any(|b| b.contains("Bob")), "{bodies:?}");
    let reply_to_bob = app
        .post(
            &format!("/api/v1/content/{cyds}/comments"),
            &ana.auth,
            json!({ "body": "x", "parent_id": bobs_comment }),
        )
        .await;
    assert_eq!(
        reply_to_bob.status,
        StatusCode::NOT_FOUND,
        "{}",
        reply_to_bob.body
    );
    // Who reacted to cyd's item: each sees itself, not the other.
    for (who, other) in [(&ana, &bob), (&bob, &ana)] {
        let people = app
            .get(&format!("/api/v1/content/{cyds}/reactions"), &who.auth)
            .await
            .body;
        let shown = people.to_string();
        assert!(!shown.contains(&other.profile_id.to_string()), "{shown}");
    }
    let everyone = app
        .get(&format!("/api/v1/content/{cyds}/reactions"), &cyd.auth)
        .await;
    assert_eq!(everyone.body["items"].as_array().unwrap().len(), 2);

    // Ana reports bob's item and his comment on hers; bob can't report hers.
    for target in [bobs.to_string(), on_anas] {
        let reported = app
            .post(
                &format!("/api/v1/content/{target}/report"),
                &ana.auth,
                json!({ "reason": "abuse" }),
            )
            .await;
        assert_eq!(reported.status, StatusCode::ACCEPTED, "{}", reported.body);
    }
    let back = app
        .post(
            &format!("/api/v1/content/{anas}/report"),
            &bob.auth,
            json!({ "reason": "abuse" }),
        )
        .await;
    assert_eq!(back.status, StatusCode::NOT_FOUND, "{}", back.body);
    // A third profile's view of everything is untouched.
    for theirs in [anas, bobs] {
        assert_eq!(
            app.get(&format!("/api/v1/content/{theirs}/comments"), &cyd.auth)
                .await
                .status,
            StatusCode::OK
        );
    }
}
