//! The list of the threads of all of one's groups, what is unread in it, and
//! what an open one is sent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use support::{World, id_of, world};
use una_core::Id;
use una_identity::{Viewer, viewer_for_session};
use una_realtime::{Held, HeldAsk, SyncSource};
use una_testkit::{Auth, Member, Reply};

/// The thread with the words in 20,001 replies.
const CROWD: &str = "Everybody at once";

impl World {
    async fn all(&self, who: &Auth, query: &str) -> Reply {
        self.app.get(&format!("/api/v1/threads{query}"), who).await
    }

    /// How the threads in the list start, `-` where that isn't there.
    async fn listed(&self, who: &Member, query: &str) -> Vec<String> {
        let list = self.all(&who.auth, query).await;
        list.assert_ok()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["message"]["text"].as_str().unwrap_or("-").to_owned())
            .collect()
    }

    /// [`World::listed`] without [`CROWD`], the oldest and so the last.
    async fn heard(&self, who: &Member, query: &str) -> Vec<String> {
        let mut heard = self.listed(who, query).await;
        if heard.last().is_some_and(|t| t == CROWD) {
            heard.pop();
        }
        heard
    }

    /// 20,001 replies in `thread`, each with every word the searches look
    /// for. Written as they are, with no triggers: through the API they
    /// would take minutes.
    async fn crowds(&self, pool: &PgPool, thread: &str) {
        let mut tx = pool.begin().await.unwrap();
        for sql in [
            "SET LOCAL session_replication_role = replica",
            "INSERT INTO content (id, kind, author_id, audience, state, moderation, published_at, comments_enabled, gate)
             SELECT i, kind, author_id, audience, state, moderation, published_at, comments_enabled, gate
             FROM content, generate_series(1, 20001) i WHERE id = $1",
            "INSERT INTO thread_messages (id, content_id, channel_id, parent_id, ancestors, root_id, shown, posted_at, active_at)
             SELECT i, i, channel_id, id, ARRAY[id], id, true, posted_at, active_at
             FROM thread_messages, generate_series(1, 20001) i WHERE id = $1",
            "INSERT INTO content_search (content_id, document)
             SELECT i, to_tsvector('simple', 'meet meeting sunday breakfast noon moved gather marmalade')
             FROM generate_series(1, 20001) i WHERE $1 > 0",
        ] {
            let query = sqlx::query(sql);
            let query = if sql.contains("$1") {
                query.bind(thread.parse::<i64>().unwrap())
            } else {
                query
            };
            query.execute(&mut *tx).await.unwrap();
        }
        tx.commit().await.unwrap();
        self.app.sync().await;
    }

    async fn groups(&self, who: &Auth, query: &str) -> Reply {
        let path = format!("/api/v1/threads/groups{query}");
        self.app.get(&path, who).await
    }

    async fn ids(&self, who: &Member, query: &str) -> Vec<String> {
        let list = self.groups(&who.auth, query).await;
        list.assert_ok()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(id_of)
            .collect()
    }

    async fn unread(&self, who: &Member) -> Vec<String> {
        self.app.kernel.run_pending().await.unwrap();
        let listed = self.listed(who, "?filter=unread").await;
        let answer = self.sync(who, json!({})).await;
        assert_eq!(answer["badges"]["threads"], listed.len(), "{answer}");
        listed
    }

    async fn sync(&self, who: &Member, body: Value) -> Value {
        let reply = self.app.post("/api/v1/sync", &who.auth, body).await;
        reply.assert_ok().clone()
    }

    async fn read(&self, who: &Member, id: &str, to: &Value) -> Reply {
        let path = format!("/api/v1/threads/messages/{id}/read");
        self.app
            .put(&path, &who.auth, json!({ "active_at": to }))
            .await
    }

    /// Reads the thread as it is now.
    async fn reads(&self, who: &Member, id: &str) {
        let shown = self.message(&who.auth, id).await;
        self.read(who, id, &shown.assert_ok()["active_at"])
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    async fn follows(&self, who: &Member, what: &str) {
        self.app
            .put(
                &format!("/api/v1/threads/{what}/follow"),
                &who.auth,
                json!({}),
            )
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    async fn leaves_off(&self, who: &Member, what: &str) {
        self.app
            .delete(&format!("/api/v1/threads/{what}/follow"), &who.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    /// Another group of the owner's, with `who` in it, and its channel.
    async fn another_group(&self, name: &str, who: &[&Member]) -> (String, String) {
        let made = self
            .app
            .post(
                "/api/v1/groups",
                &self.owner.auth,
                json!({ "display_name": name, "visibility": "closed", "join_policy": "open" }),
            )
            .await;
        let group = id_of(&made.body);
        for who in who {
            self.app
                .post(
                    &format!("/api/v1/groups/{group}/membership"),
                    &who.auth,
                    json!({}),
                )
                .await
                .assert_ok();
        }
        let channel = self
            .app
            .post(
                "/api/v1/threads/channels",
                &self.owner.auth,
                json!({ "context_id": group, "slug": "news", "name": "News" }),
            )
            .await;
        channel.assert_status(StatusCode::CREATED);
        (group, id_of(&channel.body))
    }

    async fn notices(&self, who: &Member) -> Vec<String> {
        let list = self.app.get("/api/v1/notifications", &who.auth).await;
        list.assert_ok()["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["read"] == false && n["kind"].as_str().unwrap().starts_with("threads."))
            .map(|n| n["kind"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// Every group's threads are in one list, the last replied to first, page by
/// page, and one group's when asked.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_threads_of_every_group_are_in_one_list(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let (cooks, news) = w.another_group("Cooks", &[&w.ann]).await;
    let first = w.says(&w.ann, "<p>one</p>\n<p>line</p>").await;
    w.start(&w.owner, &news, "soup").await;
    let third = w.says(&w.ben, "third").await;
    assert_eq!(w.listed(&w.ann, "").await, ["third", "soup", "one line"]);
    let below = w.replies(&w.ben, &first, "below").await;
    w.replies(&w.owner, &below, "deeper").await;
    assert_eq!(w.listed(&w.ann, "").await, ["one line", "third", "soup"]);

    let list = w.all(&w.ann.auth, "").await;
    let thread = &list.assert_ok()["items"][0];
    assert_eq!(thread["id"], first.as_str());
    assert_eq!(
        thread["channel"],
        json!({ "id": w.channel, "slug": "general", "name": "general" })
    );
    assert_eq!(thread["group"]["id"], w.group.as_str());
    assert_eq!(
        thread["message"]["author"]["id"],
        w.ann.profile_id.to_string()
    );
    // The last reply is the last anywhere in it, and the count is of those
    // to the thread itself.
    assert_eq!(thread["last_reply"]["text"], "deeper");
    assert_eq!(
        thread["last_reply"]["author"]["id"],
        w.owner.profile_id.to_string()
    );
    assert_eq!(thread["replies"], 1);
    assert_eq!(list.body["items"][1]["last_reply"], Value::Null);

    let of = |group: &str| format!("?context_id={group}");
    assert_eq!(w.listed(&w.ann, &of(&cooks)).await, ["soup"]);
    assert_eq!(w.listed(&w.ann, &of(&w.group)).await, ["one line", "third"]);

    // Page by page, and a cursor belongs to its list.
    let mut seen = Vec::new();
    let mut query = "?limit=1".to_owned();
    let cursor = loop {
        let page = w.all(&w.ann.auth, &query).await;
        page.assert_page_len(1);
        seen.push(page.body["items"][0]["id"].clone());
        let Some(next) = page.body["next_cursor"].as_str() else {
            break query;
        };
        query = format!("?limit=1&cursor={next}");
    };
    assert_eq!(seen.len(), 3);
    assert_eq!(seen[1], third.as_str());
    w.all(&w.ann.auth, &format!("{cursor}&filter=unread"))
        .await
        .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
}

/// The groups one may start a thread in are those one is in that have a
/// channel, by name, page by page.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_groups_with_channels_are_listed(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let (cooks, news) = w.another_group("Cooks", &[&w.ann]).await;
    let (bakers, _) = w.another_group("Bakers", &[&w.ann]).await;
    // One with no channel, which is where most groups start.
    let quiet = json!({ "display_name": "Anglers", "visibility": "closed" });
    let made = w.app.post("/api/v1/groups", &w.ann.auth, quiet).await;
    made.assert_status(StatusCode::CREATED);
    let groups = async |who: &Member| w.ids(who, "").await;
    assert_eq!(
        groups(&w.ann).await,
        [bakers.clone(), cooks.clone(), w.group.clone()]
    );
    assert_eq!(groups(&w.ben).await, std::slice::from_ref(&w.group));

    let mut seen = Vec::new();
    let mut query = "?limit=1".to_owned();
    loop {
        let page = w.groups(&w.ann.auth, &query).await;
        page.assert_page_len(1);
        seen.push(id_of(&page.body["items"][0]));
        let Some(next) = page.body["next_cursor"].as_str() else {
            break;
        };
        query = format!("?limit=1&cursor={next}");
    }
    assert_eq!(seen, groups(&w.ann).await);

    // Nobody else's, a guest's least of all: not of a group open to anyone
    // either, which one reads without being in it.
    assert!(groups(&w.outsider).await.is_empty());
    w.change_group(json!({ "visibility": "public" })).await;
    w.change(&w.owner, &w.channel, json!({ "readers": "everyone" }))
        .await
        .assert_ok();
    assert!(groups(&w.outsider).await.is_empty());
    w.groups(&Auth::None, "")
        .await
        .assert_problem(StatusCode::UNAUTHORIZED, "unauthenticated");

    // With its one channel archived there is nowhere to start one, and who
    // leaves a group has it no more.
    w.change(&w.owner, &news, json!({ "archived": true }))
        .await
        .assert_ok();
    w.leave(&w.ann).await;
    assert_eq!(groups(&w.ann).await, [bakers]);
}

/// Whoever isn't in the group has none of its threads, in the list or by
/// holding one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nobody_else_has_a_groups_threads(pool: PgPool) {
    let w = world(&pool, "public").await;
    let open = w.open("open", json!({ "readers": "everyone" })).await;
    w.start(&w.ann, &open, "for all").await;
    let root = w.says(&w.ann, "for members").await;
    let reply = w.replies(&w.ben, &root, "yes").await;
    assert_eq!(w.listed(&w.ben, "").await, ["for members", "for all"]);

    // A channel open to everyone is read in its group; the list is of one's
    // own groups.
    w.app.grant(&w.outsider, "admin").await;
    for query in ["", "?filter=following", "?filter=unread"] {
        w.all(&w.outsider.auth, query).await.assert_page_len(0);
    }
    let of = format!("?context_id={}", w.group);
    w.all(&w.outsider.auth, &of).await.assert_page_len(0);
    w.all(&Auth::None, "")
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    w.read(&w.outsider, &root, &json!("2026-01-01T00:00:00Z"))
        .await
        .assert_problem(StatusCode::NOT_FOUND, "not_found");
    let path = format!("/api/v1/threads/messages/{root}/read");
    let guest = json!({ "active_at": "2026-01-01T00:00:00Z" });
    w.app
        .put(&path, &Auth::None, guest)
        .await
        .assert_status(StatusCode::UNAUTHORIZED);
    w.app
        .post("/api/v1/threads/read", &Auth::None, json!({}))
        .await
        .assert_status(StatusCode::UNAUTHORIZED);

    let holds = json!({ "holds": [
        { "type": "thread_message", "id": root, "version": "" },
        { "type": "thread_message", "id": reply, "version": "" },
        // Somebody else's list.
        { "type": "threads", "id": w.ann.profile_id, "version": "" },
    ] });
    let answer = w.sync(&w.outsider, holds).await;
    for change in answer["changes"].as_array().unwrap() {
        assert_eq!(change["gone"], true, "{change}");
        assert_eq!(change["data"], Value::Null, "{change}");
    }
    assert_eq!(answer["changes"].as_array().unwrap().len(), 3);

    // One who leaves has none of them from then on, followed or not, though
    // a channel open to everyone is still to be read.
    let holds = json!({ "holds": [
        { "type": "threads", "id": w.ann.profile_id, "version": "" },
        { "type": "thread_message", "id": reply, "version": "" },
    ] });
    let before = w.sync(&w.ann, holds.clone()).await;
    assert_eq!(
        before["changes"][0]["data"]["items"][0]["id"],
        root.as_str()
    );
    let mut items = Items::new(&pool).await;
    w.leave(&w.ann).await;
    assert!(items.said(w.ann.profile_id).await);
    let after = w.sync(&w.ann, holds).await;
    assert_eq!(after["changes"][0]["data"]["items"], json!([]));
    assert_eq!(after["changes"][1]["gone"], true);
    for query in ["", "?filter=following", "?filter=unread"] {
        w.all(&w.ann.auth, query).await.assert_page_len(0);
    }
    assert_eq!(w.unread(&w.ann).await, Vec::<String>::new());
}

/// A thread is unread to whoever was told of it and hasn't read it since,
/// and to nobody else; the count goes with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_thread_one_is_told_of_is_unread(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let nothing = Vec::<String>::new();
    let root = w.says(&w.ann, "root").await;
    assert_eq!(w.unread(&w.ann).await, nothing);
    let reply = w.replies(&w.ben, &root, "reply").await;
    assert_eq!(w.unread(&w.ann).await, ["root"]);
    assert_eq!(w.unread(&w.ben).await, nothing);
    // The moderator could read it, but nobody told them.
    assert_eq!(w.unread(&w.moderator).await, nothing);
    assert_eq!(w.listed(&w.moderator, "").await, ["root"]);
    assert_eq!(w.listed(&w.moderator, "?filter=following").await, nothing);
    assert_eq!(w.listed(&w.ben, "?filter=following").await, ["root"]);

    // As far as it was shown, and the rest stays unread.
    let shown = w.message(&w.ann.auth, &root).await.body["active_at"].clone();
    w.replies(&w.ben, &root, "one more").await;
    w.app.kernel.run_pending().await.unwrap();
    w.read(&w.ann, &root, &shown).await;
    assert_eq!(w.unread(&w.ann).await, ["root"]);
    assert_eq!(w.notices(&w.ann).await, ["threads.reply"]);
    // By any message in it, with its notification.
    let shown = w.message(&w.ann.auth, &root).await.body["active_at"].clone();
    w.read(&w.ann, &reply, &shown)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.unread(&w.ann).await, nothing);
    assert_eq!(w.notices(&w.ann).await, Vec::<String>::new());
    // A time from the future reads no further than there is, and one from
    // the past takes nothing back.
    w.read(&w.ann, &root, &json!("2999-01-01T00:00:00Z")).await;
    w.read(&w.ann, &root, &json!("2000-01-01T00:00:00Z")).await;
    assert_eq!(w.unread(&w.ann).await, nothing);
    w.replies(&w.ben, &root, "again").await;
    assert_eq!(w.unread(&w.ann).await, ["root"]);
    // Whoever answers has read it.
    w.replies(&w.ann, &root, "I see").await;
    assert_eq!(w.unread(&w.ann).await, nothing);
    assert_eq!(w.unread(&w.ben).await, ["root"]);

    // Someone who leaves it off is told of nothing in it; one who reads what
    // they aren't told of leaves no trace.
    w.follows(&w.ben, &format!("messages/{reply}")).await;
    w.leaves_off(&w.ben, &format!("messages/{root}")).await;
    assert_eq!(w.listed(&w.ben, "?filter=following").await, ["root"]);
    w.leaves_off(&w.ben, &format!("messages/{reply}")).await;
    assert_eq!(w.listed(&w.ben, "?filter=following").await, nothing);
    w.reads(&w.moderator, &root).await;
    let marks: i64 = sqlx::query_scalar("SELECT count(*) FROM thread_marks WHERE profile_id = $1")
        .bind(w.moderator.profile_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(marks, 0);
}

/// Someone who has read a message before they could be told of it isn't
/// notified.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_has_read_it_is_not_notified(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ann, "root").await;
    w.app.kernel.run_pending().await.unwrap();
    w.replies(&w.ben, &root, "seen at once").await;
    w.reads(&w.ann, &root).await;
    w.app.kernel.run_pending().await.unwrap();
    assert_eq!(w.notices(&w.ann).await, Vec::<String>::new());
    assert_eq!(w.unread(&w.ann).await, Vec::<String>::new());
}

/// Whoever follows a channel has its new threads unread, and only as long as
/// they follow it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_thread_is_unread_to_its_channels_followers(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let nothing = Vec::<String>::new();
    w.follows(&w.ann, &format!("channels/{}", w.channel)).await;
    let first = w.says(&w.ben, "first").await;
    let second = w.says(&w.ben, "second").await;
    assert_eq!(w.unread(&w.ann).await, ["second", "first"]);
    assert_eq!(w.listed(&w.ann, "?filter=following").await, nothing);
    w.reads(&w.ann, &first).await;
    assert_eq!(w.notices(&w.ann).await, ["threads.started"]);
    w.reads(&w.ann, &second).await;
    assert_eq!(w.notices(&w.ann).await, nothing);
    // Its replies are for whoever is in it.
    w.replies(&w.moderator, &first, "a reply").await;
    assert_eq!(w.unread(&w.ann).await, nothing);

    let third = w.says(&w.ben, "third").await;
    assert_eq!(w.unread(&w.ann).await, ["third"]);
    w.follows(&w.ann, &format!("messages/{third}")).await;
    w.says(&w.ben, "fourth").await;
    assert_eq!(w.unread(&w.ann).await, ["fourth", "third"]);
    w.leaves_off(&w.ann, &format!("channels/{}", w.channel))
        .await;
    assert_eq!(w.unread(&w.ann).await, ["third"]);

    w.app
        .post("/api/v1/threads/read", &w.ann.auth, json!({}))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.unread(&w.ann).await, nothing);
    assert_eq!(w.notices(&w.ann).await, nothing);

    // An archived channel is in no list and counts for nothing.
    w.replies(&w.ben, &third, "late").await;
    assert_eq!(w.unread(&w.ann).await, ["third"]);
    let archived = json!({ "archived": true });
    w.change(&w.owner, &w.channel, archived).await.assert_ok();
    assert_eq!(w.unread(&w.ann).await, nothing);
    assert_eq!(w.listed(&w.ann, "").await, nothing);
}

/// Of somebody the viewer blocked, and of what was deleted, there is only
/// what others said to it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_one_may_not_read_is_not_in_the_list(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let root = w.says(&w.ben, "from ben").await;
    let alone = w.says(&w.ben, "ben alone").await;
    let other = w.says(&w.ann, "from ann").await;
    w.replies(&w.ann, &root, "back").await;
    // Followed from here on, once all of these were told of.
    w.app.kernel.run_pending().await.unwrap();
    let new = format!("channels/{}", w.channel);
    w.follows(&w.moderator, &new).await;
    let told = w.says(&w.ben, "told of").await;
    assert_eq!(w.unread(&w.moderator).await, ["told of"]);
    w.replies(&w.ben, &other, "ben again").await;
    assert_eq!(
        w.listed(&w.moderator, "").await,
        ["from ann", "told of", "from ben", "ben alone"]
    );
    w.app
        .post(
            &format!("/api/v1/profiles/{}/block", w.ben.profile_id),
            &w.moderator.auth,
            json!({}),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.listed(&w.moderator, "").await, ["from ann", "-"]);
    let list = w.all(&w.moderator.auth, "").await;
    assert_eq!(list.body["items"][0]["last_reply"], Value::Null);
    assert_eq!(list.body["items"][1]["message"], Value::Null);
    let ben = w.ben.profile_id.to_string();
    assert!(!list.body.to_string().contains(&ben), "{}", list.body);
    assert_eq!(w.unread(&w.moderator).await, Vec::<String>::new());

    w.delete(&w.ben, &alone).await;
    w.delete(&w.ben, &told).await;
    w.delete(&w.ben, &root).await;
    assert_eq!(w.listed(&w.ann, "").await, ["from ann", "-"]);
}

/// With words, the list has the threads in which someone said them, where the
/// viewer may read it: once each, and by the same order and filters.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn threads_are_found_by_what_is_said_in_them(pool: PgPool) {
    let w = world(&pool, "closed").await;
    finds_what_is_said(&w).await;
}

/// The same where the words are in more messages than are looked up at
/// once, and the threads are read from the newest instead.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn threads_are_found_by_words_said_all_the_time(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let crowd = w.says(&w.owner, CROWD).await;
    w.crowds(&pool, &crowd).await;
    assert_eq!(w.listed(&w.ann, "?q=meet").await, [CROWD]);
    finds_what_is_said(&w).await;
}

async fn finds_what_is_said(w: &World) {
    let first = w.says(&w.ann, "Where do we meet on Sunday?").await;
    let second = w.says(&w.ann, "Lunch").await;
    w.says(&w.ann, "Nothing of the kind").await;
    let reply = w.replies(&w.ben, &second, "Meeting at noon").await;
    w.replies(&w.ann, &reply, "The meeting point moved").await;
    // The start of the last word, in a reply however deep; the thread once.
    assert_eq!(
        w.heard(&w.ann, "?q=meet").await,
        ["Lunch", "Where do we meet on Sunday?"]
    );
    assert_eq!(w.heard(&w.ann, "?q=meeting").await, ["Lunch"]);
    // Which reply it was, the newest of those, with what is around the word;
    // nothing where the first message says it.
    let found = w.all(&w.ann.auth, "?q=meet").await.body["items"].clone();
    assert_eq!(found[0]["found"]["text"], "The meeting point moved");
    assert_eq!(found[1]["found"], Value::Null);
    assert_eq!(
        w.heard(&w.ann, "?q=meet%20sun").await,
        ["Where do we meet on Sunday?"]
    );
    assert_eq!(w.heard(&w.ann, "?q=breakfast").await, [""; 0]);
    // Page by page, and with a filter and a group.
    let page = w.all(&w.ann.auth, "?q=meet&limit=1").await;
    let cursor = page.assert_ok()["next_cursor"].as_str().unwrap();
    let rest = format!("?q=meet&limit=1&cursor={cursor}");
    assert_eq!(
        w.heard(&w.ann, &rest).await,
        ["Where do we meet on Sunday?"]
    );
    w.app.kernel.run_pending().await.unwrap();
    assert_eq!(w.heard(&w.ben, "?q=meet&filter=following").await, ["Lunch"]);
    assert_eq!(w.heard(&w.ann, "?q=meet&context_id=1").await, [""; 0]);
    for (q, code) in [("m", "invalid_length"), ("m%00e", "invalid")] {
        let reply = w.all(&w.ann.auth, &format!("?q={q}")).await;
        reply.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(reply.body["errors"][0]["code"], code, "{}", reply.body);
    }

    let long = format!("{} marmalade for the trip", "and then ".repeat(60));
    w.replies(&w.ben, &first, &long).await;
    let found = w.all(&w.ann.auth, "?q=marmal").await.body["items"][0]["found"].clone();
    let text = found["text"].as_str().unwrap();
    assert!(text.contains("marmalade for the trip") && text.len() < 300);
    assert_eq!(found["author"]["id"], w.ben.profile_id.to_string());
    let plain = w.all(&w.ann.auth, "").await;
    assert_eq!(plain.body["items"][0]["found"], Value::Null);

    // Words of somebody one blocks, of a deleted message and of a former
    // revision find nothing, and a group's are found by its members alone.
    w.app
        .post(
            &format!("/api/v1/profiles/{}/block", w.ben.profile_id),
            &w.moderator.auth,
            json!({}),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(w.heard(&w.moderator, "?q=noon").await, [""; 0]);
    assert_eq!(w.heard(&w.moderator, "?q=moved").await, ["Lunch"]);
    assert_eq!(w.heard(&w.ann, "?q=noon").await, ["Lunch"]);
    w.edit(
        &w.ann,
        &first,
        json!({ "expected_revision": 1, "body_html": "<p>Where do we gather?</p>" }),
    )
    .await
    .assert_ok();
    w.delete(&w.ben, &reply).await;
    assert_eq!(w.heard(&w.ann, "?q=meet").await, ["Lunch"]);
    assert_eq!(w.heard(&w.ann, "?q=noon").await, [""; 0]);
    assert_eq!(w.heard(&w.ann, "?q=gather").await, ["Where do we gather?"]);
    assert_eq!(w.heard(&w.outsider, "?q=gather").await, [""; 0]);
    w.change(&w.owner, &w.channel, json!({ "archived": true }))
        .await
        .assert_ok();
    assert_eq!(w.heard(&w.ann, "?q=gather").await, [""; 0]);
}

/// `una_items`: whose open pages look at what changed.
struct Items(sqlx::postgres::PgListener);

impl Items {
    async fn new(pool: &PgPool) -> Self {
        let mut listener = sqlx::postgres::PgListener::connect_with(pool)
            .await
            .unwrap();
        listener.listen("una_items").await.unwrap();
        Self(listener)
    }

    async fn said(&mut self, id: Id) -> bool {
        let mut said = false;
        let wait = std::time::Duration::from_millis(300);
        while let Ok(Ok(n)) = tokio::time::timeout(wait, self.0.recv()).await {
            said |= n.payload().split(',').any(|x| x == id.to_string());
        }
        said
    }
}

/// What the API answered is what the stream has: nothing is sent again until
/// something in it changes, and then who has it open is told.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_open_page_is_sent_what_changed(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let picture = w.app.upload(&w.ann.auth, "a.png", &support::png(10)).await;
    let made = w
        .app
        .post(
            &format!("/api/v1/threads/channels/{}/messages", w.channel),
            &w.ann.auth,
            json!({ "body_html": "with a picture", "media_ids": [id_of(&picture.body)] }),
        )
        .await;
    made.assert_status(StatusCode::CREATED);
    let root = id_of(&made.body);
    let reaction = format!("/api/v1/content/{root}/reaction");
    w.app
        .put(&reaction, &w.ann.auth, json!({ "kind": "like" }))
        .await;
    w.app.kernel.run_pending().await.unwrap();

    let holds = async |who: &Member| {
        let message = w.message(&who.auth, &root).await;
        json!({ "holds": [
            { "type": "thread_message", "id": root, "version": message.assert_ok()["version"] },
        ] })
    };
    let mut held = holds(&w.ann).await;
    assert_eq!(w.sync(&w.ann, held.clone()).await["changes"], json!([]));
    let page = w
        .sync(
            &w.ann,
            json!({ "holds": [{ "type": "threads", "id": w.ann.profile_id, "version": "" }] }),
        )
        .await;
    let page = &page["changes"][0];
    let mut answered = w.all(&w.ann.auth, "?limit=30").await.body;
    assert_eq!(page["data"], answered.take(), "{page}");
    held["holds"].as_array_mut().unwrap().push(json!(
        { "type": "threads", "id": w.ann.profile_id, "version": page["version"] }
    ));
    assert_eq!(w.sync(&w.ann, held.clone()).await["changes"], json!([]));

    // A reply is a change to the message and to every member's list.
    let mut items = Items::new(&pool).await;
    let group = Id::from_raw(w.group.parse().unwrap());
    let id = Id::from_raw(root.parse().unwrap());
    w.replies(&w.ben, &root, "nice").await;
    let mut both = (false, false);
    while !both.0 || !both.1 {
        let n = tokio::time::timeout(std::time::Duration::from_secs(2), items.0.recv());
        let n = n.await.expect("both were told").unwrap();
        let ids: Vec<&str> = n.payload().split(',').collect();
        both.0 |= ids.contains(&id.to_string().as_str());
        both.1 |= ids.contains(&group.to_string().as_str());
    }
    let answer = w.sync(&w.ann, held.clone()).await;
    let changes = answer["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2, "{answer}");
    let list = changes.iter().find(|c| c["type"] == "threads").unwrap();
    assert_eq!(list["data"]["items"][0]["last_reply"]["text"], "nice");
    let message = changes
        .iter()
        .find(|c| c["type"] == "thread_message")
        .unwrap();
    assert_eq!(message["data"]["replies"], 1);
    // The same as asking for it.
    let asked = w.message(&w.ann.auth, &root).await.body;
    assert_eq!(message["version"], asked["version"]);
    assert_eq!(
        message["data"]["message"]["viewer"],
        asked["message"]["viewer"]
    );

    // Read, it is no longer unread in the list, also in another tab.
    w.app.kernel.run_pending().await.unwrap();
    let unread = w.sync(&w.ann, held.clone()).await;
    let list = |answer: &Value| -> Value {
        let changes = answer["changes"].as_array().unwrap();
        let list = changes.iter().find(|c| c["type"] == "threads").unwrap();
        list["data"]["items"][0]["unread"].clone()
    };
    assert_eq!(list(&unread), true);
    let mut items = Items::new(&pool).await;
    w.reads(&w.ann, &root).await;
    assert!(items.said(w.ann.profile_id).await);
    assert_eq!(list(&w.sync(&w.ann, held).await), false);
}

/// Many viewers asked at once are each answered as if alone: what one may
/// see is in nobody else's answer.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn viewers_answered_together_have_each_their_own(pool: PgPool) {
    let w = world(&pool, "closed").await;
    w.another_group("Cooks", &[&w.ben]).await;
    let root = w.says(&w.ann, "from ann").await;
    let reply = w.replies(&w.ben, &root, "from ben").await;
    let single = w.says(&w.ben, "ben alone").await;
    w.app
        .post(
            &format!("/api/v1/profiles/{}/block", w.ben.profile_id),
            &w.moderator.auth,
            json!({}),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let reaction = format!("/api/v1/content/{root}/reaction");
    w.app
        .put(&reaction, &w.ben.auth, json!({ "kind": "love" }))
        .await;
    w.app.kernel.run_pending().await.unwrap();
    w.app.sync().await;

    let mut asked = Vec::new();
    for who in [&w.ann, &w.outsider, &w.moderator, &w.ben] {
        let mut held = vec![Held {
            kind: "threads".into(),
            id: who.profile_id,
            version: String::new(),
        }];
        held.extend([&root, &reply, &single].map(|id| Held {
            kind: "thread_message".into(),
            id: Id::from_raw(id.parse().unwrap()),
            version: String::new(),
        }));
        asked.push((viewer(&w, who).await, who.profile_id, held));
    }
    let asks: Vec<HeldAsk<'_>> = asked
        .iter()
        .map(|(viewer, profile, held)| HeldAsk {
            viewer,
            profile: *profile,
            held: held.iter().collect(),
        })
        .collect();
    let source = una_threads::ThreadsSync;
    let state = w.app.state();
    let together = source.held_many(state, &asks).await.unwrap();
    let mut shown = Vec::new();
    for (ask, part) in asks.iter().zip(&together) {
        let one = HeldAsk {
            viewer: ask.viewer,
            profile: ask.profile,
            held: ask.held.clone(),
        };
        let alone = source.held_many(state, &[one]).await.unwrap();
        let as_json = |part: &una_realtime::Part| serde_json::to_value(&part.changes).unwrap();
        assert_eq!(as_json(part), as_json(&alone[0]));
        let changes = as_json(part);
        shown.push(
            changes
                .as_array()
                .unwrap()
                .iter()
                .map(|c| match c["type"].as_str().unwrap() {
                    "threads" => c["data"]["items"].as_array().unwrap().len().to_string(),
                    _ if c["gone"] == true => "gone".to_owned(),
                    _ => format!("{}", c["data"]["message"]["viewer"]["reaction"]),
                })
                .collect::<Vec<_>>(),
        );
    }
    assert_eq!(shown[0], ["2", "null", "null", "null"]);
    assert_eq!(shown[1], ["0", "gone", "gone", "gone"]);
    // Ben's thread alone, and his reply, are nothing to the moderator.
    assert_eq!(shown[2], ["1", "null", "gone", "gone"]);
    assert_eq!(shown[3], ["2", "\"love\"", "null", "null"]);
}

/// As an open connection of theirs has them.
async fn viewer(w: &World, who: &Member) -> Viewer {
    let session: i64 = sqlx::query_scalar("SELECT id FROM sessions WHERE account_id = $1")
        .bind(who.account_id.get())
        .fetch_one(&w.pool)
        .await
        .unwrap();
    let viewer = viewer_for_session(w.app.state(), Id::from_raw(session)).await;
    viewer.unwrap().expect("a session")
}

/// Marks of new threads someone was told of months ago go; those of threads
/// they follow stay.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn old_marks_of_new_threads_are_removed(pool: PgPool) {
    let w = world(&pool, "closed").await;
    let old = w.says(&w.ann, "old").await;
    let new = w.says(&w.ann, "new").await;
    let mark = async |thread: &str, following: bool, days: i32| {
        sqlx::query(
            "INSERT INTO thread_marks (thread_id, profile_id, following, last_at)
             VALUES ($1, $2, $3, now() - make_interval(days => $4))
             ON CONFLICT (thread_id, profile_id) DO UPDATE SET last_at = EXCLUDED.last_at",
        )
        .bind(thread.parse::<i64>().unwrap())
        .bind(if following { &w.ann } else { &w.ben }.profile_id.get())
        .bind(following)
        .bind(days)
        .execute(&pool)
        .await
        .unwrap();
    };
    mark(&old, true, 100).await;
    mark(&old, false, 100).await;
    mark(&new, false, 80).await;
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'threads.prune_marks', 'null')")
        .execute(&pool)
        .await
        .unwrap();
    w.app.kernel.run_pending().await.unwrap();
    let left: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT thread_id, following FROM thread_marks ORDER BY thread_id, following",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let [old, new] = [&old, &new].map(|id| id.parse::<i64>().unwrap());
    assert_eq!(left, [(old, true), (new, false), (new, true)]);
}
