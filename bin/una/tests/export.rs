//! What a member's export holds, across the modules
//! (docs/web-member-settings.md, S3): what they wrote, chose and marked,
//! the ties they are part of, who on the staff read what of theirs and
//! why, and nothing private of anyone else's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::io::{Cursor, Read};

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

async fn created(app: &TestApp, uri: &str, who: &Member, body: Value) -> Value {
    let reply = app.post(uri, &who.auth, body).await;
    assert!(reply.status.is_success(), "{uri}: {}", reply.body);
    reply.body
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

/// Everything in the archive, by name.
fn unzip(bytes: &[u8]) -> std::collections::BTreeMap<String, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let mut all = std::collections::BTreeMap::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let mut text = Vec::new();
        file.read_to_end(&mut text).unwrap();
        all.insert(
            file.name().unwrap().into_owned(),
            String::from_utf8_lossy(&text).into_owned(),
        );
    }
    all
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_export_holds_the_members_own_and_nothing_private_of_others(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    let at = |who: &Member, what: &str| format!("/api/v1/profiles/{}/{what}", who.profile_id);

    // Ana's own: a post, a comment on Bob's, a reaction, a report, a
    // follow, a mute, a message.
    let post = id(&created(
        &app,
        "/api/v1/posts",
        &ana,
        json!({ "title": "Ana's harbour", "body_html": "<p>The whole of Ana's post</p>" }),
    )
    .await);
    let bobs = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's open post", "body_html": "<p>Open to all</p>" }),
    )
    .await);
    let bobs_private = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's secret diary", "body_html": "<p>Nobody reads this</p>", "audience": "private" }),
    )
    .await);
    created(
        &app,
        &format!("/api/v1/content/{bobs}/comments"),
        &ana,
        json!({ "body": "Ana's comment on Bob's" }),
    )
    .await;
    let reacted = app
        .put(
            &format!("/api/v1/content/{bobs}/reaction"),
            &ana.auth,
            json!({ "kind": "like" }),
        )
        .await;
    assert!(reacted.status.is_success(), "{}", reacted.body);
    created(
        &app,
        &format!("/api/v1/content/{bobs}/report"),
        &ana,
        json!({ "reason": "spam", "note": "Ana's note to the moderators" }),
    )
    .await;
    assert!(
        app.post(&at(&bob, "follow"), &ana.auth, json!({}))
            .await
            .status
            .is_success()
    );
    assert!(
        app.post(&at(&mod_, "mute"), &ana.auth, json!({}))
            .await
            .status
            .is_success()
    );
    let conversation = id(&created(
        &app,
        "/api/v1/conversations",
        &ana,
        json!({ "member_ids": [bob.profile_id], "text": "Ana writes to Bob" }),
    )
    .await);
    // Bob's, which stay his: his reply, his block and mute of Ana, his
    // follow of someone else, his address.
    created(
        &app,
        &format!("/api/v1/conversations/{conversation}/messages"),
        &bob,
        json!({ "text": "Bob's private reply" }),
    )
    .await;
    assert!(
        app.post(&at(&mod_, "follow"), &bob.auth, json!({}))
            .await
            .status
            .is_success()
    );
    assert!(
        app.post(&at(&ana, "mute"), &bob.auth, json!({}))
            .await
            .status
            .is_success()
    );

    // A moderator reads Ana's conversation under an elevation, with a
    // reason: Ana's export says who and why.
    app.grant(&mod_, "moderator").await;
    app.elevate(&mod_, "moderator", "messages.moderate").await;
    let read = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &mod_.auth,
        )
        .await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    // Bob blocks Ana last: the block ends her follow, and is his alone.
    assert!(
        app.post(&at(&ana, "block"), &bob.auth, json!({}))
            .await
            .status
            .is_success()
    );

    // A group conversation Ana was in and left.
    let left = id(&created(
        &app,
        "/api/v1/conversations",
        &mod_,
        json!({ "member_ids": [ana.profile_id, bob.profile_id], "text": "Moe's group", "title": "Moe's secret room" }),
    )
    .await);
    let gone = app
        .delete(
            &format!("/api/v1/conversations/{left}/members/{}", ana.profile_id),
            &ana.auth,
        )
        .await;
    assert!(gone.status.is_success(), "{}", gone.body);

    app.confirm(&ana).await;
    let asked = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    app.kernel.run_pending().await.unwrap();
    let mine = app.get("/api/v1/me/export", &ana.auth).await;
    let link = mine.body["export"]["download_url"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, _, bytes) = app.raw_as(&link, &ana.auth).await;
    assert_eq!(status, StatusCode::OK);
    let files = unzip(&bytes);
    let everything: String = files.values().cloned().collect();
    let part = |name: &str| -> Value { serde_json::from_str(&files[name]).unwrap() };

    for name in [
        "account.json",
        "audit.json",
        "content.json",
        "discussions.json",
        "albums.json",
        "events.json",
        "file_items.json",
        "graph.json",
        "groups.json",
        "manifest.json",
        "media.json",
        "messages.json",
        "notifications.json",
        "people.json",
        "posts.json",
    ] {
        assert!(files.contains_key(name), "{name} in {:?}", files.keys());
    }

    // What she wrote, whole.
    let content = part("content.json");
    let items = content["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{content}");
    assert_eq!(items[0]["id"], json!(post));
    assert_eq!(items[0]["title"], "Ana's harbour");
    assert!(
        part("posts.json")["posts"][0]["body_html"]
            .as_str()
            .unwrap()
            .contains("The whole of Ana's post")
    );
    assert_eq!(content["comments"][0]["on"], json!(bobs));
    assert_eq!(content["comments"][0]["body"], "Ana's comment on Bob's");
    assert_eq!(content["reactions"][0]["on"], json!(bobs));
    assert_eq!(
        content["reports"][0]["note"],
        "Ana's note to the moderators"
    );
    let messages = part("messages.json");
    assert_eq!(messages["written"].as_array().unwrap().len(), 1);
    assert_eq!(messages["written"][0]["text"], "Ana writes to Bob");
    assert_eq!(messages["conversations"][0]["id"], json!(conversation));

    // Her ties: whom she mutes; not Bob's mute or block of her, nor whom
    // Bob follows.
    let graph = part("graph.json");
    assert_eq!(graph["muted"].as_array().unwrap().len(), 1, "{graph}");
    assert_eq!(graph["muted"][0]["muted"], json!(mod_.profile_id));
    assert_eq!(graph["blocked"], json!([]));
    assert!(graph["followers"].as_array().unwrap().is_empty(), "{graph}");

    // Who read what of hers, and why; the moderator by name, not address.
    let audit = part("audit.json");
    let reads: Vec<&Value> = audit["about_you"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["action"] == "elevation.read")
        .collect();
    assert_eq!(reads.len(), 1, "{audit}");
    assert_eq!(reads[0]["by"], "staff");
    assert_eq!(reads[0]["staff"]["name"], "moe");
    assert_eq!(reads[0]["permission"], "messages.moderate");
    assert_eq!(reads[0]["reason"], "A test reads past an audience");
    assert_eq!(reads[0]["ip"], Value::Null);

    // The people named, by name where any member may see them, but not
    // one who blocks her: the app hides him from her.
    let people = part("people.json");
    let named = |who: &Member| {
        people
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == json!(who.profile_id))
            .cloned()
            .unwrap()
    };
    assert_eq!(named(&mod_)["name"], "moe", "{people}");
    assert_eq!(named(&bob)["shown"], false, "{people}");
    assert!(named(&bob).get("name").is_none());

    // A conversation she left keeps only its kind and her dates: who is
    // there now, and what it's called, are no longer hers to see.
    let was_in = messages["conversations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == json!(left))
        .unwrap();
    assert!(was_in["left_at"].is_string(), "{was_in}");
    assert_eq!(was_in["title"], Value::Null);
    assert_eq!(was_in["members"], json!([]));

    // And nothing private of anyone else's.
    for theirs in [
        "Bob's private reply",
        "Moe's secret room",
        "Moe's group",
        "Bob's secret diary",
        "Nobody reads this",
        "bob@example.com",
        "moe@example.com",
        &bobs_private,
    ] {
        assert!(!everything.contains(theirs), "the export holds {theirs:?}");
    }
    for secret in ["password_hash", "token_hash", "secret_enc", "code_hash"] {
        assert!(!everything.contains(secret), "the export names {secret}");
    }
}
