//! Action menus on the rows of lists (`una_identity::row_actions`): what
//! each row of People, a profile's connections, a group's members, search,
//! the groups list, the lists of content and the feeds offers the viewer,
//! and Studio composing the menus.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_core::Clock;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    let modules: Vec<Arc<dyn una_kernel::Module>> = vec![
        Arc::new(una_admin::AdminModule),
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_fields::FieldsModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_search::SearchModule),
        Arc::new(una_layout::LayoutModule),
        Arc::new(una_groups::GroupsModule),
        Arc::new(una_posts::PostsModule),
        Arc::new(una_discussions::DiscussionsModule),
        Arc::new(una_timeline::TimelineModule),
        Arc::new(una_files::PhotosModule),
        Arc::new(una_files::VideosModule),
        Arc::new(una_files::FilesModule),
        Arc::new(una_albums::AlbumsModule),
        Arc::new(una_events::EventsModule),
    ];
    // Videos are served as uploaded, so tests don't need ffmpeg.
    let app = TestApp::with_config(pool, modules, |config| {
        let media = config.sections.get_mut("media").unwrap();
        media["transcode_videos"] = json!(false);
    })
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

async fn admin(app: &TestApp) -> Member {
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    boss
}

/// `action/state` of each action of the row about `id` in a list's items,
/// found as the row itself (People, search, groups) or its `profile`.
fn row(list: &Value, id: impl std::fmt::Display) -> Vec<String> {
    let id = id.to_string();
    let items = list
        .get("items")
        .unwrap_or(list)
        .as_array()
        .unwrap_or_else(|| panic!("no items in {list}"));
    let item = items
        .iter()
        .find(|i| i["id"] == id.as_str() || i["profile"]["id"] == id.as_str())
        .unwrap_or_else(|| panic!("no row {id} in {list}"));
    item["actions"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|a| {
                    format!(
                        "{}/{}",
                        a["action"].as_str().unwrap(),
                        a["state"].as_str().unwrap()
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn ids(list: &Value) -> Vec<String> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap().to_owned())
        .collect()
}

async fn put_menu(app: &TestApp, who: &Member, name: &str, actions: &[&str]) -> una_testkit::Reply {
    let items: Vec<Value> = actions
        .iter()
        .map(|a| json!({ "label": a, "target": { "type": "row_action", "action": a } }))
        .collect();
    app.put(
        &format!("/api/v1/admin/layout/menus/{name}"),
        &who.auth,
        json!({ "items": items }),
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_offer_what_the_menus_hold(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );

    // Guests are offered nothing, and read nothing for it.
    let people = app.get("/api/v1/people", &Auth::None).await.body;
    assert!(row(&people, ana.profile_id).is_empty());

    // The starting `profile_row` is Follow: on everyone but the viewer's own.
    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert_eq!(row(&people, ana.profile_id), ["graph.follow/follow"]);
    assert!(
        row(&people, bob.profile_id).is_empty(),
        "nothing on one's own row"
    );
    let first = &people["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == ana.profile_id.to_string())
        .unwrap()["actions"][0];
    assert_eq!(first["label_key"], "row_action.graph.follow.follow");
    assert_eq!(first["named_key"], "row_action.graph.follow.follow.named");
    assert_eq!(first["pressed"], false);
    assert_eq!(first["icon"], "user-plus");
    // The row is still the profile, with the actions beside its fields.
    assert!(people["items"][0]["display_name"].is_string());

    let followed = app
        .post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(followed.status, StatusCode::NO_CONTENT);
    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert_eq!(row(&people, ana.profile_id), ["graph.follow/following"]);

    // A profile's connections: bob among ana's followers, as cyd sees him.
    let followers = app
        .get(
            &format!("/api/v1/profiles/{}/followers", ana.profile_id),
            &cyd.auth,
        )
        .await
        .body;
    assert_eq!(row(&followers, bob.profile_id), ["graph.follow/follow"]);
    let following = app
        .get(
            &format!("/api/v1/profiles/{}/following", bob.profile_id),
            &bob.auth,
        )
        .await
        .body;
    assert_eq!(row(&following, ana.profile_id), ["graph.follow/following"]);
    // Guests see the list without actions.
    let followers = app
        .get(
            &format!("/api/v1/profiles/{}/followers", ana.profile_id),
            &Auth::None,
        )
        .await
        .body;
    assert!(row(&followers, bob.profile_id).is_empty());

    // Search results.
    let found = app.get("/api/v1/search/profiles?q=ana", &bob.auth).await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.body);
    assert_eq!(row(&found.body, ana.profile_id), ["graph.follow/following"]);
    // A page at a time, the same rows.
    let paged = app.get("/api/v1/search/people?q=ana", &bob.auth).await;
    assert_eq!(paged.status, StatusCode::OK, "{}", paged.body);
    assert_eq!(row(&paged.body, ana.profile_id), ["graph.follow/following"]);

    // Across a block nothing is offered (a moderator's member list shows
    // both sides of one).
    let blocked = app
        .post(
            &format!("/api/v1/profiles/{}/block", cyd.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(blocked.status, StatusCode::NO_CONTENT);

    // Groups: Join on an open group, Ask to join on one that approves
    // members, nothing on one joined by invitation only.
    let group = |name: &'static str, policy: &'static str| {
        let app = &app;
        let ana = &ana;
        async move {
            let made = app
                .post(
                    "/api/v1/groups",
                    &ana.auth,
                    json!({ "display_name": name, "join_policy": policy }),
                )
                .await;
            assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
            made.body["id"].as_str().unwrap().to_owned()
        }
    };
    let open = group("Open door", "open").await;
    let asks = group("Ask first", "approval").await;
    let invited = group("By invitation", "invite").await;
    let groups = app.get("/api/v1/groups", &bob.auth).await.body;
    assert_eq!(row(&groups, &open), ["groups.join/join"]);
    assert_eq!(row(&groups, &asks), ["groups.join/ask"]);
    assert!(row(&groups, &invited).is_empty());
    // The owner is a member: nothing to join.
    let groups_ana = app.get("/api/v1/groups", &ana.auth).await.body;
    assert!(row(&groups_ana, &open).is_empty());
    assert!(
        row(&app.get("/api/v1/groups", &Auth::None).await.body, &open).is_empty(),
        "guests are offered nothing"
    );
    for g in [&open, &asks] {
        let joined = app
            .post(
                &format!("/api/v1/groups/{g}/membership"),
                &bob.auth,
                json!({}),
            )
            .await;
        assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    }
    let groups = app.get("/api/v1/groups", &bob.auth).await.body;
    assert!(
        row(&groups, &open).is_empty(),
        "a member has nothing to join"
    );
    assert_eq!(row(&groups, &asks), ["groups.join/requested"]);
    // A group's own answer carries none.
    assert!(
        app.get(&format!("/api/v1/groups/{open}"), &bob.auth)
            .await
            .body
            .get("actions")
            .is_none()
    );

    // A group's members are rows of profiles.
    let members = app
        .get(&format!("/api/v1/groups/{open}/members"), &cyd.auth)
        .await
        .body;
    assert_eq!(row(&members, bob.profile_id), ["graph.follow/follow"]);
    assert!(
        members["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["profile"]["id"] != ana.profile_id.to_string()),
        "ana blocks cyd: she isn't listed for him"
    );
    // A moderator's lists of requests carry no row actions.
    let pending = app
        .get(
            &format!("/api/v1/groups/{asks}/members?status=pending"),
            &ana.auth,
        )
        .await
        .body;
    assert!(row(&pending, bob.profile_id).is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_compose_row_menus_in_studio(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let boss = admin(&app).await;

    // The catalog Studio picks from.
    let catalog = app
        .get("/api/v1/admin/layout/row-actions", &boss.auth)
        .await;
    assert_eq!(catalog.status, StatusCode::OK, "{}", catalog.body);
    let names: Vec<&str> = catalog.body["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    for name in [
        "identity.dismiss",
        "graph.follow",
        "graph.friend",
        "groups.join",
        "social.feature",
        "events.rsvp",
    ] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    let menus: Vec<(&str, &str)> = catalog.body["menus"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m["subject"].as_str().unwrap()))
        .collect();
    assert!(menus.contains(&("profile_row", "profile")) && menus.contains(&("group_row", "group")));
    for menu in [
        "discussion_row",
        "post_row",
        "media_row",
        "album_row",
        "event_row",
        "feed_row",
    ] {
        assert!(menus.contains(&(menu, "content")), "{menu} in {menus:?}");
    }
    assert_eq!(
        app.get("/api/v1/admin/layout/row-actions", &ana.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.get("/api/v1/admin/layout/row-actions", &Auth::None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let all = app.get("/api/v1/admin/layout/menus", &boss.auth).await.body;
    let profile_row = all
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "profile_row")
        .unwrap();
    assert_eq!(profile_row["kind"], "actions");
    assert_eq!(profile_row["subject"], "profile");
    assert_eq!(
        profile_row["items"][0]["target"],
        json!({ "type": "row_action", "action": "graph.follow" })
    );
    // The menus of content's lists, as seeded: the shared actions, Delete last.
    let shared = [
        "social.edit",
        "social.favorite",
        "social.feature",
        "social.report",
        "social.delete",
    ];
    for (name, own) in [
        ("post_row", None),
        ("media_row", None),
        ("album_row", None),
        ("event_row", Some("events.rsvp")),
        ("feed_row", None),
    ] {
        let menu = all
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap_or_else(|| panic!("{name} is seeded"));
        assert_eq!(
            (&menu["kind"], &menu["subject"]),
            (&json!("actions"), &json!("content"))
        );
        let actions: Vec<&str> = menu["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["target"]["action"].as_str().unwrap())
            .collect();
        let expected: Vec<&str> = own.into_iter().chain(shared).collect();
        assert_eq!(actions, expected, "{name}");
    }
    let main = all
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "main")
        .unwrap();
    assert_eq!(main["kind"], "links");
    assert_eq!(main["subject"], Value::Null);

    // Friend, Dismiss and Follow, in that order; Friend for moderators only.
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/profile_row",
            &boss.auth,
            json!({ "items": [
                { "label": "Friend", "target": { "type": "row_action", "action": "graph.friend" } },
                { "label": "Dismiss", "target": { "type": "row_action", "action": "identity.dismiss" } },
                { "label": "Follow", "target": { "type": "row_action", "action": "graph.follow" } },
                { "label": "Staff", "target": { "type": "row_action", "action": "graph.friend" }, "visible_to": ["moderator"], "enabled": false },
            ] }),
        )
        .await;
    assert_eq!(
        saved.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the same action twice"
    );
    assert_eq!(saved.body["errors"][0]["field"], "items[3].target");
    assert_eq!(saved.body["errors"][0]["code"], "duplicate_action");
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/profile_row",
            &boss.auth,
            json!({ "items": [
                { "label": "Friend", "target": { "type": "row_action", "action": "graph.friend" }, "visible_to": ["moderator"] },
                { "label": "Dismiss", "target": { "type": "row_action", "action": "identity.dismiss" } },
                { "label": "Follow", "target": { "type": "row_action", "action": "graph.follow" } },
            ] }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["kind"], "actions");
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'layout.menu_saved' AND target = 'profile_row'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1, "the save is audited");

    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert_eq!(
        row(&people, ana.profile_id),
        ["identity.dismiss/dismiss", "graph.follow/follow"],
        "Friend shows to moderators only"
    );
    app.grant(&bob, "moderator").await;
    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert_eq!(
        row(&people, ana.profile_id),
        [
            "graph.friend/add",
            "identity.dismiss/dismiss",
            "graph.follow/follow"
        ]
    );
    // Dismiss is People's: a profile's connections leave it out.
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;
    let followers = app
        .get(
            &format!("/api/v1/profiles/{}/followers", ana.profile_id),
            &ana.auth,
        )
        .await
        .body;
    assert_eq!(row(&followers, bob.profile_id), ["graph.follow/follow"]);
    // The friend control follows the request both ways.
    let asked = app
        .post(
            &format!("/api/v1/profiles/{}/friend", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(asked.status, StatusCode::OK);
    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert_eq!(row(&people, ana.profile_id)[0], "graph.friend/accept");

    // An empty menu offers nothing.
    let emptied = put_menu(&app, &boss, "profile_row", &[]).await;
    assert_eq!(emptied.status, StatusCode::OK, "{}", emptied.body);
    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert!(row(&people, ana.profile_id).is_empty());

    // What a row menu may hold.
    let refused = |reply: una_testkit::Reply, field: &str, code: &str| {
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        assert_eq!(reply.body["errors"][0]["field"], field, "{}", reply.body);
        assert_eq!(reply.body["errors"][0]["code"], code, "{}", reply.body);
    };
    refused(
        put_menu(&app, &boss, "profile_row", &["groups.join"]).await,
        "items[0].target",
        "unknown_action",
    );
    refused(
        put_menu(&app, &boss, "profile_row", &["graph.nope"]).await,
        "items[0].target",
        "unknown_action",
    );
    refused(
        app.put(
            "/api/v1/admin/layout/menus/profile_row",
            &boss.auth,
            json!({ "items": [{ "label": "Home", "target": { "type": "route", "path": "/" } }] }),
        )
        .await,
        "items[0].target",
        "invalid_target",
    );
    refused(
        app.put(
            "/api/v1/admin/layout/menus/profile_row",
            &boss.auth,
            json!({ "items": [{ "label": "Follow", "target": { "type": "row_action", "action": "graph.follow" }, "children": [
                { "label": "Friend", "target": { "type": "row_action", "action": "graph.friend" } },
            ] }] }),
        )
        .await,
        "items[0].children",
        "too_deep",
    );
    refused(
        put_menu(&app, &boss, "footer", &["graph.follow"]).await,
        "items[0].target",
        "invalid_target",
    );
    refused(
        put_menu(&app, &boss, "group_row", &["graph.follow"]).await,
        "items[0].target",
        "unknown_action",
    );
    assert_eq!(
        put_menu(&app, &ana, "profile_row", &["graph.follow"])
            .await
            .status,
        StatusCode::FORBIDDEN,
        "members don't edit menus"
    );
    // A row menu is no menu of links: not for the frame's slots, and empty
    // when read as one.
    let slot = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "rail_menu": "profile_row", "bar_menu": "application", "account_menu": "account", "bar_items": 4 }),
        )
        .await;
    assert_eq!(
        slot.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        slot.body
    );
    assert_eq!(slot.body["errors"][0]["code"], "unknown_menu");
    let restored = put_menu(&app, &boss, "profile_row", &["graph.follow"]).await;
    assert_eq!(restored.status, StatusCode::OK);
    let read = app.get("/api/v1/layout/menus/profile_row", &bob.auth).await;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.body["items"], json!([]));

    // Deleted, it offers nothing; saved again, it is a row menu again.
    assert_eq!(
        app.delete("/api/v1/admin/layout/menus/profile_row", &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert!(
        row(
            &app.get("/api/v1/people", &bob.auth).await.body,
            ana.profile_id
        )
        .is_empty()
    );
    let again = put_menu(&app, &boss, "profile_row", &["graph.follow"]).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.body);
    assert_eq!(again.body["kind"], "actions");
    assert_eq!(
        row(
            &app.get("/api/v1/people", &bob.auth).await.body,
            ana.profile_id
        ),
        ["graph.follow/following"]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn dismissed_people_leave_people_while_the_menu_offers_dismiss(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let boss = admin(&app).await;
    let dismiss = |who: &Member, id: una_core::Id| {
        let (app, auth) = (&app, who.auth.clone());
        async move {
            app.post(&format!("/api/v1/profiles/{id}/dismiss"), &auth, json!({}))
                .await
        }
    };

    assert_eq!(
        dismiss(&bob, ana.profile_id).await.status,
        StatusCode::NO_CONTENT
    );
    // Not offered: People still lists her.
    assert!(
        ids(&app.get("/api/v1/people", &bob.auth).await.body).contains(&ana.profile_id.to_string())
    );

    let saved = put_menu(
        &app,
        &boss,
        "profile_row",
        &["graph.follow", "identity.dismiss"],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let people = app.get("/api/v1/people", &bob.auth).await.body;
    assert!(
        !ids(&people).contains(&ana.profile_id.to_string()),
        "dismissed"
    );
    assert_eq!(
        row(&people, cyd.profile_id),
        ["graph.follow/follow", "identity.dismiss/dismiss"]
    );
    // Only for bob: others still see her, and she is still found.
    assert!(
        ids(&app.get("/api/v1/people", &cyd.auth).await.body).contains(&ana.profile_id.to_string())
    );
    assert!(
        ids(&app.get("/api/v1/people", &Auth::None).await.body)
            .contains(&ana.profile_id.to_string())
    );
    let found = app
        .get("/api/v1/search/profiles?q=ana", &bob.auth)
        .await
        .body;
    assert_eq!(
        row(&found, ana.profile_id),
        ["graph.follow/follow"],
        "no Dismiss in search"
    );
    // The featured list leaves her out too.
    for p in [ana.profile_id, cyd.profile_id] {
        let featured = app
            .put(
                &format!("/api/v1/profiles/{p}/featured"),
                &boss.auth,
                json!({}),
            )
            .await;
        assert_eq!(featured.status, StatusCode::NO_CONTENT, "{}", featured.body);
    }
    let featured = app
        .get("/api/v1/people?featured=true", &bob.auth)
        .await
        .body;
    assert_eq!(ids(&featured), [cyd.profile_id.to_string()]);

    // Again changes nothing; one's own, someone unknown and guests are refused.
    assert_eq!(
        dismiss(&bob, ana.profile_id).await.status,
        StatusCode::NO_CONTENT
    );
    let own = dismiss(&bob, bob.profile_id).await;
    assert_eq!(own.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(own.body["errors"][0]["code"], "own_profile");
    assert_eq!(
        dismiss(&bob, una_core::Id::from_raw(42)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.post(
            &format!("/api/v1/profiles/{}/dismiss", ana.profile_id),
            &Auth::None,
            json!({})
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );

    // Undone, she is back.
    let undone = app
        .delete(
            &format!("/api/v1/profiles/{}/dismiss", ana.profile_id),
            &bob.auth,
        )
        .await;
    assert_eq!(undone.status, StatusCode::NO_CONTENT);
    assert!(
        ids(&app.get("/api/v1/people", &bob.auth).await.body).contains(&ana.profile_id.to_string())
    );

    // Dismissed again, then the menu stops offering Dismiss: she is back.
    dismiss(&bob, ana.profile_id).await;
    assert!(
        !ids(&app.get("/api/v1/people", &bob.auth).await.body)
            .contains(&ana.profile_id.to_string())
    );
    put_menu(&app, &boss, "profile_row", &["graph.follow"]).await;
    assert!(
        ids(&app.get("/api/v1/people", &bob.auth).await.body).contains(&ana.profile_id.to_string())
    );
}

/// A page costs one query more than a guest's for each source its menu's
/// actions read (the graph's ties; Dismiss reads nothing), however many
/// rows it has.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn row_actions_cost_a_query_a_source_not_a_row(pool: PgPool) {
    let app = app(&pool).await;
    let bob = app.member("bob").await;
    for name in ["ana", "cyd", "dan", "eve"] {
        app.member(name).await;
    }
    let boss = admin(&app).await;
    let saved = put_menu(
        &app,
        &boss,
        "profile_row",
        &["graph.friend", "identity.dismiss", "graph.follow"],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    // The session read and kept first: what is counted is the list.
    app.get("/api/v1/people", &bob.auth).await;
    let cost = |limit: u32| {
        let (app, auth) = (&app, bob.auth.clone());
        async move {
            let path = format!("/api/v1/people?limit={limit}");
            let (reply, n) = app.count_queries(|| app.get(&path, &auth)).await;
            assert_eq!(reply.status, StatusCode::OK);
            assert_eq!(
                reply.body["items"].as_array().unwrap().len(),
                limit as usize
            );
            (n, reply.body)
        }
    };
    let (one, _) = cost(1).await;
    let (three, page) = cost(3).await;
    assert_eq!(one, three, "a page of 3 costs what a page of 1 does");
    assert!(
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["actions"].as_array().is_some_and(|a| a.len() == 3)
                || i["id"] == bob.profile_id.to_string())
    );
    let emptied = put_menu(&app, &boss, "profile_row", &["identity.dismiss"]).await;
    assert_eq!(emptied.status, StatusCode::OK);
    let (without_ties, _) = cost(3).await;
    assert_eq!(without_ties + 1, three, "the ties are one query");
}

/// Staff who may only read a held discussion are offered nothing that takes
/// part in it, in the answer to their own change as when they open it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_to_a_discussion_offers_no_more_than_opening_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, staff) = (app.member("ana").await, app.member("mod").await);
    app.grant(&staff, "moderator").await;
    let held = start(&app, &ana, "Held", true).await;
    sqlx::query("UPDATE content SET moderation = 'pending' WHERE id = $1")
        .bind(held.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let uri = format!("/api/v1/discussions/{held}");
    let opened = app.get(&uri, &staff.auth).await;
    assert_eq!(opened.status, StatusCode::OK, "{}", opened.body);
    let pinned = app
        .post(&format!("{uri}/pin"), &staff.auth, json!({}))
        .await;
    assert_eq!(pinned.status, StatusCode::OK, "{}", pinned.body);
    for (answer, pin) in [(opened, "pin"), (pinned, "pinned")] {
        let actions = row(&json!([answer.body]), &held);
        assert!(
            actions.contains(&format!("discussions.pin/{pin}")),
            "{actions:?}"
        );
        for part in [
            "social.favorite/",
            "social.report/",
            "discussions.subscribe/",
        ] {
            assert!(!actions.iter().any(|a| a.starts_with(part)), "{actions:?}");
        }
    }
}

/// `action/state` of each action on the discussion `id` of a page.
fn discussion(page: &Value, id: &str) -> Vec<String> {
    row(page, id)
}

async fn start(app: &TestApp, who: &Member, title: &str, resolvable: bool) -> String {
    let reply = app
        .post(
            "/api/v1/discussions",
            &who.auth,
            json!({ "title": title, "body_html": "<p>Its body.</p>", "resolvable": resolvable }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discussion_rows_offer_what_each_viewer_may_do(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let question = start(&app, &ana, "How do I add a menu?", true).await;
    let list = |who: Auth| {
        let app = &app;
        async move {
            let page = app.get("/api/v1/discussions", &who).await;
            assert_eq!(page.status, StatusCode::OK, "{}", page.body);
            page.body
        }
    };

    // The seeded menu, as each viewer may use it: the author starts subscribed and has seen it.
    assert_eq!(
        discussion(&list(ana.auth.clone()).await, &question),
        [
            "social.favorite/favorite",
            "discussions.subscribe/subscribed",
            "social.edit/edit",
            "discussions.resolve/resolve",
            "social.delete/delete"
        ]
    );
    // Another member: nothing to manage, theirs to follow, read and report.
    assert_eq!(
        discussion(&list(bob.auth.clone()).await, &question),
        [
            "social.favorite/favorite",
            "discussions.subscribe/subscribe",
            "discussions.mark_read/mark_read",
            "social.report/report"
        ]
    );
    // A moderator manages any.
    assert_eq!(
        discussion(&list(mod_.auth.clone()).await, &question),
        [
            "social.favorite/favorite",
            "discussions.subscribe/subscribe",
            "discussions.mark_read/mark_read",
            "social.edit/edit",
            "discussions.resolve/resolve",
            "discussions.pin/pin",
            "discussions.lock/lock",
            "social.report/report",
            "social.delete/delete"
        ]
    );
    // Guests are offered nothing.
    let guests = list(Auth::None).await;
    assert!(discussion(&guests, &question).is_empty());

    // Locked, the author no longer edits it (as PATCH refuses), nor follows new replies that can't come; the
    // moderator's menu says where it stands.
    let lock = app
        .post(
            &format!("/api/v1/discussions/{question}/lock"),
            &mod_.auth,
            json!({}),
        )
        .await;
    assert_eq!(lock.status, StatusCode::OK, "{}", lock.body);
    app.post(
        &format!("/api/v1/discussions/{question}/pin"),
        &mod_.auth,
        json!({}),
    )
    .await;
    let theirs = list(ana.auth.clone()).await;
    assert!(!discussion(&theirs, &question).contains(&"social.edit/edit".to_owned()));
    let one = app
        .get(&format!("/api/v1/discussions/{question}"), &ana.auth)
        .await;
    assert_eq!(one.body["viewer"]["can_edit"], false, "{}", one.body);
    assert_eq!(
        one.body["actions"], theirs["items"][0]["actions"],
        "the page's menu is the list's"
    );
    let moderated = discussion(&list(mod_.auth.clone()).await, &question);
    for state in [
        "discussions.pin/pinned",
        "discussions.lock/locked",
        "social.edit/edit",
    ] {
        assert!(
            moderated.contains(&state.to_owned()),
            "{state} in {moderated:?}"
        );
    }

    // Studio narrows the menu: pin for admins alone, and no report at all.
    let boss = admin(&app).await;
    let menus = app.get("/api/v1/admin/layout/menus", &boss.auth).await.body;
    let seeded = menus
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "discussion_row")
        .unwrap();
    assert_eq!(
        (&seeded["kind"], &seeded["subject"]),
        (&json!("actions"), &json!("content"))
    );
    let items: Vec<Value> = seeded["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["target"]["action"] != "social.report")
        .map(|i| {
            let mut i = i.clone();
            if i["target"]["action"] == "discussions.pin" {
                i["visible_to"] = json!(["admin"]);
            }
            i
        })
        .collect();
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/discussion_row",
            &boss.auth,
            json!({ "items": items }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let narrowed = discussion(&list(mod_.auth.clone()).await, &question);
    assert!(
        !narrowed
            .iter()
            .any(|a| a.starts_with("discussions.pin") || a.starts_with("social.report")),
        "{narrowed:?}"
    );
    assert!(
        discussion(&list(boss.auth.clone()).await, &question)
            .contains(&"discussions.pin/pinned".to_owned())
    );

    // A content menu holds content's actions, and a discussion's in the discussions' menu alone.
    for (menu, action) in [
        ("discussion_row", "graph.follow"),
        ("profile_row", "discussions.pin"),
    ] {
        let refused = put_menu(&app, &boss, menu, &[action]).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.body
        );
        assert_eq!(
            refused.body["errors"][0]["code"], "unknown_action",
            "{}",
            refused.body
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discussion_row_actions_cost_no_query(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for i in 0..3 {
        start(&app, &ana, &format!("Topic {i}"), i % 2 == 0).await;
    }
    let boss = admin(&app).await;
    app.get("/api/v1/discussions", &ana.auth).await;
    let cost = || {
        let (app, auth) = (&app, ana.auth.clone());
        async move {
            let (reply, n) = app
                .count_queries(|| app.get("/api/v1/discussions?limit=3", &auth))
                .await;
            assert_eq!(reply.status, StatusCode::OK);
            (n, reply.body)
        }
    };
    let (with_menu, page) = cost().await;
    assert!(
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["actions"].as_array().is_some_and(|a| !a.is_empty()))
    );
    let emptied = put_menu(&app, &boss, "discussion_row", &[]).await;
    assert_eq!(emptied.status, StatusCode::OK, "{}", emptied.body);
    let (without, page) = cost().await;
    assert!(
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i.get("actions").is_none())
    );
    assert_eq!(with_menu, without, "a row's actions read nothing more");
}

/// `action/state` of each action on the item `id` of a feed's page.
fn feed_row(page: &Value, id: &str) -> Vec<String> {
    let items = page["items"].as_array().unwrap();
    let item = items
        .iter()
        .find(|a| a["object"]["id"] == id)
        .unwrap_or_else(|| panic!("no item {id} in {page}"));
    row(&json!([item["object"]]), id)
}

/// The id in a created item's answer: an activity's object, or the item.
async fn create(app: &TestApp, who: &Member, path: &str, body: Value) -> String {
    let reply = app.post(path, &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let id = &reply.body["object"]["id"];
    id.as_str()
        .or_else(|| reply.body["id"].as_str())
        .unwrap()
        .to_owned()
}

async fn new_post(app: &TestApp, who: &Member, title: &str) -> String {
    let body = json!({ "title": title, "body_html": "<p>Its body.</p>" });
    create(app, who, "/api/v1/posts", body).await
}

/// An event `hours` from now (negative: ago).
async fn new_event(
    app: &TestApp,
    who: &Member,
    title: &str,
    hours: i64,
    capacity: Option<i32>,
) -> String {
    let starts = app.clock.now() + chrono::Duration::hours(hours);
    let body = json!({ "title": title, "starts_at": starts, "timezone": "Europe/Berlin", "capacity": capacity });
    create(app, who, "/api/v1/events", body).await
}

/// Enough of an MP4 for the type sniffer.
fn mp4() -> Vec<u8> {
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2");
    bytes.extend_from_slice(&[0; 64]);
    bytes
}

/// A 1×1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

const PDF: &[u8] =
    b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n";

/// The id of the first item made of an upload at `path` (`/photos`,
/// `/videos`, `/files`).
async fn new_media(app: &TestApp, who: &Member, path: &str, name: &str, bytes: &[u8]) -> String {
    let upload = app.upload(&who.auth, name, bytes).await;
    assert_eq!(upload.status, StatusCode::CREATED, "{}", upload.body);
    let id = &upload.body["id"];
    let body = if path.ends_with("videos") {
        json!({ "media_id": id })
    } else {
        json!({ "media_ids": [id] })
    };
    let reply = app.post(&format!("/api/v1{path}"), &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let item = if reply.body.is_array() {
        &reply.body[0]
    } else {
        &reply.body
    };
    item["id"].as_str().unwrap().to_owned()
}

async fn get(app: &TestApp, path: &str, who: &Auth) -> Value {
    let reply = app.get(path, who).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn post_rows_offer_what_each_viewer_may_do(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = new_post(&app, &ana, "Spring notes").await;
    let rows = |who: Auth| {
        let (app, post) = (&app, post.clone());
        async move { row(&get(app, "/api/v1/posts", &who).await, &post) }
    };

    // The seeded `post_row`, as each viewer may use it.
    assert_eq!(
        rows(ana.auth.clone()).await,
        [
            "social.edit/edit",
            "social.favorite/favorite",
            "social.delete/delete"
        ]
    );
    assert_eq!(
        rows(bob.auth.clone()).await,
        ["social.favorite/favorite", "social.report/report"]
    );
    assert_eq!(
        rows(mod_.auth.clone()).await,
        [
            "social.edit/edit",
            "social.favorite/favorite",
            "social.feature/feature",
            "social.report/report",
            "social.delete/delete"
        ]
    );
    assert!(
        rows(Auth::None).await.is_empty(),
        "guests are offered nothing"
    );

    // Featured, the moderator's menu says so; a post's page offers what its row does.
    let featured = app
        .put(
            &format!("/api/v1/content/{post}/featured"),
            &mod_.auth,
            json!({}),
        )
        .await;
    assert_eq!(featured.status, StatusCode::NO_CONTENT, "{}", featured.body);
    assert!(
        rows(mod_.auth.clone())
            .await
            .contains(&"social.feature/featured".to_owned())
    );
    let one = get(&app, &format!("/api/v1/posts/{post}"), &bob.auth).await;
    let listed = get(&app, "/api/v1/posts", &bob.auth).await;
    assert_eq!(one["actions"], listed["items"][0]["actions"]);
    // A member's own posts list it too.
    let mine = get(&app, "/api/v1/me/posts?state=published", &ana.auth).await;
    assert_eq!(row(&mine, &post)[0], "social.edit/edit");

    // Studio narrows it: no report.
    let boss = admin(&app).await;
    let saved = put_menu(
        &app,
        &boss,
        "post_row",
        &["social.edit", "social.favorite", "social.delete"],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(rows(bob.auth.clone()).await, ["social.favorite/favorite"]);
    // A kind's own actions stay in its own menus.
    for (menu, action) in [
        ("post_row", "events.rsvp"),
        ("event_row", "discussions.pin"),
        ("feed_row", "events.rsvp"),
        ("media_row", "discussions.lock"),
    ] {
        let refused = put_menu(&app, &boss, menu, &[action]).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{menu}: {}",
            refused.body
        );
        assert_eq!(refused.body["errors"][0]["code"], "unknown_action");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn media_rows_offer_the_same_in_album_items(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let upload = app.upload(&ana.auth, "trip.mp4", &mp4()).await;
    assert_eq!(upload.status, StatusCode::CREATED, "{}", upload.body);
    let album = create(
        &app,
        &ana,
        "/api/v1/albums",
        json!({ "title": "Trip", "media_ids": [upload.body["id"]] }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    let items = get(&app, &format!("/api/v1/albums/{album}/items"), &bob.auth).await;
    let video = items["items"][0]["id"].as_str().unwrap().to_owned();

    let theirs = ["social.favorite/favorite", "social.report/report"];
    let own = [
        "social.edit/edit",
        "social.favorite/favorite",
        "social.delete/delete",
    ];
    assert_eq!(row(&items, &video), theirs);
    let mine = get(&app, &format!("/api/v1/albums/{album}/items"), &ana.auth).await;
    assert_eq!(row(&mine, &video), own);
    // The album's video, as an album's item, offers what it does among videos.
    let videos = get(&app, "/api/v1/videos", &ana.auth).await;
    assert!(
        videos["items"].as_array().unwrap().is_empty(),
        "an album's videos are listed in the album"
    );
    let one = get(&app, &format!("/api/v1/videos/{video}"), &bob.auth).await;
    assert_eq!(row(&json!([one]), &video), theirs);
    let guests = get(&app, &format!("/api/v1/albums/{album}/items"), &Auth::None).await;
    assert!(row(&guests, &video).is_empty());

    // The album itself has its own menu.
    let albums = get(&app, "/api/v1/albums", &ana.auth).await;
    assert_eq!(row(&albums, &album), own);
    let albums = get(&app, "/api/v1/albums", &bob.auth).await;
    assert_eq!(row(&albums, &album), theirs);
    let staff = [
        "social.edit/edit",
        "social.favorite/favorite",
        "social.feature/feature",
        "social.report/report",
        "social.delete/delete",
    ];
    let albums = get(&app, "/api/v1/albums", &mod_.auth).await;
    assert_eq!(row(&albums, &album), staff);

    // Each family's own list offers them on its rows: its author, another
    // member and staff.
    for (path, name, bytes) in [
        ("/photos", "beach.png", PNG),
        ("/videos", "clip.mp4", &mp4()[..]),
        ("/files", "notes.pdf", PDF),
    ] {
        let id = new_media(&app, &ana, path, name, bytes).await;
        app.kernel.run_pending().await.unwrap();
        let list = |who: Auth| {
            let (app, id) = (&app, id.clone());
            async move { row(&get(app, &format!("/api/v1{path}"), &who).await, &id) }
        };
        assert_eq!(list(ana.auth.clone()).await, own, "{path}");
        assert_eq!(list(bob.auth.clone()).await, theirs, "{path}");
        assert_eq!(list(mod_.auth.clone()).await, staff, "{path}");
        assert!(list(Auth::None).await.is_empty(), "{path}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn event_rows_offer_rsvp_until_full_or_ended(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let meetup = new_event(&app, &ana, "Meetup", 24, Some(1)).await;
    let rows = |who: Auth| {
        let (app, meetup) = (&app, meetup.clone());
        async move {
            let one = get(app, &format!("/api/v1/events/{meetup}"), &who).await;
            row(&json!([one]), &meetup)
        }
    };

    // Going first, then the shared actions, Delete last.
    assert_eq!(
        rows(bob.auth.clone()).await,
        [
            "events.rsvp/attend",
            "social.favorite/favorite",
            "social.report/report"
        ]
    );
    let listed = get(&app, "/api/v1/events", &bob.auth).await;
    assert_eq!(row(&listed, &meetup)[0], "events.rsvp/attend");
    assert_eq!(
        rows(ana.auth.clone()).await,
        [
            "events.rsvp/attend",
            "social.edit/edit",
            "social.favorite/favorite",
            "social.delete/delete"
        ]
    );
    assert!(rows(Auth::None).await.is_empty());

    // Cyd takes the one place: Going is theirs to take back, and nobody else's to press.
    let going = app
        .put(
            &format!("/api/v1/events/{meetup}/rsvp"),
            &cyd.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(going.status, StatusCode::OK, "{}", going.body);
    assert_eq!(rows(cyd.auth.clone()).await[0], "events.rsvp/attending");
    let full = rows(bob.auth.clone()).await;
    assert!(
        !full.iter().any(|a| a.starts_with("events.rsvp")),
        "{full:?}"
    );
    let refused = app
        .put(
            &format!("/api/v1/events/{meetup}/rsvp"),
            &bob.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert_eq!(refused.code(), Some("event_full"), "as the route says");

    // Over: nobody is offered to go, and cyd may still take it back.
    sqlx::query("UPDATE events SET capacity = NULL, starts_at = $2, ends_at = NULL WHERE id = $1")
        .bind(meetup.parse::<i64>().unwrap())
        .bind(app.clock.now() - chrono::Duration::hours(2))
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let ended = rows(bob.auth.clone()).await;
    assert!(
        !ended.iter().any(|a| a.starts_with("events.rsvp")),
        "{ended:?}"
    );
    assert_eq!(rows(cyd.auth.clone()).await[0], "events.rsvp/attending");
    let past = new_event(&app, &ana, "Last year", -2, None).await;
    let one = get(&app, &format!("/api/v1/events/{past}"), &bob.auth).await;
    assert!(
        !row(&json!([one]), &past)
            .iter()
            .any(|a| a.starts_with("events.rsvp"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn feed_rows_decide_edit_and_delete_by_kind(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let said = create(
        &app,
        &ana,
        "/api/v1/feed-posts",
        json!({ "body_html": "<p>Hello</p>" }),
    )
    .await;
    let post = new_post(&app, &ana, "A post").await;
    let question = start(&app, &ana, "A question", false).await;
    let group = create(
        &app,
        &bob,
        "/api/v1/groups",
        json!({ "display_name": "Club", "join_policy": "open" }),
    )
    .await;
    for who in [&ana, &cyd] {
        let joined = app
            .post(
                &format!("/api/v1/groups/{group}/membership"),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(joined.status.is_success(), "{}", joined.body);
    }
    let news = create(
        &app,
        &ana,
        "/api/v1/feed-posts",
        json!({ "body_html": "<p>Club news</p>", "context_id": group }),
    )
    .await;
    // Another kind in the group, decided by its own rules.
    let notes = create(
        &app,
        &ana,
        "/api/v1/posts",
        json!({ "title": "Club notes", "body_html": "<p>Notes.</p>", "context_id": group }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    let public = |who: Auth| {
        let app = &app;
        async move { get(app, "/api/v1/feeds/public", &who).await }
    };

    // Their author edits a feed post and a post here, and a discussion in its own page only (it may be locked).
    let theirs = public(ana.auth.clone()).await;
    let own = [
        "social.edit/edit",
        "social.favorite/favorite",
        "social.delete/delete",
    ];
    assert_eq!(feed_row(&theirs, &said), own);
    assert_eq!(feed_row(&theirs, &post), own);
    assert_eq!(
        feed_row(&theirs, &question),
        ["social.favorite/favorite", "social.delete/delete"]
    );
    // Another member: theirs to favorite and report.
    let bobs = public(bob.auth.clone()).await;
    assert_eq!(
        feed_row(&bobs, &post),
        ["social.favorite/favorite", "social.report/report"]
    );
    // A moderator edits any post and discussion, never someone's feed post, and deletes any.
    let staff = public(mod_.auth.clone()).await;
    assert_eq!(
        feed_row(&staff, &said),
        [
            "social.favorite/favorite",
            "social.feature/feature",
            "social.report/report",
            "social.delete/delete"
        ]
    );
    for id in [&post, &question] {
        assert_eq!(
            feed_row(&staff, id),
            [
                "social.edit/edit",
                "social.favorite/favorite",
                "social.feature/feature",
                "social.report/report",
                "social.delete/delete"
            ]
        );
    }
    // The group's moderator deletes what is posted in it.
    let club = get(
        &app,
        &format!("/api/v1/profiles/{group}/timeline"),
        &bob.auth,
    )
    .await;
    let moderated = [
        "social.favorite/favorite",
        "social.report/report",
        "social.delete/delete",
    ];
    assert_eq!(feed_row(&club, &news), moderated);
    assert_eq!(feed_row(&club, &notes), moderated);
    // A plain member of the group deletes neither.
    let members = get(
        &app,
        &format!("/api/v1/profiles/{group}/timeline"),
        &cyd.auth,
    )
    .await;
    let plain = ["social.favorite/favorite", "social.report/report"];
    assert_eq!(feed_row(&members, &news), plain);
    assert_eq!(feed_row(&members, &notes), plain);
    // Guests are offered nothing; the documented viewer still says feed posts alone are edited here.
    let guests = public(Auth::None).await;
    assert!(feed_row(&guests, &post).is_empty());
    let item = theirs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["object"]["id"] == post.as_str())
        .unwrap();
    assert_eq!(item["object"]["viewer"]["can_edit"], false);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_item_staff_only_read_offers_nothing_that_takes_part(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let later = app.clock.now() + chrono::Duration::days(1);
    let body = json!({
        "title": "Next week", "body_html": "<p>Soon.</p>",
        "status": "scheduled", "publish_at": later,
    });
    let post = create(&app, &ana, "/api/v1/posts", body).await;

    // Not published yet: a moderator opens it to read it
    // (`content.view_unpublished`), and is offered what they may do to it,
    // not favoriting or reporting it, which its routes refuse.
    let one = get(&app, &format!("/api/v1/posts/{post}"), &mod_.auth).await;
    assert_eq!(
        row(&json!([one]), &post),
        [
            "social.edit/edit",
            "social.feature/feature",
            "social.delete/delete"
        ]
    );
    let refused = app
        .put(
            &format!("/api/v1/content/{post}/favorite"),
            &mod_.auth,
            json!({}),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
    // Its author takes part in their own.
    let theirs = get(&app, &format!("/api/v1/posts/{post}"), &ana.auth).await;
    assert!(
        row(&json!([theirs]), &post).contains(&"social.favorite/favorite".to_owned()),
        "{theirs}"
    );
    let hidden = app.get(&format!("/api/v1/posts/{post}"), &bob.auth).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
}

/// The queries `path` costs a signed-in viewer with the menu `menu` as
/// seeded and emptied: the same, since a row's actions read nothing.
async fn costs_no_query(app: &TestApp, who: &Member, path: &str, menu: &str) {
    app.kernel.run_pending().await.unwrap();
    let boss = admin(app).await;
    get(app, path, &who.auth).await;
    let cost = || async {
        let (reply, n) = app.count_queries(|| app.get(path, &who.auth)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let items = reply.body["items"].as_array().unwrap().clone();
        let offered = items
            .iter()
            .any(|i| i.get("actions").is_some() || i["object"].get("actions").is_some());
        (n, offered, items.len())
    };
    let (with_menu, offered, len) = cost().await;
    assert!(offered && len >= 2, "{path}: {len} rows, actions {offered}");
    let emptied = put_menu(app, &boss, menu, &[]).await;
    assert_eq!(emptied.status, StatusCode::OK, "{}", emptied.body);
    let (without, offered, _) = cost().await;
    assert!(!offered, "{path}: an empty menu offers nothing");
    assert_eq!(
        with_menu, without,
        "{path}: a row's actions read nothing more"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn post_row_actions_cost_no_query(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for i in 0..3 {
        new_post(&app, &ana, &format!("Post {i}")).await;
    }
    costs_no_query(&app, &ana, "/api/v1/posts?limit=3", "post_row").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn event_row_actions_cost_no_query(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for i in 0..3 {
        new_event(&app, &ana, &format!("Event {i}"), 24 + i, Some(5)).await;
    }
    costs_no_query(&app, &ana, "/api/v1/events?limit=3", "event_row").await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn feed_row_actions_cost_no_query(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    new_post(&app, &ana, "A post").await;
    start(&app, &ana, "A question", true).await;
    create(
        &app,
        &ana,
        "/api/v1/feed-posts",
        json!({ "body_html": "<p>Hello</p>" }),
    )
    .await;
    costs_no_query(&app, &ana, "/api/v1/feeds/home?limit=3", "feed_row").await;
}
