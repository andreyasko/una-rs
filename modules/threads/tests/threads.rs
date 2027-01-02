//! Threads as the people of a group use them: channels, messages answered at
//! any depth, edits that keep what was said, and what deleting leaves.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use support::{World, id_of, said, world};

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_channels_are_its_admins_to_make(pool: PgPool) {
    let w = world(&pool, "closed").await;
    // The channel every test starts with is `general`.
    w.open(
        "plans",
        json!({ "position": 1, "purpose": "  What we do next  " }),
    )
    .await;
    for who in [&w.ann, &w.moderator] {
        w.make(who, "mine", json!({}))
            .await
            .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
        w.change(who, &w.channel, json!({ "name": "Mine" }))
            .await
            .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    }
    w.make(&w.owner, "plans", json!({}))
        .await
        .assert_problem(StatusCode::CONFLICT, "slug_taken");
    for bad in [
        json!({ "slug": "Not a slug" }),
        json!({ "slug": "-dash" }),
        json!({ "name": "  " }),
        json!({ "position": -1 }),
        json!({ "purpose": "x".repeat(501) }),
        // Only a public group's can be.
        json!({ "readers": "everyone" }),
    ] {
        w.make(&w.owner, "other", bad)
            .await
            .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    }
    // A person isn't a group, not even to themself.
    let mine = json!({ "context_id": w.ann.profile_id });
    w.make(&w.ann, "other", mine)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");

    let path = format!("/api/v1/threads/channels?context_id={}", w.group);
    let list = w.app.get(&path, &w.ann.auth).await;
    let names: Vec<&Value> = list.assert_page_len(2).iter().map(|c| &c["slug"]).collect();
    assert_eq!(names, ["general", "plans"]);
    let plans = &list.body["items"][1];
    assert_eq!(plans["purpose"], "What we do next");
    assert_eq!(
        plans["viewer"],
        json!({ "can_start": true, "can_reply": true, "can_manage": false, "following": false })
    );
    // A page at a time, in the same order.
    let first = w.app.get(&format!("{path}&limit=1"), &w.owner.auth).await;
    let cursor = first.next_cursor().unwrap().to_owned();
    let next = w
        .app
        .get(&format!("{path}&limit=1&cursor={cursor}"), &w.owner.auth)
        .await;
    assert_eq!(next.assert_page_len(1)[0]["slug"], "plans");
    assert_eq!(next.body["items"][0]["viewer"]["can_manage"], true);
    assert_eq!(next.next_cursor(), None);
    w.settings(json!({ "max_channels": 2 })).await;
    w.make(&w.owner, "third", json!({}))
        .await
        .assert_problem(StatusCode::CONFLICT, "channel_limit");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_reply_heads_a_thread_of_its_own(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let first = w.says(&w.ann, "<p>first</p>").await;
    let second = w.says(&w.ben, "<p>second</p>").await;
    let reply = w.replies(&w.ben, &first, "<p>a reply</p>").await;
    let deeper = w.replies(&w.ann, &reply, "<p>deeper</p>").await;
    let beside = w.replies(&w.ann, &first, "<p>beside</p>").await;

    // Direct replies are counted, not those further down.
    let list = w.threads(&w.ben.auth, "").await;
    assert_eq!(said(&list.body), ["<p>second</p>", "<p>first</p>"]);
    assert_eq!(list.body["items"][1]["replies"], 2);
    assert_eq!(list.body["items"][1]["depth"], 0);
    let under = w.under(&w.ben.auth, &first).await;
    assert_eq!(said(&under.body), ["<p>a reply</p>", "<p>beside</p>"]);
    assert_eq!(under.body["items"][0]["replies"], 1);
    assert_eq!(
        said(&w.under(&w.ben.auth, &reply).await.body),
        ["<p>deeper</p>"]
    );

    // One opened by itself says where it is.
    let opened = w.message(&w.ben.auth, &deeper).await;
    let opened = opened.assert_ok();
    assert_eq!(opened["message"]["body_html"], "<p>deeper</p>");
    assert_eq!(opened["message"]["author"]["handle"], "ann");
    assert_eq!(opened["parent_id"], json!(reply));
    assert_eq!(opened["root_id"], json!(first));
    assert_eq!(opened["depth"], 2);
    assert_eq!(opened["channel"]["slug"], "general");
    let above: Vec<&Value> = opened["ancestors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| &m["id"])
        .collect();
    assert_eq!(above, [&json!(first), &json!(reply)]);

    // A reply, however deep, brings its thread up; started later is still
    // newest.
    let ids = |list: &Value| -> Vec<String> {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(id_of)
            .collect()
    };
    let active = w.threads(&w.ben.auth, "?sort=active").await;
    assert_eq!(ids(&active.body), [first.clone(), second.clone()]);
    w.replies(&w.ben, &second, "<p>bump</p>").await;
    let page = w.threads(&w.ben.auth, "?sort=active&limit=1").await;
    assert_eq!(ids(&page.body), std::slice::from_ref(&second));
    let cursor = page.next_cursor().unwrap();
    let next = w
        .threads(
            &w.ben.auth,
            &format!("?sort=active&limit=1&cursor={cursor}"),
        )
        .await;
    assert_eq!(ids(&next.body), std::slice::from_ref(&first));
    w.threads(&w.ben.auth, &format!("?cursor={cursor}"))
        .await
        .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");

    // As deep as the site lets it.
    w.settings(json!({ "max_depth": 2 })).await;
    w.answer(&w.ben, &deeper, "<p>too deep</p>")
        .await
        .assert_problem(StatusCode::CONFLICT, "thread_too_deep");
    w.replies(&w.ben, &beside, "<p>not here</p>").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_keeps_what_was_said(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let id = w.says(&w.ann, "<p>one</p>").await;
    let edited = w
        .edit(
            &w.ann,
            &id,
            json!({ "expected_revision": 1, "body_html": "<p>two</p>" }),
        )
        .await;
    let message = &edited.assert_ok()["message"];
    assert_eq!(message["revision"], 2);
    assert!(message["edited_at"].is_string());
    // Made from what it said before: refused, and nothing is lost.
    w.edit(
        &w.ann,
        &id,
        json!({ "expected_revision": 1, "body_html": "<p>mine</p>" }),
    )
    .await
    .assert_problem(StatusCode::CONFLICT, "revision_conflict");
    // Nothing changed, nothing kept.
    let same = w
        .edit(
            &w.ann,
            &id,
            json!({ "expected_revision": 2, "body_html": "<p>two</p>" }),
        )
        .await;
    assert_eq!(same.assert_ok()["message"]["revision"], 2);
    w.edit(
        &w.ann,
        &id,
        json!({ "expected_revision": 2, "body_html": " " }),
    )
    .await
    .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");

    // Whoever reads the message reads what it said.
    let path = format!("/api/v1/threads/messages/{id}/revisions");
    let kept = w.app.get(&path, &w.ben.auth).await;
    let kept = kept.assert_page_len(2);
    assert_eq!(kept[0]["body_html"], "<p>two</p>");
    assert_eq!(kept[1]["body_html"], "<p>one</p>");
    assert_eq!(kept[1]["edited_by"]["handle"], "ann");
    w.app
        .get(&path, &w.outsider.auth)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");

    // Another member's isn't theirs to edit, nor the group moderator's.
    for who in [&w.ben, &w.moderator] {
        w.edit(
            who,
            &id,
            json!({ "expected_revision": 2, "body_html": "<p>no</p>" }),
        )
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    }
    // Gone with the message, though its history was there.
    w.delete(&w.ann, &id)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    for who in [&w.ann, &w.ben] {
        w.app
            .get(&path, &who.auth)
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_edits_at_once_dont_overwrite_each_other(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let id = w.says(&w.ann, "<p>one</p>").await;
    let edit = |text: &str| json!({ "expected_revision": 1, "body_html": text });
    let (a, b) = tokio::join!(
        w.edit(&w.ann, &id, edit("<p>a</p>")),
        w.edit(&w.ann, &id, edit("<p>b</p>")),
    );
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CONFLICT]);
}

fn png(shade: u8) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_revision_shows_the_uploads_it_had(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let mut uploads = Vec::new();
    for shade in [10, 20, 30] {
        let up = w.app.upload(&w.ann.auth, "a.png", &png(shade)).await;
        uploads.push(id_of(&up.body));
    }
    let [one, two, three] = &uploads[..] else {
        panic!()
    };
    let shown = |body: &Value| -> Vec<String> {
        body["media"]
            .as_array()
            .unwrap()
            .iter()
            .map(id_of)
            .collect()
    };
    let messages = format!("/api/v1/threads/channels/{}/messages", w.channel);
    // Pictures alone say enough; nothing at all doesn't.
    w.app
        .post(&messages, &w.ann.auth, json!({}))
        .await
        .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    // Someone else's upload isn't there to use.
    w.app
        .post(&messages, &w.ben.auth, json!({ "media_ids": [one] }))
        .await
        .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    let made = w
        .app
        .post(&messages, &w.ann.auth, json!({ "media_ids": [two, one] }))
        .await;
    made.assert_status(StatusCode::CREATED);
    assert_eq!(shown(&made.body["message"]), [two.clone(), one.clone()]);
    let id = id_of(&made.body);
    let edited = w
        .edit(
            &w.ann,
            &id,
            json!({ "expected_revision": 1, "media_ids": [three, two] }),
        )
        .await;
    assert_eq!(
        shown(&edited.assert_ok()["message"]),
        [three.clone(), two.clone()]
    );
    let kept = w
        .app
        .get(
            &format!("/api/v1/threads/messages/{id}/revisions"),
            &w.ben.auth,
        )
        .await;
    assert_eq!(
        shown(&kept.assert_page_len(2)[1]),
        [two.clone(), one.clone()]
    );
    w.edit(
        &w.ann,
        &id,
        json!({ "expected_revision": 2, "media_ids": [] }),
    )
    .await
    .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    w.settings(json!({ "max_media": 1 })).await;
    w.edit(
        &w.ann,
        &id,
        json!({ "expected_revision": 2, "media_ids": [one, two] }),
    )
    .await
    .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
}

/// Deleting a message takes what it said and leaves its place while replies
/// are under it, and the counts above follow.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_message_leaves_its_replies(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "<p>root</p>").await;
    let middle = w.replies(&w.ben, &root, "<p>middle</p>").await;
    let leaf = w.replies(&w.ann, &middle, "<p>leaf</p>").await;
    let other = w.replies(&w.ann, &root, "<p>other</p>").await;

    w.delete(&w.ben, &middle)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.count(&root).await, 2);
    let under = w.under(&w.owner.auth, &root).await;
    assert_eq!(said(&under.body), ["-", "<p>other</p>"]);
    assert_eq!(under.body["items"][0]["message"], Value::Null);
    assert_eq!(under.body["items"][0]["replies"], 1);
    let place = w.message(&w.ben.auth, &middle).await;
    assert_eq!(place.assert_ok()["message"], Value::Null);
    let opened = w.message(&w.ben.auth, &leaf).await;
    assert_eq!(opened.assert_ok()["ancestors"][1]["message"], Value::Null);
    // It answers nobody any more.
    w.answer(&w.ann, &middle, "<p>late</p>")
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");

    // Its last reply goes, and the place with it.
    w.delete(&w.ann, &leaf)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.count(&root).await, 1);
    assert_eq!(
        said(&w.under(&w.ben.auth, &root).await.body),
        ["<p>other</p>"]
    );
    w.message(&w.ben.auth, &middle)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");

    // The one that started it, with a reply left: listed without its words.
    w.delete(&w.ann, &root)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(said(&w.threads(&w.ben.auth, "").await.body), ["-"]);
    w.delete(&w.ann, &other)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    w.threads(&w.ben.auth, "").await.assert_page_len(0);
}

/// Each count is what is there, whatever order messages came and went in,
/// two at a time.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn counts_hold_under_changes_at_once(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let a = w.replies(&w.ann, &root, "a").await;
    let b = w.replies(&w.ben, &root, "b").await;
    let (a1, b1, _, gone) = tokio::join!(
        w.answer(&w.ben, &a, "a1"),
        w.answer(&w.ann, &b, "b1"),
        w.answer(&w.owner, &root, "c"),
        w.delete(&w.ann, &a),
    );
    gone.assert_status(StatusCode::NO_CONTENT);
    // Answered before it was deleted, or not at all.
    if a1.status == StatusCode::CREATED {
        w.delete(&w.ben, &id_of(&a1.body)).await;
    }
    w.delete(&w.ann, &id_of(&b1.body)).await;
    check_counts(&w).await;
    assert_eq!(w.count(&root).await, 2);
}

/// Every place's count and flag, worked out again from the items.
async fn check_counts(w: &World) {
    let wrong: Vec<(i64, i32, i64)> = sqlx::query_as(
        "WITH RECURSIVE there AS (
             SELECT m.id, m.parent_id FROM thread_messages m JOIN content c ON c.id = m.content_id
             WHERE c.state = 'published' AND c.moderation = 'approved'
             UNION
             SELECT p.id, p.parent_id FROM thread_messages p JOIN there t ON t.parent_id = p.id
         )
         SELECT m.id, m.replies, count(t.id) FROM thread_messages m LEFT JOIN there t ON t.parent_id = m.id
         GROUP BY m.id HAVING m.replies <> count(t.id)",
    )
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert_eq!(wrong, []);
}

/// What the group's channels hold goes with it, and nothing in them is left
/// without its place or its item.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_group_takes_its_channels(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let follow = format!("/api/v1/threads/channels/{}/follow", w.channel);
    w.app
        .put(&follow, &w.ann.auth, json!({}))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let reply = w.replies(&w.ben, &root, "reply").await;
    w.replies(&w.ann, &reply, "deeper").await;
    w.delete(&w.ben, &reply).await;
    for _ in 0..3 {
        w.replies(&w.ben, &root, "one of several").await;
    }
    w.app.kernel.run_pending().await.unwrap();
    w.app
        .delete(&format!("/api/v1/groups/{}", w.group), &w.owner.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    // At once, before anything is removed.
    w.message(&w.ben.auth, &root)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
    for who in [&w.owner, &w.ann] {
        w.threads(&who.auth, "")
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
        w.start(who, &w.channel, "late")
            .await
            .assert_problem(StatusCode::NOT_FOUND, "not_found");
    }
    for _ in 0..2 {
        w.app.kernel.run_pending().await.unwrap();
        w.app.travel(std::time::Duration::from_mins(1)).await;
    }
    w.app.kernel.run_pending().await.unwrap();
    let left: (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM content WHERE gate = 'threads'), (SELECT count(*) FROM thread_messages),
                (SELECT count(*) FROM thread_follows), (SELECT count(*) FROM thread_channel_follows),
                (SELECT count(*) FROM thread_channels),
                (SELECT count(*) FROM profiles WHERE kind = 'group')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, (0, 0, 0, 0, 0, 0));
}

/// A message a moderator has yet to approve is its author's alone, counts
/// for nothing and takes no replies; approved, it is there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_held_message_waits_for_a_moderator(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    w.settings(json!({ "review_new": true })).await;
    w.app.grant(&w.outsider, "moderator").await;
    let held = w.replies(&w.ben, &root, "<p>held</p>").await;
    assert_eq!(w.count(&root).await, 0);
    assert_eq!(
        said(&w.under(&w.ben.auth, &root).await.body),
        ["<p>held</p>"]
    );
    let mine = w.message(&w.ben.auth, &held).await;
    assert_eq!(mine.assert_ok()["message"]["moderation"], "pending");
    w.under(&w.ann.auth, &root).await.assert_page_len(0);
    w.message(&w.ann.auth, &held)
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
    w.answer(&w.ben, &held, "more")
        .await
        .assert_problem(StatusCode::CONFLICT, "message_under_review");

    let waiting = w
        .app
        .get("/api/v1/moderation/pending", &w.outsider.auth)
        .await;
    assert_eq!(waiting.assert_page_len(1)[0]["kind"], "thread_message");
    w.app
        .post(
            &format!("/api/v1/moderation/content/{held}"),
            &w.outsider.auth,
            json!({ "decision": "approve" }),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.count(&root).await, 1);
    assert_eq!(
        said(&w.under(&w.ann.auth, &root).await.body),
        ["<p>held</p>"]
    );
    let posted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox WHERE event_type = 'threads.message_posted' AND payload->>'message_id' = $1",
    )
    .bind(&held)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(posted, 1);
    check_counts(&w).await;
}

/// Someone who has their profile erased with what they wrote leaves the
/// conversation others had, without a word of theirs.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erased_author_leaves_places_and_no_words(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let theirs = w.replies(&w.ben, &root, "words of ben").await;
    w.edit(
        &w.ben,
        &theirs,
        json!({ "expected_revision": 1, "body_html": "other words of ben" }),
    )
    .await
    .assert_ok();
    let answer = w.replies(&w.ann, &theirs, "answer").await;
    w.replies(&w.ben, &answer, "last of ben").await;
    // A thread of theirs, answered by themself more than once.
    let own = w.says(&w.ben, "first of ben").await;
    for _ in 0..3 {
        w.replies(&w.ben, &own, "more of ben").await;
    }
    una_content_gone(&w, &w.ben).await;
    assert_eq!(said(&w.under(&w.ann.auth, &root).await.body), ["-"]);
    assert_eq!(said(&w.under(&w.ann.auth, &theirs).await.body), ["answer"]);
    assert_eq!(w.count(&answer).await, 0);
    assert_eq!(said(&w.threads(&w.ann.auth, "").await.body), ["root"]);
    let words: i64 =
        sqlx::query_scalar("SELECT count(*) FROM thread_revisions WHERE body_text LIKE '%of ben%'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(words, 0);
    check_counts(&w).await;
}

/// Takes `who`'s items away as their erasure does.
async fn una_content_gone(w: &World, who: &una_testkit::Member) {
    sqlx::query("DELETE FROM content WHERE author_id = $1")
        .bind(who.profile_id.get())
        .execute(&w.pool)
        .await
        .unwrap();
}

/// Two that each remove several messages of one thread, in opposite orders,
/// take turns: a change takes the thread's first message before any other,
/// so neither holds what the other waits for.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_that_change_one_thread_take_turns(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    let (a, b) = (
        w.replies(&w.ann, &root, "a").await,
        w.replies(&w.ann, &root, "b").await,
    );
    let mut under = Vec::new();
    for parent in [&a, &b, &b, &a] {
        under.push(
            w.replies(&w.ben, parent, "under")
                .await
                .parse::<i64>()
                .unwrap(),
        );
    }
    let gone = "DELETE FROM content WHERE id = $1";
    let mut first = pool.begin().await.unwrap();
    sqlx::query(gone)
        .bind(under[0])
        .execute(&mut *first)
        .await
        .unwrap();
    let second = tokio::spawn({
        let (pool, ids) = (pool.clone(), [under[2], under[3]]);
        async move {
            let mut tx = pool.begin().await?;
            for id in ids {
                sqlx::query(gone).bind(id).execute(&mut *tx).await?;
            }
            tx.commit().await
        }
    });
    // It waits for the first, wherever that is.
    let waits = "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock')";
    while !sqlx::query_scalar::<_, bool>(waits)
        .fetch_one(&pool)
        .await
        .unwrap()
    {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    sqlx::query(gone)
        .bind(under[1])
        .execute(&mut *first)
        .await
        .unwrap();
    first.commit().await.unwrap();
    second.await.unwrap().unwrap();
    check_counts(&w).await;
    assert_eq!((w.count(&a).await, w.count(&b).await), (0, 0));
}
