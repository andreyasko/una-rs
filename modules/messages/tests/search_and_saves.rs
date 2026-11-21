//! Finding messages and conversations, opening history at a message, and
//! saved messages.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_testkit::{Auth, Member, Reply, TestApp};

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
            Arc::new(una_messages::MessagesModule),
        ],
    )
    .await
}

/// A new conversation's id.
async fn conversation(
    app: &TestApp,
    who: &Member,
    with: &[&Member],
    title: Option<&str>,
) -> String {
    let mut body = json!({ "member_ids": with.iter().map(|m| m.profile_id).collect::<Vec<_>>() });
    if let Some(title) = title {
        body["title"] = json!(title);
    }
    let reply = app.post("/api/v1/conversations", &who.auth, body).await;
    assert!(reply.status.is_success(), "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Sends `text` and returns the message's id.
async fn say(app: &TestApp, who: &Member, conversation: &str, text: &str) -> String {
    let reply = app
        .post(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &who.auth,
            json!({ "text": text }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn search(app: &TestApp, who: &Member, conversation: &str, q: &str) -> Reply {
    app.get(
        &format!(
            "/api/v1/conversations/{conversation}/messages/search?q={}",
            encode(q)
        ),
        &who.auth,
    )
    .await
}

/// The texts `who` finds, newest first.
async fn found(app: &TestApp, who: &Member, conversation: &str, q: &str) -> Vec<String> {
    let reply = search(app, who, conversation, q).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    texts(&reply.body["items"])
}

fn texts(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap().to_owned())
        .collect()
}

fn encode(q: &str) -> String {
    q.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

async fn block(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
}

async fn leave(app: &TestApp, who: &Member, conversation: &str) {
    let reply = app
        .delete(&format!("/api/v1/conversations/{conversation}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}

async fn delete_message(app: &TestApp, who: &Member, message: &str) {
    let reply = app
        .delete(&format!("/api/v1/messages/{message}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}

/// The conversations `who` lists with `query`, by id.
async fn inbox(app: &TestApp, who: &Member, query: &str) -> Vec<String> {
    let reply = app
        .get(&format!("/api/v1/conversations{query}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_follows_sending_editing_and_deleting(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &id, "Meeting at the station").await;
    let edited = say(&app, &bob, &id, "Bring the blue umbrella").await;
    let gone = say(&app, &ana, &id, "The station is closed").await;
    // Elsewhere, not found here.
    let other = conversation(&app, &ana, &[&app.member("cyd").await], None).await;
    say(&app, &ana, &other, "Another station").await;

    assert_eq!(
        found(&app, &bob, &id, "station").await,
        ["The station is closed", "Meeting at the station"]
    );
    // Every word, each one's ending open, in any case.
    assert_eq!(
        found(&app, &bob, &id, "MEET stat").await,
        ["Meeting at the station"]
    );
    assert!(found(&app, &bob, &id, "meeting umbrella").await.is_empty());
    // What reads as an operator to Postgres is a word like another.
    for q in ["station & !closed", "o'clock", "back\\slash", "!!", "a:*|b"] {
        let reply = search(&app, &bob, &id, q).await;
        assert_eq!(reply.status, StatusCode::OK, "{q}: {}", reply.body);
    }
    assert_eq!(
        found(&app, &bob, &id, "station & !closed").await,
        ["The station is closed"]
    );

    let reply = app
        .patch(
            &format!("/api/v1/messages/{edited}"),
            &bob.auth,
            json!({ "text": "Bring the red raincoat" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(found(&app, &ana, &id, "umbrella").await.is_empty());
    assert_eq!(
        found(&app, &ana, &id, "raincoat").await,
        ["Bring the red raincoat"]
    );
    delete_message(&app, &ana, &gone).await;
    assert_eq!(
        found(&app, &ana, &id, "station").await,
        ["Meeting at the station"]
    );
    // A hit is the message as listMessages shows it.
    let hit = search(&app, &ana, &id, "raincoat").await;
    assert_eq!(hit.body["items"][0]["id"], edited.as_str());
    assert_eq!(hit.body["items"][0]["viewer"]["saved"], false);
    assert_eq!(
        hit.body["items"][0]["author"]["id"],
        bob.profile_id.to_string()
    );
    // The table holds only words of messages that have them.
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM message_search")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 3);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_pages_and_bounds_its_words(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob], None).await;
    for n in 0..5 {
        say(&app, &ana, &id, &format!("Note number {n}")).await;
    }
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut path = format!("/api/v1/conversations/{id}/messages/search?q=note&limit=2");
        if let Some(c) = &cursor {
            path.push_str(&format!("&cursor={c}"));
        }
        let reply = app.get(&path, &bob.auth).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        seen.extend(texts(&reply.body["items"]));
        match reply.body["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_owned()),
            None => break,
        }
    }
    assert_eq!(
        seen,
        (0..5)
            .rev()
            .map(|n| format!("Note number {n}"))
            .collect::<Vec<_>>()
    );
    for q in ["n", " n ", &"x".repeat(101)] {
        let reply = search(&app, &bob, &id, q).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{q}");
    }
    assert_eq!(
        search(&app, &bob, &id, &"x".repeat(100)).await.status,
        StatusCode::OK
    );
    let missing = app
        .get(
            &format!("/api/v1/conversations/{id}/messages/search"),
            &bob.auth,
        )
        .await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_current_members_search(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let group = conversation(&app, &ana, &[&bob, &cyd], Some("Plans")).await;
    say(&app, &ana, &group, "Secret plans").await;

    assert_eq!(
        app.get(
            &format!("/api/v1/conversations/{group}/messages/search?q=plans"),
            &Auth::None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    // Not a member, staff too: with the sensitive `messages.moderate` open
    // they may read the history (audited), never search it.
    app.grant(&dan, "moderator").await;
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "moderator",
            "messages.moderate",
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    app.confirm(&dan).await;
    let opened = app
        .post(
            "/api/v1/me/elevations",
            &dan.auth,
            json!({ "permission": "messages.moderate", "reason": "Abuse report 77 quotes this group" }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let staff = app
        .get(
            &format!("/api/v1/conversations/{group}/messages"),
            &dan.auth,
        )
        .await;
    assert_eq!(staff.status, StatusCode::OK, "{}", staff.body);
    assert_eq!(
        search(&app, &dan, &group, "plans").await.status,
        StatusCode::NOT_FOUND
    );
    // A member who left.
    leave(&app, &cyd, &group).await;
    assert_eq!(
        search(&app, &cyd, &group, "plans").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(found(&app, &bob, &group, "plans").await, ["Secret plans"]);
    // A conversation nobody has.
    let nowhere = Id::from_raw(7).to_string();
    assert_eq!(
        search(&app, &bob, &nowhere, "plans").await.status,
        StatusCode::NOT_FOUND
    );

    // A deleted direct conversation: its profile's deletion takes it.
    let direct = conversation(&app, &ana, &[&dan], None).await;
    say(&app, &ana, &direct, "Plans for two").await;
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(dan.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        search(&app, &ana, &direct, "plans").await.status,
        StatusCode::NOT_FOUND
    );
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM message_search WHERE conversation_id = $1")
            .bind(direct.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_hide_from_search_as_from_history(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    // In a group the blocker doesn't find what the blocked wrote.
    let group = conversation(&app, &cyd, &[&ana, &bob], Some("Lunch")).await;
    say(&app, &ana, &group, "Lunch at noon, says ana").await;
    say(&app, &cyd, &group, "Lunch at one, says cyd").await;
    block(&app, &bob, &ana).await;
    assert_eq!(
        found(&app, &bob, &group, "lunch").await,
        ["Lunch at one, says cyd"]
    );
    // The one blocked still finds the blocker's, and everyone else both.
    assert_eq!(found(&app, &ana, &group, "lunch").await.len(), 2);
    assert_eq!(found(&app, &cyd, &group, "lunch").await.len(), 2);

    // A direct conversation keeps its history across a block, searched
    // too, by both, and only its own.
    let dana = app.member("dana").await;
    let direct = conversation(&app, &dana, &[&ana], None).await;
    say(&app, &dana, &direct, "Lunch tomorrow?").await;
    say(&app, &ana, &direct, "Lunch sounds good").await;
    block(&app, &dana, &ana).await;
    for who in [&ana, &dana] {
        assert_eq!(
            found(&app, who, &direct, "lunch").await,
            ["Lunch sounds good", "Lunch tomorrow?"]
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn messages_from_before_search_are_indexed_in_runs(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob], None).await;
    let deleted = say(&app, &ana, &id, "Soon deleted").await;
    delete_message(&app, &ana, &deleted).await;
    // Messages as the migration found them: written before the trigger,
    // and more of them than one run takes.
    let before = una_messages::search::RUN_ROWS + 1_500;
    sqlx::query(
        "INSERT INTO messages (id, conversation_id, author_id, body_html, body_text)
         SELECT 1000000 + n, $1, $2, '', 'Old message ' || n || CASE WHEN n % 2 = 0 THEN ' even' ELSE '' END
         FROM generate_series(1, $3) AS n",
    )
    .bind(id.parse::<i64>().unwrap())
    .bind(ana.profile_id.get())
    .bind(before)
    .execute(&pool)
    .await
    .unwrap();
    // One without words, which isn't indexed.
    sqlx::query(
        "INSERT INTO messages (id, conversation_id, author_id, body_text) VALUES (999999, $1, $2, '')",
    )
    .bind(id.parse::<i64>().unwrap())
    .bind(ana.profile_id.get())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM message_search")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO message_search_backfill (until) SELECT max(id) FROM messages")
        .execute(&pool)
        .await
        .unwrap();
    // Written since: the trigger's, and left as it wrote it.
    let since = say(&app, &bob, &id, "Brand new even").await;
    let indexed = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM message_search")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(indexed().await, 1);

    // One run takes its share and hands over to the next: the one without
    // words, read first, and the oldest of the others.
    una_kernel::Job::run(
        una_messages::search::IndexSearch::default(),
        app.state().clone(),
    )
    .await
    .unwrap();
    assert_eq!(indexed().await, una_messages::search::RUN_ROWS);
    let queued: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'messages.index_search'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(queued, 1);
    // The rest, every run delivered twice.
    app.kernel.run_pending().await.unwrap();
    assert_eq!(indexed().await, 1 + before);
    let note: i64 = sqlx::query_scalar("SELECT count(*) FROM message_search_backfill")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(note, 0);
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'messages.index_search'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(left, 0);
    // Done, a run changes nothing.
    una_kernel::Job::run(
        una_messages::search::IndexSearch::default(),
        app.state().clone(),
    )
    .await
    .unwrap();
    assert_eq!(indexed().await, 1 + before);

    let reply = app
        .get(
            &format!("/api/v1/conversations/{id}/messages/search?q=even&limit=1"),
            &bob.auth,
        )
        .await;
    assert_eq!(reply.body["items"][0]["id"], since.as_str());
    let hits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM message_search WHERE document @@ message_search_query($1, 'even')",
    )
    .bind(id.parse::<i64>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(hits, before / 2 + 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_inbox_is_found_by_title_and_member_names(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let with_bob = conversation(&app, &ana, &[&bob], None).await;
    let hiking = conversation(&app, &ana, &[&cyd, &dan], Some("Hiking 100% fun")).await;
    let bobs_group = conversation(&app, &bob, &[&ana, &cyd], Some("Board games")).await;
    // Someone else's, with bob in it.
    let theirs = conversation(&app, &cyd, &[&bob], None).await;
    for id in [&with_bob, &hiking, &bobs_group] {
        say(&app, &ana, id, "Hello").await;
    }
    say(&app, &cyd, &theirs, "Hello").await;

    // A member's name or handle, any case; the viewer's own name finds
    // nothing more.
    assert_eq!(
        inbox(&app, &ana, "?q=BO").await,
        [bobs_group.clone(), with_bob.clone()]
    );
    assert_eq!(
        inbox(&app, &ana, "?q=cy").await,
        [bobs_group.clone(), hiking.clone()]
    );
    assert!(inbox(&app, &ana, "?q=ana").await.is_empty());
    // The title, with its characters as they are.
    assert_eq!(inbox(&app, &ana, "?q=hik").await, [hiking.as_str()]);
    assert_eq!(inbox(&app, &ana, "?q=100%25").await, [hiking.as_str()]);
    assert!(inbox(&app, &ana, "?q=%25%25").await.is_empty());
    assert!(inbox(&app, &ana, "?q=_").await.is_empty());
    // With a filter.
    let star = app
        .patch(
            &format!("/api/v1/conversations/{with_bob}"),
            &ana.auth,
            json!({ "starred": true }),
        )
        .await;
    assert_eq!(star.status, StatusCode::OK);
    assert_eq!(
        inbox(&app, &ana, "?q=bob&filter=starred").await,
        [with_bob.as_str()]
    );
    // Hidden and left conversations aren't listed.
    app.delete(&format!("/api/v1/conversations/{with_bob}"), &ana.auth)
        .await;
    leave(&app, &ana, &bobs_group).await;
    assert!(inbox(&app, &ana, "?q=bob").await.is_empty());
    // Bounds; a blank one lists everything.
    assert_eq!(inbox(&app, &ana, "?q=%20").await, [hiking.as_str()]);
    let long = app
        .get(
            &format!("/api/v1/conversations?q={}", "x".repeat(101)),
            &ana.auth,
        )
        .await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        app.get("/api/v1/conversations?q=bob", &Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

/// The ids of a page of messages, as listed.
async fn page(
    app: &TestApp,
    who: &Member,
    conversation: &str,
    query: &str,
) -> (Vec<String>, Option<String>) {
    let reply = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages?{query}"),
            &who.auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let ids = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_owned())
        .collect();
    (ids, reply.body["next_cursor"].as_str().map(str::to_owned))
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn history_opens_at_a_message_either_way(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let id = conversation(&app, &ana, &[&bob, &cyd], Some("Thread")).await;
    let mut said = Vec::new();
    for n in 0..9 {
        let who = if n % 3 == 2 { &cyd } else { &ana };
        said.push(say(&app, who, &id, &format!("Line {n}")).await);
    }
    let at = &said[4];

    // At the message and older, newest first.
    let (older, _) = page(&app, &bob, &id, &format!("from={at}&limit=3")).await;
    assert_eq!(older, [said[4].clone(), said[3].clone(), said[2].clone()]);
    // After it, oldest first, going on upward while more is sent.
    let (newer, cursor) = page(&app, &bob, &id, &format!("from={at}&order=newer&limit=2")).await;
    assert_eq!(newer, [said[5].clone(), said[6].clone()]);
    let cursor = cursor.unwrap();
    let later = say(&app, &ana, &id, "Line 9").await;
    let (next, cursor) = page(&app, &bob, &id, &format!("cursor={cursor}&limit=2")).await;
    assert_eq!(next, [said[7].clone(), said[8].clone()]);
    // The cursor goes the way its page went, whatever `order` says.
    let (last, end) = page(
        &app,
        &bob,
        &id,
        &format!("cursor={}&order=older&limit=2", cursor.unwrap()),
    )
    .await;
    assert_eq!(last, [later.as_str()]);
    assert_eq!(end, None);
    // And older pages go down to the first.
    let (_, cursor) = page(&app, &bob, &id, &format!("from={at}&limit=3")).await;
    let (rest, end) = page(
        &app,
        &bob,
        &id,
        &format!("cursor={}&limit=5", cursor.unwrap()),
    )
    .await;
    assert_eq!(rest, [said[1].clone(), said[0].clone()]);
    assert_eq!(end, None);
    // Newer without `from` starts at the first message.
    let (first, _) = page(&app, &bob, &id, "order=newer&limit=2").await;
    assert_eq!(first, [said[0].clone(), said[1].clone()]);

    // A group member who blocks cyd doesn't see cyd's, either way, and a
    // message of cyd's opens the history at its place all the same.
    block(&app, &bob, &cyd).await;
    let (around, _) = page(&app, &bob, &id, &format!("from={}&limit=2", said[5])).await;
    assert_eq!(around, [said[4].clone(), said[3].clone()]);
    let (after, _) = page(
        &app,
        &bob,
        &id,
        &format!("from={}&order=newer&limit=2", said[4]),
    )
    .await;
    assert_eq!(after, [said[6].clone(), said[7].clone()]);

    let wrong = app
        .get(
            &format!("/api/v1/conversations/{id}/messages?order=sideways"),
            &bob.auth,
        )
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST, "{}", wrong.body);
}

async fn one(app: &TestApp, who: &Member, message: &str) -> Reply {
    app.get(&format!("/api/v1/messages/{message}"), &who.auth)
        .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_message_is_read_by_those_who_see_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let group = conversation(&app, &ana, &[&bob, &cyd], Some("Crew")).await;
    let anas = say(&app, &ana, &group, "From ana").await;
    let reacted = app
        .put(
            &format!("/api/v1/messages/{anas}/reactions/%F0%9F%91%8D"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(reacted.status, StatusCode::NO_CONTENT);

    let reply = one(&app, &cyd, &anas).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["text"], "From ana");
    assert_eq!(
        reply.body["reactions"],
        json!([{ "emoji": "👍", "count": 1, "mine": false }])
    );
    assert_eq!(reply.body["viewer"]["can_delete"], false);
    // The owner may delete it.
    assert_eq!(
        one(&app, &ana, &anas).await.body["viewer"]["can_delete"],
        true
    );

    assert_eq!(
        app.get(&format!("/api/v1/messages/{anas}"), &Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    // Not a member, staff too; a message nobody has.
    app.grant(&dan, "moderator").await;
    assert_eq!(one(&app, &dan, &anas).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        one(&app, &bob, &Id::from_raw(7).to_string()).await.status,
        StatusCode::NOT_FOUND
    );
    // In a group, one by a profile the viewer blocks.
    block(&app, &bob, &ana).await;
    assert_eq!(one(&app, &bob, &anas).await.status, StatusCode::NOT_FOUND);
    // A member who left.
    leave(&app, &cyd, &group).await;
    assert_eq!(one(&app, &cyd, &anas).await.status, StatusCode::NOT_FOUND);
    // Deleted.
    delete_message(&app, &ana, &anas).await;
    assert_eq!(one(&app, &ana, &anas).await.status, StatusCode::NOT_FOUND);

    // A direct conversation is read across a block.
    let direct = conversation(&app, &cyd, &[&dan], None).await;
    let cyds = say(&app, &cyd, &direct, "Hi dan").await;
    block(&app, &dan, &cyd).await;
    for who in [&cyd, &dan] {
        assert_eq!(one(&app, who, &cyds).await.status, StatusCode::OK);
    }
}

async fn save(app: &TestApp, who: &Member, message: &str) -> Reply {
    app.put(
        &format!("/api/v1/messages/{message}/save"),
        &who.auth,
        json!({}),
    )
    .await
}

async fn unsave(app: &TestApp, who: &Member, message: &str) -> Reply {
    app.delete(&format!("/api/v1/messages/{message}/save"), &who.auth)
        .await
}

/// The texts of `who`'s saved messages, the latest saved first.
async fn saved(app: &TestApp, who: &Member, query: &str) -> Vec<String> {
    let reply = app
        .get(&format!("/api/v1/me/saved-messages{query}"), &who.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    texts(&reply.body["items"])
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_save_messages_and_take_them_back(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let direct = conversation(&app, &ana, &[&bob], None).await;
    let first = say(&app, &ana, &direct, "The address").await;
    let second = say(&app, &bob, &direct, "The time").await;
    let group = conversation(&app, &cyd, &[&bob], Some("Chores")).await;
    let third = say(&app, &cyd, &group, "The list").await;

    for message in [&first, &third, &second] {
        for _ in 0..2 {
            let reply = save(&app, &bob, message).await;
            assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
        }
    }
    assert_eq!(
        saved(&app, &bob, "").await,
        ["The time", "The list", "The address"]
    );
    // Only theirs.
    assert!(saved(&app, &ana, "").await.is_empty());
    // One conversation's.
    assert_eq!(
        saved(&app, &bob, &format!("?conversation_id={direct}")).await,
        ["The time", "The address"]
    );
    // Paged.
    let reply = app
        .get("/api/v1/me/saved-messages?limit=2", &bob.auth)
        .await;
    assert_eq!(texts(&reply.body["items"]), ["The time", "The list"]);
    let cursor = reply.body["next_cursor"].as_str().unwrap();
    let rest = app
        .get(
            &format!("/api/v1/me/saved-messages?limit=2&cursor={cursor}"),
            &bob.auth,
        )
        .await;
    assert_eq!(texts(&rest.body["items"]), ["The address"]);
    assert_eq!(rest.body["next_cursor"], Value::Null);

    // The viewer's mark, in history and alone.
    let history = app
        .get(
            &format!("/api/v1/conversations/{direct}/messages"),
            &bob.auth,
        )
        .await;
    let marks: Vec<(String, bool)> = history.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["text"].as_str().unwrap().to_owned(),
                m["viewer"]["saved"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        marks,
        [
            ("The time".to_owned(), true),
            ("The address".to_owned(), true)
        ]
    );
    let anas = app
        .get(&format!("/api/v1/messages/{first}"), &ana.auth)
        .await;
    assert_eq!(anas.body["viewer"]["saved"], false);

    // The conversations holding them.
    assert_eq!(
        inbox(&app, &bob, "?filter=saved").await,
        [group.clone(), direct.clone()]
    );
    assert!(inbox(&app, &ana, "?filter=saved").await.is_empty());

    for _ in 0..2 {
        let reply = unsave(&app, &bob, &second).await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    assert_eq!(saved(&app, &bob, "").await, ["The list", "The address"]);
    // Saving again puts it first.
    save(&app, &bob, &first).await;
    save(&app, &bob, &second).await;
    assert_eq!(
        saved(&app, &bob, "").await,
        ["The time", "The list", "The address"]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_current_members_save(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dan) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    let group = conversation(&app, &ana, &[&bob, &cyd], Some("Crew")).await;
    let message = say(&app, &ana, &group, "Keep this").await;

    for reply in [
        app.put(
            &format!("/api/v1/messages/{message}/save"),
            &Auth::None,
            json!({}),
        )
        .await,
        app.delete(&format!("/api/v1/messages/{message}/save"), &Auth::None)
            .await,
        app.get("/api/v1/me/saved-messages", &Auth::None).await,
    ] {
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    }
    app.grant(&dan, "moderator").await;
    for reply in [
        save(&app, &dan, &message).await,
        unsave(&app, &dan, &message).await,
        save(&app, &bob, &Id::from_raw(7).to_string()).await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    }
    // Saved, then left: gone from the list, back when they're back.
    save(&app, &cyd, &message).await;
    leave(&app, &cyd, &group).await;
    assert!(saved(&app, &cyd, "").await.is_empty());
    assert!(inbox(&app, &cyd, "?filter=saved").await.is_empty());
    for reply in [
        save(&app, &cyd, &message).await,
        unsave(&app, &cyd, &message).await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    }
    let back = app
        .post(
            &format!("/api/v1/conversations/{group}/members"),
            &ana.auth,
            json!({ "profile_ids": [cyd.profile_id] }),
        )
        .await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.body);
    assert_eq!(saved(&app, &cyd, "").await, ["Keep this"]);

    // A deleted message leaves every list it was saved in, and its saves go.
    save(&app, &bob, &message).await;
    delete_message(&app, &ana, &message).await;
    assert!(saved(&app, &bob, "").await.is_empty());
    assert!(saved(&app, &cyd, "").await.is_empty());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message_saves")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    for reply in [
        save(&app, &bob, &message).await,
        unsave(&app, &bob, &message).await,
    ] {
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    }

    // A deleted direct conversation takes its saves.
    let direct = conversation(&app, &bob, &[&dan], None).await;
    let hello = say(&app, &dan, &direct, "Hello bob").await;
    save(&app, &bob, &hello).await;
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(dan.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert!(saved(&app, &bob, "").await.is_empty());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message_saves")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(save(&app, &bob, &hello).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_and_saved_messages(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    // In a group, a saved message by someone the viewer blocks later isn't
    // listed, can't be saved, and can be taken back.
    let group = conversation(&app, &cyd, &[&ana, &bob], Some("Crew")).await;
    let anas = say(&app, &ana, &group, "From ana").await;
    let cyds = say(&app, &cyd, &group, "From cyd").await;
    save(&app, &bob, &anas).await;
    save(&app, &bob, &cyds).await;
    block(&app, &bob, &ana).await;
    assert_eq!(saved(&app, &bob, "").await, ["From cyd"]);
    assert_eq!(save(&app, &bob, &anas).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        unsave(&app, &bob, &cyds).await.status,
        StatusCode::NO_CONTENT
    );
    assert!(inbox(&app, &bob, "?filter=saved").await.is_empty());
    assert_eq!(
        unsave(&app, &bob, &anas).await.status,
        StatusCode::NO_CONTENT
    );
    // The one blocked still saves the blocker's.
    let bobs = say(&app, &bob, &group, "From bob").await;
    assert_eq!(save(&app, &ana, &bobs).await.status, StatusCode::NO_CONTENT);
    assert_eq!(saved(&app, &ana, "").await, ["From bob"]);

    // A direct conversation's history is read across a block: both save.
    let dan = app.member("dan").await;
    let direct = conversation(&app, &dan, &[&cyd], None).await;
    let dans = say(&app, &dan, &direct, "From dan").await;
    block(&app, &cyd, &dan).await;
    for who in [&cyd, &dan] {
        assert_eq!(save(&app, who, &dans).await.status, StatusCode::NO_CONTENT);
        assert_eq!(saved(&app, who, "").await, ["From dan"]);
    }
}

/// Messages written by SQL into `conversation`, by `author`, with ids from
/// `first` on: the trigger indexes them as it does any message.
async fn written(pool: &PgPool, conversation: &str, author: &Member, first: i64, texts: &[String]) {
    sqlx::query(
        "INSERT INTO messages (id, conversation_id, author_id, body_text)
         SELECT $1 + n - 1, $2, $3, t FROM unnest($4::text[]) WITH ORDINALITY AS w (t, n)",
    )
    .bind(first)
    .bind(conversation.parse::<i64>().unwrap())
    .bind(author.profile_id.get())
    .bind(texts)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_bounds_short_and_many_words(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &id, "x ray").await;
    say(&app, &ana, &id, "xenon lamp").await;
    let words = "alpha bravo charlie delta echo foxtrot golf hotel india juliet";
    say(&app, &ana, &id, words).await;
    // A word of one character matches only itself, not every word it
    // begins.
    assert_eq!(found(&app, &bob, &id, "x.").await, ["x ray"]);
    assert_eq!(found(&app, &bob, &id, "xe").await, ["xenon lamp"]);
    // Of more than ten words, the ten longest are looked for.
    assert_eq!(found(&app, &bob, &id, &format!("{words} q")).await, [words]);
    let many = "a b c d e f g h i j k l m n o p q r s t u v w x y z 1 2 3 4 5 6 7 8 9";
    assert!(found(&app, &bob, &id, many).await.is_empty());
    // The same words elsewhere are another conversation's.
    let other = conversation(&app, &ana, &[&app.member("cyd").await], None).await;
    say(&app, &ana, &other, "x ray again").await;
    assert_eq!(found(&app, &bob, &id, "x ray").await, ["x ray"]);
    // Control characters are refused, here and in the inbox.
    for q in ["ab\u{0}", "a\u{7}b"] {
        let reply = search(&app, &bob, &id, q).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        let reply = app
            .get(&format!("/api/v1/conversations?q={}", encode(q)), &bob.auth)
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_walks_a_conversation_for_a_common_word(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let group = conversation(&app, &ana, &[&bob, &cyd], Some("Busy")).await;
    // More messages with a word than a search reads one by one, some by a
    // profile bob blocks; a rarer word among them.
    let bodies: Vec<String> = (0..2_100)
        .map(|n| match n % 700 {
            0 => format!("common rare {n}"),
            _ => format!("common {n}"),
        })
        .collect();
    written(&pool, &group, &ana, 1_000_000, &bodies).await;
    let cyds: Vec<String> = (0..10).map(|n| format!("common by cyd {n}")).collect();
    written(&pool, &group, &cyd, 2_000_000, &cyds).await;
    block(&app, &bob, &cyd).await;

    let page = |cursor: Option<String>| {
        let app = &app;
        let bob = &bob;
        let group = &group;
        async move {
            let mut path =
                format!("/api/v1/conversations/{group}/messages/search?q=common&limit=4");
            if let Some(c) = cursor {
                path.push_str(&format!("&cursor={c}"));
            }
            let reply = app.get(&path, &bob.auth).await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
            (
                texts(&reply.body["items"]),
                reply.body["next_cursor"].as_str().map(str::to_owned),
            )
        }
    };
    let (first, cursor) = page(None).await;
    assert_eq!(
        first,
        ["common 2099", "common 2098", "common 2097", "common 2096"]
    );
    let (second, _) = page(cursor).await;
    assert_eq!(
        second,
        ["common 2095", "common 2094", "common 2093", "common 2092"]
    );
    // Cyd's are found by those who don't block cyd.
    assert_eq!(
        found(&app, &ana, &group, "common").await[0],
        "common by cyd 9"
    );
    // A rare word is found whatever the common ones around it.
    assert_eq!(
        found(&app, &bob, &group, "rare common").await,
        ["common rare 1400", "common rare 700", "common rare 0"]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_long_message_keeps_its_words_within_bounds(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = conversation(&app, &ana, &[&bob], None).await;
    // An imported message of over a megabyte of different words, which a
    // tsvector of them all couldn't hold: it's written, and the words of
    // its beginning found.
    let long: String = (0..70_000)
        .map(|n| format!("word{n:05}x{n}y{n}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert!(long.len() > 1 << 20);
    written(&pool, &id, &ana, 1_000_000, &[long]).await;
    let hits = found(&app, &bob, &id, "word00001x1y1").await;
    assert_eq!(hits.len(), 1);
    // As is one indexed by the job.
    sqlx::query("DELETE FROM message_search")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO message_search_backfill (until) SELECT max(id) FROM messages")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    una_kernel::Job::run(
        una_messages::search::IndexSearch::default(),
        app.state().clone(),
    )
    .await
    .unwrap();
    assert_eq!(found(&app, &bob, &id, "word00002x2y2").await.len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_hidden_conversation_keeps_its_saved_messages(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let direct = conversation(&app, &ana, &[&bob], None).await;
    let message = say(&app, &bob, &direct, "The code is 1234").await;
    assert_eq!(
        save(&app, &ana, &message).await.status,
        StatusCode::NO_CONTENT
    );
    let other = conversation(&app, &ana, &[&app.member("cyd").await], None).await;
    say(&app, &ana, &other, "Nothing saved here").await;
    let hidden = app
        .delete(&format!("/api/v1/conversations/{direct}"), &ana.auth)
        .await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT, "{}", hidden.body);
    assert_eq!(inbox(&app, &ana, "").await, [other]);
    // Both lists still have it: the saved message, and the conversation
    // holding it, hidden.
    assert_eq!(saved(&app, &ana, "").await, ["The code is 1234"]);
    let reply = app
        .get("/api/v1/conversations?filter=saved", &ana.auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["items"][0]["id"], direct.as_str());
    assert_eq!(reply.body["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        saved(&app, &ana, &format!("?conversation_id={direct}")).await,
        ["The code is 1234"]
    );
    // Found by name, as the inbox finds it.
    assert_eq!(inbox(&app, &ana, "?filter=saved&q=bob").await, [direct]);
    assert!(inbox(&app, &ana, "?filter=saved&q=cyd").await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_a_group_owner_deletes_others_messages(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let direct = conversation(&app, &ana, &[&bob], None).await;
    let bobs = say(&app, &bob, &direct, "Mine to delete").await;
    // An owner's role in a direct conversation, as SQL could leave it, is
    // no right to delete the other's messages.
    sqlx::query("UPDATE conversation_members SET role = 'owner' WHERE conversation_id = $1")
        .bind(direct.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let history = app
        .get(
            &format!("/api/v1/conversations/{direct}/messages"),
            &ana.auth,
        )
        .await;
    assert_eq!(history.body["items"][0]["viewer"]["can_delete"], false);
    let one = app
        .get(&format!("/api/v1/messages/{bobs}"), &ana.auth)
        .await;
    assert_eq!(one.body["viewer"]["can_delete"], false);
    assert_eq!(one.body["viewer"]["can_edit"], false);
    let mine = app
        .get(&format!("/api/v1/messages/{bobs}"), &bob.auth)
        .await;
    assert_eq!(mine.body["viewer"]["can_delete"], true);
    // A group's owner may.
    let group = conversation(&app, &ana, &[&bob, &app.member("cyd").await], Some("Team")).await;
    say(&app, &bob, &group, "In the group").await;
    let history = app
        .get(
            &format!("/api/v1/conversations/{group}/messages"),
            &ana.auth,
        )
        .await;
    assert_eq!(history.body["items"][0]["viewer"]["can_delete"], true);
}
