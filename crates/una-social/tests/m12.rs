//! Polls, link previews and the spam check.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_social::spam::Action;
use una_social::{LinkPreviewState, SpamSettings};
use una_testkit::{Auth, Member, TestApp};

fn modules() -> Vec<Arc<dyn una_kernel::Module>> {
    vec![
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
    ]
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, modules()).await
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn polls_count_one_vote_each(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let note = item(&app, &ana, Audience::Public).await;
    let add = format!("/api/v1/content/{note}/poll");
    let poll = json!({ "question": "Tea or coffee?", "options": ["Tea", "Coffee"], "hidden_results": true });

    // Only the author adds one, with 2 to 10 different answers.
    assert_eq!(
        app.post(&add, &bob.auth, poll.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.post(&add, &Auth::None, poll.clone()).await.status,
        StatusCode::UNAUTHORIZED
    );
    let bad = app
        .post(
            &add,
            &ana.auth,
            json!({ "question": "?", "options": ["Same", "same"] }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.body["errors"][0]["field"], "poll.options");
    let created = app.post(&add, &ana.auth, poll.clone()).await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(
        app.post(&add, &ana.auth, poll).await.code(),
        Some("poll_exists")
    );
    let id = created.body["id"].as_str().unwrap().to_owned();
    let tea = created.body["options"][0]["id"].clone();
    // The author sees counts of a poll with hidden results.
    assert_eq!(created.body["options"][0]["votes"], 0);

    let uri = format!("/api/v1/polls/{id}");
    let before = app.get(&uri, &bob.auth).await;
    assert_eq!(before.body["results_visible"], false);
    assert!(before.body["options"][0]["votes"].is_null());
    assert_eq!(before.body["viewer"]["can_vote"], true);
    assert!(app.get(&uri, &Auth::None).await.body["viewer"].is_null());

    let vote = format!("{uri}/vote");
    assert_eq!(
        app.put(&vote, &Auth::None, json!({ "option_id": tea }))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let other_poll_option = json!({ "option_id": note.to_string() });
    assert_eq!(
        app.put(&vote, &bob.auth, other_poll_option).await.body["errors"][0]["code"],
        "unknown_option"
    );
    let voted = app.put(&vote, &bob.auth, json!({ "option_id": tea })).await;
    assert_eq!(voted.status, StatusCode::OK, "{}", voted.body);
    assert_eq!(voted.body["results_visible"], true);
    assert_eq!(voted.body["options"][0]["votes"], 1);
    assert_eq!(voted.body["voters"], 1);
    assert_eq!(voted.body["viewer"]["voted"], tea);
    assert_eq!(voted.body["viewer"]["can_vote"], false);
    // Votes are final.
    let coffee = voted.body["options"][1]["id"].clone();
    assert_eq!(
        app.put(&vote, &bob.auth, json!({ "option_id": coffee }))
            .await
            .code(),
        Some("already_voted")
    );
    app.put(&vote, &cyd.auth, json!({ "option_id": coffee }))
        .await;
    let after = app.get(&uri, &ana.auth).await;
    assert_eq!(after.body["voters"], 2);
    assert_eq!(after.body["options"][1]["votes"], 1);

    // Polls follow their item's visibility.
    let private = item(&app, &ana, Audience::Private).await;
    let hidden = app
        .post(
            &format!("/api/v1/content/{private}/poll"),
            &ana.auth,
            json!({ "question": "Secret?", "options": ["Yes", "No"] }),
        )
        .await;
    let hidden_uri = format!("/api/v1/polls/{}", hidden.body["id"].as_str().unwrap());
    assert_eq!(
        app.get(&hidden_uri, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.put(
            &format!("{hidden_uri}/vote"),
            &bob.auth,
            json!({ "option_id": hidden.body["options"][0]["id"] })
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Only the author or staff delete it.
    assert_eq!(
        app.delete(&uri, &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&uri, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(app.get(&uri, &ana.auth).await.status, StatusCode::NOT_FOUND);
}

/// A tiny site with a page that has Open Graph tags and an image.
async fn serve_site() -> String {
    let png = {
        let mut bytes = Vec::new();
        let image = image::RgbImage::from_pixel(1_200, 630, image::Rgb([20, 120, 200]));
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let page = r#"<!doctype html><html><head><title>Ignored</title>
        <meta property="og:title" content="A &quot;fine&quot; page">
        <meta property="og:description" content="What it is about.">
        <meta property="og:site_name" content="Example">
        <meta property="og:image" content="/card.png"></head><body>Hi</body></html>"#;
    let router = axum::Router::new()
        .route(
            "/page",
            axum::routing::get(move || async move {
                (
                    [(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")],
                    page,
                )
            }),
        )
        .route(
            "/moved",
            axum::routing::get(|| async { axum::response::Redirect::temporary("/page") }),
        )
        .route(
            "/card.png",
            axum::routing::get(move || {
                let png = png.clone();
                async move { ([(axum::http::header::CONTENT_TYPE, "image/png")], png) }
            }),
        )
        .route(
            "/data.json",
            axum::routing::get(|| async { axum::Json(json!({ "not": "html" })) }),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    base
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn links_in_text_get_previews(pool: PgPool) {
    let app = TestApp::with_config(&pool, modules(), |config| {
        config.sections.insert(
            "link_previews".into(),
            json!({ "fetch": true, "allow_private_networks": true }),
        );
    })
    .await;
    let base = serve_site().await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let note = item(&app, &ana, Audience::Public).await;
    let state = app.state();
    let text = format!("Read {base}/moved, then {base}/data.json.");
    let mut tx = state.db().rw().begin().await.unwrap();
    una_social::index_text(&mut tx, state, note, ana.profile_id, &text)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.kernel.run_pending().await.unwrap();

    // The page that isn't HTML gets no preview.
    let links = una_social::links_for(state, &[note])
        .await
        .unwrap()
        .remove(&note)
        .unwrap();
    assert_eq!(links.len(), 1);
    let link = &links[0];
    assert_eq!(link.url, format!("{base}/moved"));
    assert_eq!(link.title, "A \"fine\" page");
    assert_eq!(link.description, "What it is about.");
    assert_eq!(link.site_name, "Example");
    let image = link.image.as_ref().unwrap();
    assert_eq!((image.width, image.height), (800, 420));
    let (status, headers, bytes) = app.raw(&image.path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "image/jpeg");
    assert!(
        headers["cache-control"]
            .to_str()
            .unwrap()
            .starts_with("public")
    );
    assert!(!bytes.is_empty());

    // Composing: a preview of any link, members only.
    let ask = json!({ "url": format!("{base}/page") });
    assert_eq!(
        app.post("/api/v1/link-previews", &Auth::None, ask.clone())
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let preview = app.post("/api/v1/link-previews", &bob.auth, ask).await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);
    assert_eq!(preview.body["state"], "ready");
    let bad = app
        .post(
            "/api/v1/link-previews",
            &bob.auth,
            json!({ "url": "file:///etc/passwd" }),
        )
        .await;
    assert_eq!(bad.body["errors"][0]["code"], "invalid_url");

    // Only the author removes a preview, and an edit keeps it removed.
    let hide = format!("/api/v1/content/{note}/links/{}", link.id);
    assert_eq!(
        app.delete(&hide, &bob.auth).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(&hide, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let mut tx = state.db().rw().begin().await.unwrap();
    una_social::index_text(
        &mut tx,
        state,
        note,
        ana.profile_id,
        &format!("Edited {text}"),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert!(
        !una_social::links_for(state, &[note])
            .await
            .unwrap()
            .contains_key(&note)
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn previews_never_reach_private_networks(pool: PgPool) {
    let app = TestApp::with_config(&pool, modules(), |config| {
        config
            .sections
            .insert("link_previews".into(), json!({ "fetch": true }));
    })
    .await;
    let base = serve_site().await;
    let ana = app.member("ana").await;
    let preview = app
        .post(
            "/api/v1/link-previews",
            &ana.auth,
            json!({ "url": format!("{base}/page") }),
        )
        .await;
    assert_eq!(preview.status, StatusCode::OK);
    assert_eq!(
        serde_json::from_value::<LinkPreviewState>(preview.body["state"].clone()).unwrap(),
        LinkPreviewState::Failed
    );
    assert!(preview.body["image"].is_null());
}

async fn comment(app: &TestApp, on: Id, who: &Member, body: &str) -> una_testkit::Reply {
    app.post(
        &format!("/api/v1/content/{on}/comments"),
        &who.auth,
        json!({ "body": body }),
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn spam_is_held_for_moderators(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("boss").await,
    );
    app.grant(&boss, "moderator").await;
    let note = item(&app, &ana, Audience::Public).await;
    let list = format!("/api/v1/content/{note}/comments");

    // A new account posting many links waits for review.
    let links = "see https://a.example/x https://b.example/y https://c.example/z";
    let held = comment(&app, note, &bob, links).await;
    assert_eq!(held.status, StatusCode::CREATED, "{}", held.body);
    let held_id = held.body["id"].as_str().unwrap().to_owned();
    let shown = app.get(&list, &ana.auth).await;
    assert!(shown.body["items"].as_array().unwrap().is_empty());
    let queue = app.get("/api/v1/moderation/pending", &boss.auth).await;
    assert_eq!(queue.body["items"][0]["id"], held_id.as_str());
    assert_eq!(queue.body["items"][0]["kind"], "comment");

    // Moderators decide; nobody else may.
    let decide = format!("/api/v1/moderation/content/{held_id}");
    assert_eq!(
        app.post(&decide, &bob.auth, json!({ "decision": "approve" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.post(&decide, &boss.auth, json!({ "decision": "approve" }))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.post(&decide, &boss.auth, json!({ "decision": "reject" }))
            .await
            .code(),
        Some("not_pending")
    );
    assert_eq!(
        app.get(&list, &ana.auth).await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Staff aren't checked.
    assert_eq!(
        app.get("/api/v1/moderation/pending", &boss.auth).await.body["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    comment(&app, note, &boss, links).await;
    assert!(
        app.get("/api/v1/moderation/pending", &boss.auth).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // The same text again and again: the fourth time is held.
    let same = "Great post, visit my profile for more great posts";
    for _ in 0..3 {
        assert_eq!(
            comment(&app, note, &ana, same).await.status,
            StatusCode::CREATED
        );
    }
    assert!(
        app.get("/api/v1/moderation/pending", &boss.auth).await.body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    comment(&app, note, &ana, same).await;
    let queue = app.get("/api/v1/moderation/pending", &boss.auth).await;
    assert_eq!(queue.body["items"].as_array().unwrap().len(), 1);

    // Sites can refuse instead, and block words.
    let settings = SpamSettings {
        action: Action::Refuse,
        blocked_words: vec!["cheap pills".into()],
        ..SpamSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let refused = comment(&app, note, &ana, "Buy CHEAP pills here").await;
    refused.assert_problem(StatusCode::FORBIDDEN, "spam");
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM spam_log WHERE verdict = 'refused'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(logged, 1);
    let allowed = comment(&app, note, &ana, "cheapest pillows").await;
    assert_eq!(allowed.status, StatusCode::CREATED);
    // An edit too, which leaves the text as it was; the log names what it
    // was of.
    let id = allowed.body["id"].as_str().unwrap();
    let edit = format!("/api/v1/comments/{id}");
    app.patch(&edit, &ana.auth, json!({ "body": "Now cheap pills" }))
        .await
        .assert_problem(StatusCode::FORBIDDEN, "spam");
    let body: String = sqlx::query_scalar("SELECT body FROM comments WHERE id = $1::bigint")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(body, "cheapest pillows");
    let of: Vec<Option<String>> = sqlx::query_scalar(
        "SELECT content_id::text FROM spam_log WHERE verdict = 'refused' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(of, [None, Some(id.to_owned())]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sign_ups_from_throwaway_addresses_are_refused(pool: PgPool) {
    let app = app(&pool).await;
    let register = |email: &str| {
        json!({
            "email": email,
            "password": "a long passphrase",
            "display_name": "Spammy",
            "client": "native",
        })
    };
    for email in ["x@mailinator.com", "x@sub.yopmail.com"] {
        let refused = app
            .post("/api/v1/auth/register", &Auth::None, register(email))
            .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{email}");
        assert_eq!(refused.body["errors"][0]["code"], "email_domain_blocked");
    }
    let settings = SpamSettings {
        blocked_email_domains: vec!["spam.example".into()],
        ..SpamSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let refused = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            register("a@spam.example"),
        )
        .await;
    assert_eq!(refused.body["errors"][0]["code"], "email_domain_blocked");
    // Domains from the refreshed public list, and their subdomains.
    sqlx::query("INSERT INTO spam_email_domains (domain) VALUES ('throwaway.example')")
        .execute(&pool)
        .await
        .unwrap();
    let refused = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            register("a@mx.throwaway.example"),
        )
        .await;
    assert_eq!(refused.body["errors"][0]["code"], "email_domain_blocked");
    let fine = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            register("a@fine.example"),
        )
        .await;
    assert_eq!(fine.status, StatusCode::CREATED, "{}", fine.body);
}
