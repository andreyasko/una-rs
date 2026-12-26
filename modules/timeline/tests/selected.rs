//! Items for people their author picked: the audience `selected` (UNA's
//! "Specific friends" and "Specific membership levels").

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp, blocked};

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
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await
}

async fn befriend(app: &TestApp, a: &Member, b: &Member) {
    for (who, whom) in [(a, b), (b, a)] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/friend", whom.profile_id),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
}

async fn unfriend(app: &TestApp, a: &Member, b: &Member) {
    let reply = app
        .delete(
            &format!("/api/v1/profiles/{}/friend", b.profile_id),
            &a.auth,
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

fn ids(members: &[&Member]) -> Vec<String> {
    members.iter().map(|m| m.profile_id.to_string()).collect()
}

async fn selected_post(
    app: &TestApp,
    author: &Member,
    picked: &[&Member],
    roles: &[&str],
    extra: Value,
) -> Value {
    let mut body = json!({
        "title": "For a few",
        "body_html": "<p>Only some of you.</p>",
        "audience": "selected",
        "selected_profiles": ids(picked),
        "selected_roles": roles,
    });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let reply = app.post("/api/v1/posts", &author.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body
}

async fn sees(app: &TestApp, auth: &Auth, post: &Value) -> bool {
    let reply = app
        .get(
            &format!("/api/v1/posts/{}", post["id"].as_str().unwrap()),
            auth,
        )
        .await;
    match reply.status {
        StatusCode::OK => true,
        StatusCode::NOT_FOUND => false,
        other => panic!("{other}: {}", reply.body),
    }
}

fn picked_ids(item: &Value) -> Vec<String> {
    let mut ids: Vec<String> = item["selected"]["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    ids.sort();
    ids
}

fn sorted(mut ids: Vec<String>) -> Vec<String> {
    ids.sort();
    ids
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn picked_friends_and_holders_of_picked_roles_see_it(pool: PgPool) {
    let app = app(&pool).await;
    let [ana, bob, cyd, dee, eve, fay, gus, mod_] =
        ["ana", "bob", "cyd", "dee", "eve", "fay", "gus", "mod"].map(|n| app.member(n));
    let (ana, bob, cyd, dee, eve, fay, gus, mod_) = (
        ana.await,
        bob.await,
        cyd.await,
        dee.await,
        eve.await,
        fay.await,
        gus.await,
        mod_.await,
    );
    for friend in [&bob, &cyd, &dee, &fay, &gus] {
        befriend(&app, &ana, friend).await;
    }
    app.grant(&eve, "premium").await;
    app.grant(&mod_, "moderator").await;
    let post = selected_post(
        &app,
        &ana,
        &[&bob, &dee, &fay, &gus],
        &["premium"],
        json!({}),
    )
    .await;
    assert_eq!(post["audience"], "selected");
    assert_eq!(picked_ids(&post), sorted(ids(&[&bob, &dee, &fay, &gus])));
    assert_eq!(post["selected"]["roles"], json!(["premium"]));

    // The author sees it, with whom it is for; a picked friend and a holder
    // of a picked role see it without; a friend who wasn't picked, staff
    // (A5: only under an elevation), someone else and a guest don't.
    for (who, seen) in [
        (&ana.auth, true),
        (&mod_.auth, false),
        (&bob.auth, true),
        (&eve.auth, true),
        (&cyd.auth, false),
        (&Auth::None, false),
    ] {
        assert_eq!(sees(&app, who, &post).await, seen, "{who:?}");
    }
    let id = post["id"].as_str().unwrap();
    for permission in ["content.view_private", "content.view_picks"] {
        app.state()
            .ext::<una_acl::Acl>()
            .set_grant(
                app.state().db(),
                "moderator",
                permission,
                Some(una_acl::Grant {
                    allowed: true,
                    quota: None,
                }),
            )
            .await
            .unwrap();
    }
    app.confirm(&mod_).await;
    for permission in ["content.view_private", "content.view_picks"] {
        let opened = app
            .post(
                "/api/v1/me/elevations",
                &mod_.auth,
                json!({ "permission": permission, "reason": "Checking report 12 about this post" }),
            )
            .await;
        assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    }
    let as_staff = app
        .get(&format!("/api/v1/posts/{id}"), &mod_.auth)
        .await
        .body;
    assert_eq!(picked_ids(&as_staff), picked_ids(&post));
    for who in [&bob, &eve] {
        let seen = app
            .get(&format!("/api/v1/posts/{id}"), &who.auth)
            .await
            .body;
        assert_eq!(
            seen["selected"],
            Value::Null,
            "nobody else learns who was picked"
        );
    }

    // Lists by author: the same rule, and the picks for the author alone.
    let by_ana = |auth: &Auth| {
        let auth = auth.clone();
        let app = &app;
        let author = ana.profile_id;
        async move {
            app.get(&format!("/api/v1/posts?author={author}"), &auth)
                .await
                .body["items"]
                .as_array()
                .unwrap()
                .clone()
        }
    };
    let own = by_ana(&ana.auth).await;
    assert_eq!(picked_ids(&own[0]), picked_ids(&post));
    let bobs = by_ana(&bob.auth).await;
    assert_eq!((bobs.len(), &bobs[0]["selected"]), (1, &Value::Null));
    assert!(by_ana(&cyd.auth).await.is_empty());

    // A picked friend who stops being one sees nothing, as UNA checks the
    // friendship too, and sees it again as a friend again.
    unfriend(&app, &dee, &ana).await;
    assert!(!sees(&app, &dee.auth, &post).await);
    befriend(&app, &ana, &dee).await;
    assert!(sees(&app, &dee.auth, &post).await);

    // A block either way hides it.
    for (blocker, blocked) in [(&fay, &ana), (&ana, &gus)] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/block", blocked.profile_id),
                &blocker.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    assert!(!sees(&app, &fay.auth, &post).await);
    assert!(!sees(&app, &gus.auth, &post).await);

    // Comments are the item's: a picked friend's go in, others' don't.
    let comments = format!("/api/v1/content/{id}/comments");
    let said = app
        .post(&comments, &bob.auth, json!({ "body": "Thanks" }))
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    assert_eq!(app.get(&comments, &bob.auth).await.status, StatusCode::OK);
    assert_eq!(
        app.get(&comments, &cyd.auth).await.status,
        StatusCode::NOT_FOUND
    );
    let refused = app
        .post(&comments, &cyd.auth, json!({ "body": "Me?" }))
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn picks_are_checked_when_written(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    befriend(&app, &ana, &bob).await;
    let write = |body: Value| {
        let app = &app;
        let auth = ana.auth.clone();
        async move {
            let mut full = json!({ "title": "x", "body_html": "<p>x</p>" });
            full.as_object_mut()
                .unwrap()
                .extend(body.as_object().unwrap().clone());
            app.post("/api/v1/posts", &auth, full).await
        }
    };
    let field_code = |reply: &una_testkit::Reply| {
        reply.body["errors"][0]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    };

    // Someone who isn't the author's friend: refused, saying no more.
    let stranger =
        write(json!({ "audience": "selected", "selected_profiles": ids(&[&bob, &cyd]) })).await;
    assert_eq!(
        (stranger.status, stranger.code()),
        (StatusCode::FORBIDDEN, Some("selected_not_friend"))
    );
    let nobody = write(json!({ "audience": "selected" })).await;
    assert_eq!(
        (nobody.status, field_code(&nobody).as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, "selected_empty")
    );
    // Roles given by standing can't be picked; nor can one the site lacks.
    for (role, code) in [
        ("guest", "role_not_selectable"),
        ("member", "role_not_selectable"),
        ("unconfirmed", "role_not_selectable"),
        ("pending", "role_not_selectable"),
        ("suspended", "role_not_selectable"),
        ("no_such_role", "unknown_role"),
    ] {
        let reply = write(json!({ "audience": "selected", "selected_roles": [role] })).await;
        assert_eq!(
            (reply.status, field_code(&reply).as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, code),
            "{role}"
        );
    }
    let public = write(json!({ "audience": "public", "selected_profiles": ids(&[&bob]) })).await;
    assert_eq!(
        (public.status, field_code(&public).as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, "not_selected")
    );
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            una_social::SocialSettings {
                max_selected: 1,
                ..una_social::SocialSettings::default()
            },
        )
        .await
        .unwrap();
    let many = write(json!({
        "audience": "selected", "selected_profiles": ids(&[&bob]), "selected_roles": ["premium"]
    }))
    .await;
    assert_eq!(
        (many.status, field_code(&many).as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, "too_many")
    );
    // The author picking themselves is left out.
    let fine = write(json!({
        "audience": "selected", "selected_profiles": ids(&[&ana]), "selected_roles": ["premium"]
    }))
    .await;
    assert_eq!(fine.status, StatusCode::CREATED, "{}", fine.body);
    assert_eq!(fine.body["selected"]["profiles"], json!([]));

    // Roles to pick from: every role but those given by standing.
    let roles = app.get("/api/v1/content/audience-roles", &ana.auth).await;
    let keys: Vec<&str> = roles
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap())
        .collect();
    assert!(
        keys.contains(&"premium")
            && keys.contains(&"moderator")
            && !["guest", "member", "unconfirmed", "pending", "suspended"]
                .iter()
                .any(|k| keys.contains(k)),
        "{keys:?}"
    );
    assert_eq!(
        app.get("/api/v1/content/audience-roles", &Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_edit_of_the_picks_takes_access_away_at_once(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    befriend(&app, &ana, &bob).await;
    befriend(&app, &ana, &cyd).await;
    // Bob follows Ana, so the post reaches his home feed.
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;
    let post = selected_post(&app, &ana, &[&bob], &[], json!({})).await;
    let id = post["id"].as_str().unwrap();
    app.kernel.run_pending().await.unwrap();
    let home = app.get("/api/v1/feeds/home", &bob.auth).await.body;
    let held = home["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["object"]["id"] == id)
        .expect("in Bob's home feed")
        .clone();
    let hold =
        json!({ "holds": [{ "type": "activity", "id": held["id"], "version": held["version"] }] });

    // An edit leaving the picks alone keeps them.
    let edited = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "title": "Renamed" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(picked_ids(&edited.body), ids(&[&bob]));
    assert!(sees(&app, &bob.auth, &post).await);

    // Bob is taken off: he loses it at once, and what he holds is gone.
    let edited = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "selected_profiles": ids(&[&cyd]) }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(picked_ids(&edited.body), ids(&[&cyd]));
    assert!(!sees(&app, &bob.auth, &post).await);
    assert!(sees(&app, &cyd.auth, &post).await);
    let synced = app.post("/api/v1/sync", &bob.auth, hold).await;
    assert_eq!(synced.status, StatusCode::OK, "{}", synced.body);
    assert_eq!(
        synced.body["changes"],
        json!([{ "type": "activity", "id": held["id"], "version": null, "data": null, "gone": true }])
    );

    // Picks come only with `selected`; another audience takes them away.
    let refused = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "audience": "friends", "selected_profiles": ids(&[&cyd]) }),
        )
        .await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.body
    );
    let friends = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "audience": "friends" }),
        )
        .await;
    assert_eq!(friends.status, StatusCode::OK, "{}", friends.body);
    assert_eq!(
        (&friends.body["audience"], &friends.body["selected"]),
        (&json!("friends"), &Value::Null)
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content_picks")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert!(sees(&app, &bob.auth, &post).await);
    // Back to `selected` with nobody named: a pick is needed again.
    let empty = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "audience": "selected" }),
        )
        .await;
    assert_eq!(
        empty.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        empty.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_picked_people_get_it_at_home_or_hear_of_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    for who in [&bob, &cyd] {
        befriend(&app, &ana, who).await;
        app.post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    }
    let reply = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({
                "body_html": "<p>Lunch, @bob and @cyd?</p>",
                "audience": "selected",
                "selected_profiles": ids(&[&bob]),
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(picked_ids(&reply.body["object"]), ids(&[&bob]));
    let item = reply.body["object"]["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();

    let inboxes: Vec<i64> = sqlx::query_scalar(
        "SELECT i.profile_id FROM feed_inbox i JOIN activities a ON a.id = i.activity_id
         WHERE a.object_id = $1 ORDER BY i.profile_id",
    )
    .bind(item.parse::<i64>().unwrap())
    .fetch_all(&pool)
    .await
    .unwrap();
    let mut expected = vec![ana.profile_id.get(), bob.profile_id.get()];
    expected.sort_unstable();
    assert_eq!(
        inboxes, expected,
        "the author and the picked friend, not the other follower"
    );

    let home = |who: &Member| {
        let auth = who.auth.clone();
        let app = &app;
        async move {
            app.get("/api/v1/feeds/home", &auth).await.body["items"]
                .as_array()
                .unwrap()
                .len()
        }
    };
    assert_eq!((home(&bob).await, home(&cyd).await), (1, 0));

    let mentioned = |who: &Member| {
        let auth = who.auth.clone();
        let app = &app;
        async move {
            app.get("/api/v1/notifications", &auth).await.body["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|n| n["kind"] == "social.mentioned")
                .count()
        }
    };
    assert_eq!((mentioned(&bob).await, mentioned(&cyd).await), (1, 0));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn in_a_group_only_picked_members_see_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    befriend(&app, &ana, &bob).await;
    befriend(&app, &ana, &cyd).await;
    let group = |visibility: &str| {
        let app = &app;
        let auth = ana.auth.clone();
        let visibility = visibility.to_owned();
        async move {
            let reply = app
                .post(
                    "/api/v1/groups",
                    &auth,
                    json!({ "display_name": format!("{visibility} club"), "visibility": visibility }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
            reply.body["id"].as_str().unwrap().to_owned()
        }
    };
    let open = group("public").await;
    let joined = app
        .post(
            &format!("/api/v1/groups/{open}/membership"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(joined.status.is_success(), "{}", joined.body);
    let post = selected_post(
        &app,
        &ana,
        &[&bob, &cyd],
        &[],
        json!({ "context_id": open }),
    )
    .await;
    assert_eq!(post["audience"], "selected");
    assert!(sees(&app, &bob.auth, &post).await);
    assert!(
        !sees(&app, &cyd.auth, &post).await,
        "picked, but not a member"
    );

    // A closed group's items are its members', except picked ones, which
    // stay for the picked members.
    let closed = group("closed").await;
    let post = selected_post(&app, &ana, &[&bob], &[], json!({ "context_id": closed })).await;
    assert_eq!(post["audience"], "selected");
    assert!(!sees(&app, &bob.auth, &post).await);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_friend_picked_later_gets_it_at_home(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    befriend(&app, &ana, &bob).await;
    befriend(&app, &ana, &cyd).await;
    let post = selected_post(&app, &ana, &[&bob], &[], json!({})).await;
    let id = post["id"].as_str().unwrap();
    app.kernel.run_pending().await.unwrap();
    let home = |who: &Member| {
        let auth = who.auth.clone();
        let app = &app;
        async move {
            app.get("/api/v1/feeds/home", &auth).await.body["items"]
                .as_array()
                .unwrap()
                .len()
        }
    };
    assert_eq!((home(&bob).await, home(&cyd).await), (1, 0));
    // Cyd is added: the post's own activity reaches his home feed, once,
    // however often the job runs; Bob, still picked, keeps his.
    let edited = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "selected_profiles": ids(&[&bob, &cyd]) }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!((home(&bob).await, home(&cyd).await), (1, 1));
    let rows: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM feed_inbox i JOIN activities a ON a.id = i.activity_id
         WHERE a.object_id = $1 AND i.profile_id = $2",
    )
    .bind(id.parse::<i64>().unwrap())
    .bind(cyd.profile_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_role_is_no_longer_picked(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query("INSERT INTO roles (key) VALUES ('patron'), ('crew')")
        .execute(&pool)
        .await
        .unwrap();
    let post = selected_post(&app, &ana, &[], &["crew", "patron"], json!({})).await;
    assert_eq!(post["selected"]["roles"], json!(["crew", "patron"]));
    // The same statement that deletes the role takes it off the item.
    sqlx::query("DELETE FROM roles WHERE key = 'patron'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let id = post["id"].as_str().unwrap();
    let after = app
        .get(&format!("/api/v1/posts/{id}"), &ana.auth)
        .await
        .body;
    assert_eq!(after["selected"]["roles"], json!(["crew"]));
    // Nor can the check be got round by writing SQL.
    let refused = sqlx::query("UPDATE content SET selected_roles = '{member}' WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .execute(&pool)
        .await;
    assert!(refused.is_err());
}

/// A role deleted while something else changes many of the items that pick
/// it, which takes them in the order of their ids: they are taken in that
/// order too, whatever order they are found in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_role_takes_its_items_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query("INSERT INTO roles (key) VALUES ('patron')")
        .execute(&pool)
        .await
        .unwrap();
    let mut posts = Vec::new();
    for _ in 0..3 {
        let post = selected_post(&app, &ana, &[], &["patron"], json!({})).await;
        posts.push(post["id"].as_str().unwrap().parse::<i64>().unwrap());
    }
    // The table has the first one last, as it has any row changed since it
    // was written.
    sqlx::query("UPDATE content SET updated_at = now() WHERE id = $1")
        .bind(posts[0])
        .execute(&pool)
        .await
        .unwrap();

    let mut gate = pool.begin().await.unwrap();
    una_content::hold_all(&mut gate, &posts[..1]).await.unwrap();
    let other = async {
        let mut tx = pool.begin().await.unwrap();
        let held = una_content::hold_all(&mut tx, &posts).await;
        tx.commit().await.unwrap();
        held
    };
    let deleted = async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        let delete = sqlx::query("DELETE FROM roles WHERE key = 'patron'").execute(&pool);
        futures::join!(delete, release).0
    };
    let (other, deleted) = futures::join!(other, deleted);
    deleted.unwrap();
    other.unwrap();
    let picked: i64 =
        sqlx::query_scalar("SELECT count(*) FROM content WHERE selected_roles <> '{}'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(picked, 0);
}
