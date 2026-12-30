#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_graph::events::{Befriended, Followed};
use una_testkit::{Auth, Member, TestApp, racing};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![Arc::new(una_graph::GraphModule)]).await
}

async fn relation(app: &TestApp, viewer: &Member, of: &Member) -> Value {
    app.get(
        &format!("/api/v1/profiles/{}/connections", of.profile_id),
        &viewer.auth,
    )
    .await
    .body
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn follows_and_counts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let follow = format!("/api/v1/profiles/{}/follow", bob.profile_id);

    assert_eq!(
        app.post(&follow, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.post(&follow, &ana.auth, json!({})).await.status,
        StatusCode::NO_CONTENT,
        "idempotent"
    );
    let bob_view = relation(&app, &ana, &bob).await;
    assert_eq!(
        (
            bob_view["followers"].as_i64(),
            bob_view["viewer"]["following"].as_bool()
        ),
        (Some(1), Some(true))
    );
    assert_eq!(
        relation(&app, &bob, &ana).await["viewer"]["followed_by"],
        true
    );

    let followers = app
        .get(
            &format!("/api/v1/profiles/{}/followers", bob.profile_id),
            &Auth::None,
        )
        .await;
    assert_eq!(followers.body["items"][0]["profile"]["handle"], "ana");

    assert_eq!(
        app.delete(&follow, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(relation(&app, &ana, &bob).await["followers"], 0);

    let own = app
        .post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(own.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        app.post(&follow, &Auth::None, json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn friend_requests_become_mutual_follows(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let to_bob = format!("/api/v1/profiles/{}/friend", bob.profile_id);
    let to_ana = format!("/api/v1/profiles/{}/friend", ana.profile_id);

    assert_eq!(
        app.post(&to_bob, &ana.auth, json!({})).await.body["status"],
        "requested"
    );
    let waiting = app.get("/api/v1/me/friend-requests", &bob.auth).await;
    assert_eq!(waiting.body["items"][0]["profile"]["handle"], "ana");
    assert_eq!(
        relation(&app, &bob, &ana).await["viewer"]["request_received"],
        true
    );

    assert_eq!(
        app.post(&to_ana, &bob.auth, json!({})).await.body["status"],
        "friends"
    );
    let view = relation(&app, &ana, &bob).await;
    assert_eq!(
        view["viewer"],
        json!({
            "following": true, "followed_by": true, "friends": true, "request_sent": false,
            "request_received": false, "blocking": false, "muting": false,
        })
    );
    assert_eq!(
        (view["friends"].as_i64(), view["followers"].as_i64()),
        (Some(1), Some(1))
    );
    let friends = app
        .get(
            &format!("/api/v1/profiles/{}/friends", ana.profile_id),
            &Auth::None,
        )
        .await;
    assert_eq!(friends.body["items"][0]["profile"]["handle"], "bob");

    assert_eq!(
        app.delete(&to_bob, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let view = relation(&app, &ana, &bob).await;
    assert_eq!(
        (
            view["friends"].as_i64(),
            view["viewer"]["following"].as_bool()
        ),
        (Some(0), Some(true)),
        "follows stay"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_cut_every_tie(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    app.post(
        &format!("/api/v1/profiles/{}/friend", bob.profile_id),
        &ana.auth,
        json!({}),
    )
    .await;
    app.post(
        &format!("/api/v1/profiles/{}/friend", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;

    assert_eq!(
        app.post(
            &format!("/api/v1/profiles/{}/block", ana.profile_id),
            &bob.auth,
            json!({})
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let view = relation(&app, &bob, &ana).await;
    assert_eq!(
        (
            view["followers"].as_i64(),
            view["friends"].as_i64(),
            view["viewer"]["blocking"].as_bool()
        ),
        (Some(0), Some(0), Some(true))
    );

    // The one who blocks is told so; the one blocked finds no profile.
    for path in ["follow", "friend"] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/{path}", ana.profile_id),
                &bob.auth,
                json!({}),
            )
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("blocked")),
            "{path}"
        );
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/{path}", bob.profile_id),
                &ana.auth,
                json!({}),
            )
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::NOT_FOUND, Some("not_found")),
            "{path}"
        );
    }
    app.delete(
        &format!("/api/v1/profiles/{}/block", ana.profile_id),
        &bob.auth,
    )
    .await;
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lists_page_with_cursors(pool: PgPool) {
    let app = app(&pool).await;
    let star = app.member("star").await;
    for i in 0..5 {
        let fan = app.member(&format!("fan{i}")).await;
        app.post(
            &format!("/api/v1/profiles/{}/follow", star.profile_id),
            &fan.auth,
            json!({}),
        )
        .await;
    }
    let mut seen = Vec::new();
    let mut uri = format!("/api/v1/profiles/{}/followers?limit=2", star.profile_id);
    loop {
        let page = app.get(&uri, &Auth::None).await.body;
        seen.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["profile"]["handle"].as_str().unwrap().to_owned()),
        );
        match page["next_cursor"].as_str() {
            Some(cursor) => {
                uri = format!(
                    "/api/v1/profiles/{}/followers?limit=2&cursor={cursor}",
                    star.profile_id
                )
            }
            None => break,
        }
    }
    assert_eq!(seen, ["fan4", "fan3", "fan2", "fan1", "fan0"]);
    assert_eq!(
        app.get(
            &format!(
                "/api/v1/profiles/{}/followers?cursor=%25%25",
                star.profile_id
            ),
            &Auth::None
        )
        .await
        .status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

/// Waits until `n` statements on the test's database wait for a lock. It
/// counts waiters rather than sleeping for a while, so it holds on a slow
/// machine as on a fast one.
async fn until_waiting(pool: &PgPool, n: i64) {
    loop {
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'",
        )
        .fetch_one(pool)
        .await
        .unwrap();
        if waiting >= n {
            return;
        }
        tokio::task::yield_now().await;
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn follows_each_way_at_once_both_count(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (low, high) = if ana.profile_id < bob.profile_id {
        (&ana, &bob)
    } else {
        (&bob, &ana)
    };
    sqlx::query("INSERT INTO profile_stats (profile_id) VALUES ($1), ($2) ON CONFLICT DO NOTHING")
        .bind(low.profile_id.get())
        .bind(high.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();

    // Someone else holds the lower profile's counts, so the first follow
    // waits there while the second, the other way round, gets as far as it
    // can. Each counting its own follower first, the second would hold the
    // higher profile's counts while it waits for the lower one's, and the
    // first would wait for it: a deadlock.
    let mut holder = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM profile_stats WHERE profile_id = $1 FOR UPDATE")
        .bind(low.profile_id.get())
        .execute(&mut *holder)
        .await
        .unwrap();
    let follow = |who: &Member, whom: &Member| {
        let uri = format!("/api/v1/profiles/{}/follow", whom.profile_id);
        let auth = who.auth.clone();
        let app = &app;
        async move { app.post(&uri, &auth, json!({})).await }
    };
    let first = follow(low, high);
    let second = async {
        until_waiting(&pool, 1).await;
        follow(high, low).await
    };
    let release = async {
        until_waiting(&pool, 2).await;
        holder.commit().await.unwrap();
    };
    let (first, second, ()) = tokio::join!(first, second, release);
    assert_eq!(first.status, StatusCode::NO_CONTENT, "{}", first.body);
    assert_eq!(second.status, StatusCode::NO_CONTENT, "{}", second.body);
    let counts: (i32, i32) =
        sqlx::query_as("SELECT followers, following FROM profile_stats WHERE profile_id = $1")
            .bind(low.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(counts, (1, 1));
}

/// A block being made while someone follows: the follow waits on the
/// pair's lock until the block commits, then sees it and is refused.
/// Under read committed alone it would have seen no block yet and
/// followed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_follow_waits_for_a_block_in_flight(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    // Bob's block, in flight: its row written, its transaction open.
    let mut blocking = pool.begin().await.unwrap();
    una_graph::lock_pair(&mut blocking, bob.profile_id, ana.profile_id)
        .await
        .unwrap();
    sqlx::query("INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)")
        .bind(bob.profile_id.get())
        .bind(ana.profile_id.get())
        .execute(&mut *blocking)
        .await
        .unwrap();
    let uri = format!("/api/v1/profiles/{}/follow", bob.profile_id);
    let follow = app.post(&uri, &ana.auth, json!({}));
    let commit = async {
        until_waiting(&pool, 1).await;
        blocking.commit().await.unwrap();
    };
    let (followed, ()) = tokio::join!(follow, commit);
    assert_eq!(followed.status, StatusCode::NOT_FOUND, "{}", followed.body);
    let follows: i64 = sqlx::query_scalar("SELECT count(*) FROM follows")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(follows, 0);
}

/// Two blocks by one account at once can't both pass `graph.max_blocks`:
/// the second waits on the account's lock until the first commits, then
/// counts it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_blocks_at_once_keep_to_the_bound(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    app.state()
        .settings()
        .update(app.state().db(), una_graph::GraphSettings { max_blocks: 1 })
        .await
        .unwrap();
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    // Something holds the pair ana–bob, so ana's first block waits there
    // holding her account's lock; her second waits on that lock.
    let mut holder = pool.begin().await.unwrap();
    una_graph::lock_pair(&mut holder, ana.profile_id, bob.profile_id)
        .await
        .unwrap();
    let block = |whom: &Member| {
        let uri = format!("/api/v1/profiles/{}/block", whom.profile_id);
        let (app, auth) = (&app, ana.auth.clone());
        async move { app.post(&uri, &auth, json!({})).await }
    };
    let first = block(&bob);
    let second = async {
        until_waiting(&pool, 1).await;
        block(&cyd).await
    };
    let release = async {
        until_waiting(&pool, 2).await;
        holder.commit().await.unwrap();
    };
    let (first, second, ()) = tokio::join!(first, second, release);
    assert_eq!(first.status, StatusCode::NO_CONTENT, "{}", first.body);
    assert_eq!(second.code(), Some("block_limit"), "{}", second.body);
}

/// `GET /me/mutes` pages the acting profile's mutes, newest first, with
/// when; unmuting takes one off, another profile of the account has its
/// own, and a guest has none to list.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn mutes_are_listed(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut others = Vec::new();
    for name in ["bob", "cyd", "dan"] {
        let other = app.member(name).await;
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/mute", other.profile_id),
                &ana.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
        others.push(other);
    }
    let handles = |page: &Value| -> Vec<String> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["profile"]["handle"].as_str().unwrap().to_owned())
            .collect()
    };
    let first = app.get("/api/v1/me/mutes?limit=2", &ana.auth).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(handles(&first.body), ["dan", "cyd"]);
    assert!(first.body["items"][0]["since"].is_string());
    assert!(first.body["items"][0].get("actions").is_none());
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let rest = app
        .get(
            &format!("/api/v1/me/mutes?limit=2&cursor={cursor}"),
            &ana.auth,
        )
        .await;
    assert_eq!(handles(&rest.body), ["bob"]);
    assert!(rest.body["next_cursor"].is_null());

    let unmute = app
        .delete(
            &format!("/api/v1/profiles/{}/mute", others[1].profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(unmute.status, StatusCode::NO_CONTENT);
    let all = app.get("/api/v1/me/mutes", &ana.auth).await;
    assert_eq!(handles(&all.body), ["dan", "bob"]);

    // Another profile of the account mutes no one yet.
    let org = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Boats" }),
        )
        .await;
    assert_eq!(org.status, StatusCode::CREATED, "{}", org.body);
    let switch = app
        .put(
            "/api/v1/me/active-profile",
            &ana.auth,
            json!({ "profile_id": org.body["id"] }),
        )
        .await;
    assert!(switch.status.is_success(), "{}", switch.body);
    assert_eq!(
        app.get("/api/v1/me/mutes", &ana.auth).await.body["items"],
        json!([])
    );
    // Nobody else sees them, and a guest has none.
    assert_eq!(
        app.get("/api/v1/me/mutes", &others[0].auth).await.body["items"],
        json!([])
    );
    assert_eq!(
        app.get("/api/v1/me/mutes", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Accepting a request announces the friendship and the follow each way;
/// accepting what is accepted announces nothing again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_accepted_request_is_announced_with_both_follows(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let befriend = async |by: &Member, whom: &Member| {
        app.post(
            &format!("/api/v1/profiles/{}/friend", whom.profile_id),
            &by.auth,
            json!({}),
        )
        .await
        .assert_ok();
    };
    befriend(&ana, &bob).await;
    assert!(app.published::<Followed>().await.is_empty());
    for _ in 0..2 {
        befriend(&bob, &ana).await;
    }
    let follows: Vec<_> = app
        .published::<Followed>()
        .await
        .iter()
        .map(|f| (f.follower_id, f.followee_id))
        .collect();
    let (a, b) = (ana.profile_id, bob.profile_id);
    assert_eq!(follows, [(b, a), (a, b)]);
    let befriended: Vec<_> = app
        .published::<Befriended>()
        .await
        .iter()
        .map(|f| (f.accepted_by, f.requested_by))
        .collect();
    assert_eq!(befriended, [(b, a)]);
}

/// A pair of friends is one row, whichever of them signed up first: a page
/// takes from both kinds in order, whoever they are and made at one moment
/// too, but the people the viewer has a block with.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn friends_come_newest_first_whoever_signed_up_first(pool: PgPool) {
    let app = app(&pool).await;
    let mut people = Vec::new();
    for name in ["abe", "bob", "cyd", "ana", "dan", "eve", "fay"] {
        people.push(app.member(name).await);
    }
    let ana = people.remove(3);
    // Days since each friendship: two pairs of them began at once.
    let days = [1, 4, 2, 2, 4, 3];
    for (friend, days) in people.iter().zip(days) {
        sqlx::query(
            "INSERT INTO friendships (a_id, b_id, created_at)
             VALUES (LEAST($1, $2), GREATEST($1, $2), '2026-01-31'::timestamptz - make_interval(days => $3))",
        )
        .bind(ana.profile_id.get())
        .bind(friend.profile_id.get())
        .bind(days)
        .execute(&pool)
        .await
        .unwrap();
    }
    app.sync().await;
    let list = async |viewer: &Auth, limit: usize| {
        let mut names = String::new();
        let mut cursor = String::new();
        loop {
            let at = format!(
                "/api/v1/profiles/{}/friends?limit={limit}{cursor}",
                ana.profile_id
            );
            let page = app.get(&at, viewer).await;
            assert_eq!(page.status, StatusCode::OK, "{}", page.body);
            for item in page.body["items"].as_array().unwrap() {
                names.push_str(&item["profile"]["handle"].as_str().unwrap()[..1]);
            }
            match page.body["next_cursor"].as_str() {
                Some(next) => cursor = format!("&cursor={next}"),
                None => return names,
            }
        }
    };
    for limit in [1, 2, 3, 10] {
        assert_eq!(list(&Auth::None, limit).await, "adcfeb", "{limit} a page");
    }
    // One blocks dan, and fay blocks them.
    let viewer = app.member("viewer").await;
    let block = async |who: &Member, whom: &Member| {
        let at = format!("/api/v1/profiles/{}/block", whom.profile_id);
        let blocked = app.post(&at, &who.auth, json!({})).await;
        assert!(blocked.status.is_success(), "{}", blocked.body);
    };
    block(&viewer, &people[3]).await;
    block(&people[5], &viewer).await;
    for limit in [1, 10] {
        assert_eq!(list(&viewer.auth, limit).await, "aceb", "{limit} a page");
    }
}
