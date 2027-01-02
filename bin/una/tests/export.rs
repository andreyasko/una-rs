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

    // Tabs on both their pages, and a view each saved for themselves.
    for (who, name) in [(&ana, "Ana's logbook"), (&bob, "Bob's shelf")] {
        created(
            &app,
            &at(who, "tabs"),
            who,
            json!({ "name": name, "kind": "posts.list", "params": { "sort": "top" } }),
        )
        .await;
        created(
            &app,
            "/api/v1/me/saved-views",
            who,
            json!({ "path": "/posts", "name": format!("{name}, sorted"), "params": { "sort": "top" } }),
        )
        .await;
    }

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
        "agents.json",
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
        "payments.json",
        "people.json",
        "posts.json",
        "studio.json",
        "threads.json",
        "type_items.json",
        "views.json",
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
    let views = part("views.json");
    assert_eq!(
        views["profile_tabs"].as_array().unwrap().len(),
        1,
        "{views}"
    );
    let tab = &views["profile_tabs"][0];
    assert_eq!(tab["profile"], json!(ana.profile_id));
    assert_eq!(tab["name"], "Ana's logbook");
    assert_eq!(tab["shows"], "posts.list");
    assert_eq!(tab["params"], json!({ "sort": "top" }));
    assert_eq!(views["saved_views"].as_array().unwrap().len(), 1, "{views}");
    assert_eq!(views["saved_views"][0]["name"], "Ana's logbook, sorted");
    assert_eq!(views["saved_views"][0]["page"], "/posts");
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

    // What others sent her, as she saw it: Bob's reply to her (a direct
    // conversation keeps its history across his block), and Moe's opening
    // message in the group she left, sent while she was in it.
    let received: Vec<&str> = messages["received"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        received,
        ["Bob's private reply", "Moe's group"],
        "{messages}"
    );
    assert_eq!(messages["received"][0]["from"], json!(bob.profile_id));
    assert_eq!(messages["received"][0]["profile"], json!(ana.profile_id));

    // And nothing private of anyone else's.
    for theirs in [
        "Moe's secret room",
        "Bob's secret diary",
        "Bob's shelf",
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

/// `who`'s archive, asked for, built and downloaded.
async fn archive_of(app: &TestApp, who: &Member) -> std::collections::BTreeMap<String, String> {
    app.confirm(who).await;
    let asked = app.post("/api/v1/me/export", &who.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    app.kernel.run_pending().await.unwrap();
    let mine = app.get("/api/v1/me/export", &who.auth).await;
    let link = mine.body["export"]["download_url"]
        .as_str()
        .unwrap_or_else(|| panic!("{}", mine.body))
        .to_owned();
    let (status, _, bytes) = app.raw_as(&link, &who.auth).await;
    assert_eq!(status, StatusCode::OK);
    unzip(&bytes)
}

/// A published custom type, `boat`, whose fields hold a text, a list of
/// choices and another profile.
async fn boat_type(app: &TestApp, boss: &Member) {
    let draft = created(
        app,
        "/api/v1/admin/types",
        boss,
        json!({
            "type_key": "boat",
            "label_en": "Boat", "label_ru": "Лодка", "plural_en": "Boats", "plural_ru": "Лодки",
            "fields": [
                { "name": "berth", "label_en": "Berth", "label_ru": "Причал", "kind": "text", "slot": "text_slot_1" },
                { "name": "rig", "label_en": "Rig", "label_ru": "Парус", "kind": "select", "choices": ["sloop", "ketch"] },
                { "name": "skipper", "label_en": "Skipper", "label_ru": "Шкипер", "kind": "profile_ref" }
            ]
        }),
    )
    .await;
    let publish = format!("/api/v1/admin/types/{}/publish", id(&draft));
    created(app, &publish, boss, json!({ "digest": draft["digest"] })).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_card_leaves_out_is_in_the_kinds_own_part(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (boss, ana, bob) = (
        app.member("boss").await,
        app.member("ana").await,
        app.member("bob").await,
    );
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
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    boat_type(&app, &boss).await;

    // A boat each: what they filled in is in no card.
    let boat = |berth: &str, skipper: &Member| {
        json!({
            "title": format!("Boat at {berth}"),
            "summary": "For the summer",
            "data_json": json!({
                "berth": berth, "rig": "ketch", "skipper": skipper.profile_id,
            }).to_string(),
        })
    };
    let hers = created(&app, "/api/v1/types/boat/items", &ana, boat("Pier 9", &bob)).await;
    created(&app, "/api/v1/types/boat/items", &bob, boat("Pier 4", &ana)).await;

    // A post she corrected, and one of Bob's.
    for (who, was, is) in [
        (&ana, "Ana's first words", "Ana's second thoughts"),
        (&bob, "Bob's first words", "Bob's second thoughts"),
    ] {
        let post = created(
            &app,
            "/api/v1/posts",
            who,
            json!({ "title": "Harbour", "body_html": format!("<p>{was}</p>") }),
        )
        .await;
        let edited = app
            .patch(
                &format!("/api/v1/posts/{}", id(&post)),
                &who.auth,
                json!({ "body_html": format!("<p>{is}</p>"), "revision": post["revision"] }),
            )
            .await;
        assert!(edited.status.is_success(), "{}", edited.body);
    }

    // A discussion of Bob's that both have opened.
    let category = id(&created(
        &app,
        "/api/v1/admin/discussions/categories",
        &boss,
        json!({ "name": "Moorings", "slug": "moorings" }),
    )
    .await);
    let talk = id(&created(
        &app,
        "/api/v1/discussions",
        &bob,
        json!({ "title": "Tides", "body_html": "<p>When?</p>", "category_id": category }),
    )
    .await);
    for who in [&ana, &bob] {
        let read = app
            .put(
                &format!("/api/v1/discussions/{talk}/read"),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(read.status.is_success(), "{}", read.body);
    }

    // A thread of Ana's in Bob's group, edited once and answered.
    let group = id(&created(
        &app,
        "/api/v1/groups",
        &bob,
        json!({ "display_name": "Harbour crew" }),
    )
    .await);
    app.post(
        &format!("/api/v1/groups/{group}/membership"),
        &ana.auth,
        json!({}),
    )
    .await
    .assert_ok();
    let channel = json!({ "context_id": group, "slug": "plans", "name": "Plans" });
    let channel = id(&created(&app, "/api/v1/threads/channels", &bob, channel).await);
    let thread = id(&created(
        &app,
        &format!("/api/v1/threads/channels/{channel}/messages"),
        &ana,
        json!({ "body_html": "<p>Ana's plan</p>" }),
    )
    .await);
    app.patch(
        &format!("/api/v1/threads/messages/{thread}"),
        &ana.auth,
        json!({ "expected_revision": 1, "body_html": "<p>Ana's better plan</p>" }),
    )
    .await
    .assert_ok();
    created(
        &app,
        &format!("/api/v1/threads/messages/{thread}/replies"),
        &bob,
        json!({ "body_html": "<p>Bob's answer</p>" }),
    )
    .await;

    let files = archive_of(&app, &ana).await;
    let part = |name: &str| -> Value { serde_json::from_str(&files[name]).unwrap() };

    let messages = part("threads.json")["messages"].clone();
    assert_eq!(messages.as_array().unwrap().len(), 1, "{messages}");
    assert_eq!(messages[0]["id"], json!(thread));
    assert_eq!(messages[0]["in"], json!(group));
    assert_eq!(messages[0]["channel"], "Plans");
    let said: Vec<&Value> = messages[0]["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["body_html"])
        .collect();
    assert_eq!(said, ["<p>Ana's plan</p>", "<p>Ana's better plan</p>"]);

    let follows = part("threads.json")["follows"].clone();
    assert_eq!(follows["channels"], json!([]));
    assert_eq!(follows["threads"][0]["message"], json!(thread));
    assert_eq!(follows["threads"][0]["following"], true);
    assert_eq!(follows["threads"].as_array().unwrap().len(), 1, "{follows}");
    let read = part("threads.json")["follows"]["read"].clone();
    assert_eq!(read.as_array().unwrap().len(), 1, "{read}");
    assert_eq!(read[0]["thread"], json!(thread));
    assert!(read[0]["to"].is_string(), "{read}");

    let items = part("type_items.json")["items"].clone();
    assert_eq!(items.as_array().unwrap().len(), 1, "{items}");
    assert_eq!(items[0]["id"], hers["id"]);
    assert_eq!(items[0]["type"], "boat");
    assert_eq!(
        items[0]["fields"],
        json!({ "berth": "Pier 9", "rig": "ketch", "skipper": bob.profile_id })
    );
    // Whom a field names is named, as anyone the archive names is.
    let people = part("people.json");
    assert!(
        people
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == json!(bob.profile_id) && p["name"] == "bob"),
        "{people}"
    );

    let posts = part("posts.json");
    let earlier = posts["earlier_versions"].as_array().unwrap();
    assert_eq!(
        earlier.len(),
        1,
        "the one that stands isn't repeated: {posts}"
    );
    assert_eq!(earlier[0]["body_html"], "<p>Ana's first words</p>");
    assert_eq!(earlier[0]["editor"], json!(ana.profile_id));
    assert_eq!(
        posts["posts"][0]["body_html"],
        "<p>Ana's second thoughts</p>"
    );

    let read = part("discussions.json")["read"].clone();
    assert_eq!(read.as_array().unwrap().len(), 1, "{read}");
    assert_eq!(read[0]["discussion"], json!(talk));
    assert_eq!(read[0]["profile"], json!(ana.profile_id));

    // Hers is nobody else's: not Bob's boat, his words, or his drafts of
    // them.
    let everything: String = files.values().cloned().collect();
    for theirs in [
        "Pier 4",
        "Bob's first words",
        "Bob's second thoughts",
        "Bob's answer",
    ] {
        assert!(!everything.contains(theirs), "the export holds {theirs:?}");
    }

    // An admin's apps kept at hand are in the admin's, and in no one
    // else's.
    let kept = app
        .put(
            "/api/v1/admin/studio/bookmarks/settings",
            &boss.auth,
            json!({}),
        )
        .await;
    assert!(kept.status.is_success(), "{}", kept.body);
    assert_eq!(part("studio.json")["bookmarks"], json!([]));
    let studio: Value =
        serde_json::from_str(&archive_of(&app, &boss).await["studio.json"]).unwrap();
    assert_eq!(studio["bookmarks"][0]["app"], "settings", "{studio}");
}

/// Sends `text` to conversation `room` as `who`; the message's id.
async fn say(app: &TestApp, who: &Member, room: &str, text: &str) -> String {
    id(&created(
        app,
        &format!("/api/v1/conversations/{room}/messages"),
        who,
        json!({ "text": text }),
    )
    .await)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_others_sent_her_is_what_she_saw(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob, moe, cy) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
        app.member("cyril").await,
    );

    // Moe's group, which Ana joins late, clears, and leaves.
    let room = id(&created(
        &app,
        "/api/v1/conversations",
        &moe,
        json!({ "member_ids": [bob.profile_id, cy.profile_id], "text": "Said before Ana joined", "title": "Moe's room" }),
    )
    .await);
    let added = app
        .post(
            &format!("/api/v1/conversations/{room}/members"),
            &moe.auth,
            json!({ "profile_ids": [ana.profile_id] }),
        )
        .await;
    assert!(added.status.is_success(), "{}", added.body);
    say(&app, &bob, &room, "Said before Ana cleared").await;
    let cleared = app
        .post(
            &format!("/api/v1/conversations/{room}/clear"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(cleared.status.is_success(), "{}", cleared.body);
    let kept = say(&app, &bob, &room, "Said after Ana cleared").await;
    let taken_back = say(&app, &moe, &room, "Moe takes this back").await;
    let gone = app
        .delete(&format!("/api/v1/messages/{taken_back}"), &moe.auth)
        .await;
    assert!(gone.status.is_success(), "{}", gone.body);
    let changed = say(&app, &moe, &room, "Moe's words as Ana saw them").await;
    // In a group, those she blocks are hidden from her.
    let blocked = app
        .post(
            &format!("/api/v1/profiles/{}/block", cy.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(blocked.status.is_success(), "{}", blocked.body);
    say(&app, &cy, &room, "Cy, whom Ana blocks").await;
    // Her own words are in `written`, not again here.
    say(&app, &ana, &room, "Ana says goodbye").await;
    let left = app
        .delete(
            &format!("/api/v1/conversations/{room}/members/{}", ana.profile_id),
            &ana.auth,
        )
        .await;
    assert!(left.status.is_success(), "{}", left.body);
    say(&app, &bob, &room, "Said after Ana left").await;
    let edited = app
        .patch(
            &format!("/api/v1/messages/{changed}"),
            &moe.auth,
            json!({ "text": "Moe's words after Ana left" }),
        )
        .await;
    assert!(edited.status.is_success(), "{}", edited.body);

    let files = archive_of(&app, &ana).await;
    let everything: String = files.values().cloned().collect();
    let messages: Value = serde_json::from_str(&files["messages.json"]).unwrap();
    let received = messages["received"].as_array().unwrap();
    let ids: Vec<&str> = received.iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [&kept, &taken_back, &changed], "{messages}");
    assert_eq!(received[0]["text"], "Said after Ana cleared");
    assert_eq!(received[0]["from"], json!(bob.profile_id));
    assert_eq!(received[0]["conversation"], json!(room));
    assert_eq!(received[0]["edited_after_you_left"], false);
    // Deleted, as the placeholder she saw.
    assert_eq!(received[1]["deleted"], true);
    assert_eq!(received[1]["text"], Value::Null);
    assert_eq!(received[1]["body_html"], Value::Null);
    // Edited after she left: she never saw these words.
    assert_eq!(received[2]["edited_after_you_left"], true);
    assert_eq!(received[2]["text"], Value::Null);
    assert_eq!(received[2]["edited_at"], Value::Null);
    assert_eq!(messages["written"][0]["text"], "Ana says goodbye");

    for unseen in [
        "Said before Ana joined",
        "Said before Ana cleared",
        "Moe takes this back",
        "Cy, whom Ana blocks",
        "Said after Ana left",
        "Moe's words after Ana left",
        "Moe's room",
    ] {
        assert!(!everything.contains(unseen), "the export holds {unseen:?}");
    }
    // The authors are named as people.json names anyone.
    let people: Value = serde_json::from_str(&files["people.json"]).unwrap();
    for who in [&bob, &moe] {
        assert!(
            people
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["id"] == json!(who.profile_id)),
            "{people}"
        );
    }

    // Bob's archive holds what he saw: from the start, her words, and
    // what came after she left.
    let bobs = archive_of(&app, &bob).await;
    let his: Value = serde_json::from_str(&bobs["messages.json"]).unwrap();
    let texts: Vec<&str> = his["received"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["text"].as_str())
        .collect();
    for seen in [
        "Said before Ana joined",
        "Ana says goodbye",
        "Moe's words after Ana left",
        "Cy, whom Ana blocks",
    ] {
        assert!(texts.contains(&seen), "{seen:?} in {his}");
    }
    assert!(!texts.contains(&"Said after Ana left"), "his own: {his}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_notifications_she_received_as_her_list_shows_them(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let open = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's open post", "body_html": "<p>Open to all</p>" }),
    )
    .await);
    let hidden = id(&created(
        &app,
        "/api/v1/posts",
        &bob,
        json!({ "title": "Bob's post she can't see", "body_html": "<p>Only Bob</p>", "audience": "private" }),
    )
    .await);
    // More than a page of them about Bob's open post, read; then one about
    // the post she may not see, its data keeping a title, sent by email
    // too.
    let (ana_p, bob_p) = (ana.profile_id.get(), bob.profile_id.get());
    sqlx::query(
        "INSERT INTO notifications (id, recipient_id, kind, actor_id, object_id, group_key, last_event,
                                    created_at, updated_at, read_at)
         SELECT 900000 + n, $1, 'social.reacted', $2, $3, 'k' || n, n,
                now() - n * interval '1 minute', now() - n * interval '1 minute', now()
         FROM generate_series(1, 520) n",
    )
    .bind(ana_p)
    .bind(bob_p)
    .bind(open.parse::<i64>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r#"INSERT INTO notifications (id, recipient_id, kind, actor_id, object_id, data, group_key,
                                      last_event, channels)
           VALUES (990001, $1, 'discussions.reply', $2, $3,
                   '{"title": "A title kept from before"}', 'hidden', 1, 3)"#,
    )
    .bind(ana_p)
    .bind(bob_p)
    .bind(hidden.parse::<i64>().unwrap())
    .execute(&pool)
    .await
    .unwrap();
    // Bob's own notification stays his.
    sqlx::query(
        "INSERT INTO notifications (id, recipient_id, kind, actor_id, group_key, last_event)
         VALUES (990002, $1, 'graph.followed', $2, 'bob', 1)",
    )
    .bind(bob_p)
    .bind(ana_p)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;

    let files = archive_of(&app, &ana).await;
    let everything: String = files.values().cloned().collect();
    let part: Value = serde_json::from_str(&files["notifications.json"]).unwrap();
    let received = part["received"].as_array().unwrap();
    assert_eq!(received.len(), 521, "every one, across pages");
    let newest = &received[0];
    assert_eq!(newest["id"], "990001");
    assert_eq!(newest["kind"], "discussions.reply");
    assert_eq!(newest["item"], Value::Null, "{newest}");
    assert_eq!(newest["read"], false);
    assert_eq!(newest["channels"], json!(["app", "email"]));
    assert_eq!(newest["from"], json!(bob.profile_id));
    let reacted = &received[1];
    assert_eq!(reacted["kind"], "social.reacted");
    assert_eq!(reacted["read"], true);
    assert_eq!(reacted["item"]["id"], json!(open));
    assert_eq!(reacted["item"]["title"], "Bob's open post");
    assert_eq!(reacted["channels"], json!(["app"]));
    assert!(
        received
            .iter()
            .all(|n| n["profile"] == json!(ana.profile_id)),
        "only hers"
    );
    for unseen in [
        "Bob's post she can't see",
        "A title kept from before",
        "990002",
        hidden.as_str(),
    ] {
        assert!(!everything.contains(unseen), "the export holds {unseen:?}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn her_chats_with_agents_as_the_chat_shows_them(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob, helper) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("helper").await,
    );
    sqlx::query(
        "INSERT INTO agent_providers (id, name, kind, model) VALUES (1, 'Claude', 'anthropic', 'claude-test')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        r"INSERT INTO agents (id, name, provider_id, profile_id, session_token, instructions, active)
          VALUES (2, 'Helper', 1, $1, '\x00', 'The helper''s secret instructions', true)",
    )
    .bind(helper.profile_id.get())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO agent_threads (id, agent_id, account_id, title, turns)
         VALUES (10, 2, $1, 'Ana and the helper', 2), (11, 2, $2, 'Bob and the helper', 1)",
    )
    .bind(ana.account_id.get())
    .bind(bob.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    let turns = [
        (
            20,
            10,
            "user",
            json!({ "format": "anthropic", "messages": [
                { "role": "user", "content": "Ana asks the helper" }
            ] }),
        ),
        (
            21,
            10,
            "assistant",
            json!({ "format": "anthropic", "messages": [
                { "role": "assistant", "content": [
                    { "type": "tool_use", "id": "t1", "name": "search", "input": { "q": "a tool's question" } }
                ] },
                { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": "t1", "content": "What the tool saw as the helper" }
                ] },
                { "role": "assistant", "content": [{ "type": "text", "text": "The helper answers Ana" }] }
            ] }),
        ),
        (
            22,
            10,
            "assistant",
            json!({ "format": "openai", "messages": [
                { "role": "tool", "tool_call_id": "t2", "content": "What another tool saw" },
                { "role": "assistant", "content": "And says more" }
            ] }),
        ),
        (
            23,
            11,
            "user",
            json!({ "format": "anthropic", "messages": [
                { "role": "user", "content": "Bob asks the helper" }
            ] }),
        ),
    ];
    for (id, thread, role, content) in turns {
        sqlx::query(
            "INSERT INTO agent_messages (id, thread_id, role, content) VALUES ($1, $2, $3, $4)",
        )
        .bind(id as i64)
        .bind(thread as i64)
        .bind(role)
        .bind(content)
        .execute(&pool)
        .await
        .unwrap();
    }
    app.sync().await;

    let files = archive_of(&app, &ana).await;
    let everything: String = files.values().cloned().collect();
    let part: Value = serde_json::from_str(&files["agents.json"]).unwrap();
    let threads = part["threads"].as_array().unwrap();
    assert_eq!(threads.len(), 1, "{part}");
    assert_eq!(threads[0]["title"], "Ana and the helper");
    assert_eq!(threads[0]["agent"]["name"], "Helper");
    let said: Vec<(&str, &str)> = threads[0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["role"].as_str().unwrap(), m["text"].as_str().unwrap()))
        .collect();
    let expected = [
        ("user", "Ana asks the helper"),
        ("assistant", "The helper answers Ana"),
        ("assistant", "And says more"),
    ];
    assert_eq!(said, expected);
    for unseen in [
        "What the tool saw as the helper",
        "What another tool saw",
        "a tool's question",
        "secret instructions",
        "Bob asks the helper",
        "Bob and the helper",
    ] {
        assert!(!everything.contains(unseen), "the export holds {unseen:?}");
    }
    // As the chat shows it to her.
    let shown = app.get("/api/v1/agents/2/threads/10", &ana.auth).await;
    assert_eq!(shown.status, StatusCode::OK, "{}", shown.body);
    let texts: Vec<&str> = shown.body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    let expected: Vec<&str> = expected.iter().map(|(_, text)| *text).collect();
    assert_eq!(texts, expected);
}

/// `una make` refuses a module one of these names: its part of the export
/// would have the platform's, and the site wouldn't start.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_platforms_parts_are_the_ones_una_make_knows(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let sources = app.state().ext::<una_identity::export::ExportSources>();
    let mut parts: Vec<&str> = sources.all().iter().map(|s| s.name()).collect();
    parts.extend(["files", "manifest", "people"]);
    parts.sort_unstable();
    assert_eq!(parts, una_server::PLATFORM_EXPORTS);
    for (column, whereabouts) in una_testkit::guardrails::PLATFORM_EXPORT {
        match whereabouts {
            una_testkit::guardrails::Exported::In(part) => {
                assert!(parts.contains(part), "{column}: no part `{part}`");
            }
            una_testkit::guardrails::Exported::Out(why) => {
                assert!(!why.is_empty(), "{column} needs a word on why");
            }
        }
    }
}
