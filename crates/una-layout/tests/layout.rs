#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    app_with(pool, Vec::new()).await
}

/// `app` with `extra` modules too.
async fn app_with(pool: &PgPool, extra: Vec<Arc<dyn una_kernel::Module>>) -> TestApp {
    let mut modules: Vec<Arc<dyn una_kernel::Module>> = vec![
        Arc::new(una_admin::AdminModule),
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        // The starting site's profile page shows a profile's fields.
        Arc::new(una_fields::FieldsModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_search::SearchModule),
        // After realtime, as the server lists them: layout installs its
        // sources in the change stream.
        Arc::new(una_layout::LayoutModule),
        Arc::new(una_events::EventsModule),
        Arc::new(una_groups::GroupsModule),
        Arc::new(una_posts::PostsModule),
        Arc::new(una_discussions::DiscussionsModule),
        Arc::new(una_timeline::TimelineModule),
        Arc::new(una_invites::InvitesModule),
        Arc::new(una_contact::ContactModule),
        Arc::new(una_files::PhotosModule),
        Arc::new(una_files::VideosModule),
        Arc::new(una_files::FilesModule),
        Arc::new(una_albums::AlbumsModule),
        Arc::new(una_agents::AgentsModule),
    ];
    modules.extend(extra);
    let app = TestApp::new(pool, modules).await;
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

/// A small picture to upload.
fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(4, 4)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

async fn resolve(app: &TestApp, who: &Auth, path: &str) -> una_testkit::Reply {
    app.kernel.run_pending().await.unwrap();
    app.get(&format!("/api/v1/layout/resolve?path={path}"), who)
        .await
}

/// `cell/kind` of every block, in order.
fn blocks(page: &Value) -> Vec<String> {
    page["cells"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|cell| {
            cell["blocks"].as_array().unwrap().iter().map(move |b| {
                format!(
                    "{}/{}",
                    cell["name"].as_str().unwrap(),
                    b["kind"].as_str().unwrap()
                )
            })
        })
        .collect()
}

fn block<'a>(page: &'a Value, kind: &str) -> &'a Value {
    page["cells"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["blocks"].as_array().unwrap())
        .find(|b| b["kind"] == kind)
        .unwrap_or_else(|| panic!("no {kind} block in {page}"))
}

async fn admin(app: &TestApp) -> Member {
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    boss
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_come_with_their_data(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let said = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED);

    // The feed members had at `/`: the composer, their feed, what's hot and the discussions.
    let home = resolve(&app, &ana.auth, "/feed").await;
    assert_eq!(home.status, StatusCode::OK, "{}", home.body);
    assert_eq!(home.body["layout"], "sidebar_right");
    assert_eq!(
        blocks(&home.body),
        [
            "main/timeline.post",
            "main/timeline.for_you",
            "side/timeline.hot",
            "side/discussions.list"
        ]
    );
    // The composer is a block of its own above the feed: a post written there goes onto ana's timeline.
    let composer = block(&home.body, "timeline.post");
    assert_eq!(
        composer["data"],
        json!({ "context_id": null }),
        "{composer}"
    );
    assert_eq!(composer["endpoint"], "/api/v1/feeds/composer");
    // Explore, Updates and Trends are UNA's: tabs over featured showcases, the public feed and the popular one.
    let explore = resolve(&app, &Auth::None, "/explore/").await.body;
    assert_eq!(explore["submenu"], "explore");
    assert_eq!(
        blocks(&explore),
        [
            "main/identity.people",
            "main/posts.list",
            "main/groups.list",
            "main/events.list"
        ]
    );
    assert_eq!(
        block(&explore, "posts.list")["endpoint"],
        "/api/v1/posts?sort=featured&limit=12"
    );
    let trends = resolve(&app, &Auth::None, "/trends").await.body;
    assert_eq!(
        (trends["submenu"].as_str(), blocks(&trends)),
        (Some("explore"), vec!["main/timeline.hot".to_owned()])
    );
    let updates = resolve(&app, &Auth::None, "/updates").await.body;
    assert_eq!(updates["submenu"], "explore");
    let feed = block(&updates, "timeline.public");
    assert_eq!(feed["endpoint"], "/api/v1/feeds/public?limit=20");
    assert_eq!(feed["paged"], true);
    assert_eq!(feed["data"]["items"][0]["object"]["card"]["text"], "Hello");

    // A disabled module's blocks drop out.
    app.state()
        .modules()
        .set_enabled(app.state().db(), "discussions", false)
        .await
        .unwrap();
    let home = resolve(&app, &ana.auth, "/feed").await.body;
    assert_eq!(
        blocks(&home),
        [
            "main/timeline.post",
            "main/timeline.for_you",
            "side/timeline.hot"
        ]
    );

    assert_eq!(
        resolve(&app, &Auth::None, "/nowhere").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        resolve(&app, &Auth::None, "/posts/../admin").await.status,
        StatusCode::NOT_FOUND
    );
    // Members-only pages don't exist for guests.
    assert_eq!(
        resolve(&app, &Auth::None, "/notifications").await.status,
        StatusCode::NOT_FOUND
    );
    let mine = resolve(&app, &ana.auth, "/notifications").await;
    assert_eq!(mine.status, StatusCode::OK);
    assert!(block(&mine.body, "notify.list")["data"]["items"].is_array());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_take_the_path_and_the_viewer(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Mine", "body_html": "<p>x</p>", "audience": "private" }),
        )
        .await
        .body;
    let id = post["id"].as_str().unwrap();
    let path = format!("/posts/{id}");

    let own = resolve(&app, &ana.auth, &path).await.body;
    assert_eq!(own["params"]["id"], id);
    let view = block(&own, "posts.view");
    assert_eq!(view["data"]["title"], "Mine");
    assert_eq!(view["endpoint"], format!("/api/v1/posts/{id}"));
    assert_eq!(block(&own, "social.comments")["data"]["items"], json!([]));

    // Another viewer gets the page, with each block's own error.
    let other = resolve(&app, &bob.auth, &path).await;
    assert_eq!(other.status, StatusCode::OK);
    let view = block(&other.body, "posts.view");
    assert!(view["data"].is_null());
    assert_eq!(view["error"], json!({ "status": 404, "code": "not_found" }));
    // A path value that doesn't fit the block's type is a missing item.
    let odd = resolve(&app, &ana.auth, "/posts/not-a-number").await.body;
    assert_eq!(block(&odd, "posts.view")["error"]["status"], 404);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn menus_follow_roles_and_platforms(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let labels = |menu: &Value| -> Vec<String> {
        menu["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["label"].as_str().unwrap().to_owned())
            .collect()
    };
    let guest = app
        .get("/api/v1/layout/menus/account", &Auth::None)
        .await
        .body;
    assert_eq!(labels(&guest), ["Sign in", "Sign up"]);
    assert_eq!(
        guest["items"][0]["target"],
        json!({ "type": "action", "action": "sign_in" })
    );
    let member = app
        .get("/api/v1/layout/menus/account", &ana.auth)
        .await
        .body;
    assert_eq!(
        labels(&member),
        [
            "Dashboard",
            "Notifications",
            "Invite friends",
            "Settings",
            "Sign out"
        ]
    );
    // What members can create is in the Plus menu, as UNA's `sys_add_content`.
    let add = app.get("/api/v1/layout/menus/add", &ana.auth).await.body;
    assert_eq!(
        labels(&add),
        [
            "Post",
            "Group",
            "Discussion",
            "Update",
            "Photo",
            "Video",
            "File",
            "Album",
            "Event"
        ]
    );
    assert_eq!(
        add["items"][1]["target"],
        json!({ "type": "route", "path": "/groups/new" })
    );
    let guest_add = app.get("/api/v1/layout/menus/add", &Auth::None).await.body;
    assert!(labels(&guest_add).is_empty(), "guests create nothing");
    // Admins also get Studio, as an action clients link to their Studio.
    let staff = app.member("staff").await;
    app.grant(&staff, "admin").await;
    app.grant_studio(&staff, "owner").await;
    let menu = app
        .get("/api/v1/layout/menus/account", &staff.auth)
        .await
        .body;
    let studio = menu["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "Studio")
        .unwrap_or_else(|| panic!("no Studio in {menu}"));
    assert_eq!(
        studio["target"],
        json!({ "type": "action", "action": "studio" })
    );
    assert_eq!(
        app.get("/api/v1/layout/menus/nope", &Auth::None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let boss = admin(&app).await;
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/footer",
            &boss.auth,
            json!({ "items": [
                { "label": "About", "target": { "type": "route", "path": "/about" }, "children": [
                    { "label": "Team", "target": { "type": "route", "path": "/about/team" } },
                ] },
                { "label": "App only", "target": { "type": "action", "action": "compose" }, "platforms": ["native"] },
                { "label": "Blog", "target": { "type": "url", "href": "https://unacms.com/blog" } },
            ] }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let web = app
        .get("/api/v1/layout/menus/footer", &Auth::None)
        .await
        .body;
    assert_eq!(labels(&web), ["About", "Blog"]);
    assert_eq!(web["items"][0]["children"][0]["label"], "Team");
    let native = app
        .get("/api/v1/layout/menus/footer?platform=native", &Auth::None)
        .await
        .body;
    assert_eq!(labels(&native), ["About", "App only", "Blog"]);

    let hostile = app
        .put(
            "/api/v1/admin/layout/menus/footer",
            &boss.auth,
            json!({ "items": [
                { "label": "x", "target": { "type": "url", "href": "javascript:alert(1)" } },
                { "label": "y", "target": { "type": "route", "path": "//evil.example" } },
            ] }),
        )
        .await;
    assert_eq!(hostile.status, StatusCode::UNPROCESSABLE_ENTITY);
    let denied = app
        .put(
            "/api/v1/admin/layout/menus/footer",
            &ana.auth,
            json!({ "items": [] }),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert_eq!(
        app.delete("/api/v1/admin/layout/menus/footer", &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get("/api/v1/layout/menus/footer", &Auth::None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_are_checked_when_saved(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, boss) = (app.member("ana").await, admin(&app).await);
    let types = app
        .get("/api/v1/admin/layout/blocks", &boss.auth)
        .await
        .body;
    let kinds: Vec<&str> = types
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"layout.text") && kinds.contains(&"timeline.profile"));
    let profile = types
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "timeline.profile")
        .unwrap();
    assert!(
        profile["params"]["properties"]["id"].is_object(),
        "{profile}"
    );
    assert_eq!(
        app.get("/api/v1/admin/layout/blocks", &ana.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    let page = json!({
        "uri": "/team",
        "layout": "sidebar_right",
        "title": "About us",
        "blocks": [
            { "cell": "main", "kind": "layout.text", "params": { "body_html": "<h2>Hi</h2><script>x()</script>" } },
            { "cell": "side", "kind": "layout.menu", "params": { "menu": "main" } },
            { "cell": "main", "kind": "timeline.public", "params": { "limit": 3 }, "platforms": ["native"] },
        ],
    });
    let created = app
        .post("/api/v1/admin/layout/pages", &boss.auth, page.clone())
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(
        created.body["blocks"][0]["params"]["body_html"],
        "<h2>Hi</h2>"
    );
    let id = created.body["id"].as_str().unwrap().to_owned();
    assert_eq!(
        app.post("/api/v1/admin/layout/pages", &boss.auth, page.clone())
            .await
            .code(),
        Some("uri_taken")
    );
    // A path the server or the app answers itself is no page's.
    for reserved in [
        "/api/v1/posts",
        "/messenger",
        "/messages",
        "/threads",
        "/admin",
    ] {
        let mut over = page.clone();
        over["uri"] = reserved.into();
        let refused = app
            .post("/api/v1/admin/layout/pages", &boss.auth, over)
            .await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{reserved}"
        );
        assert_eq!(
            refused.body["errors"][0]["code"], "reserved_uri",
            "{}",
            refused.body
        );
    }

    let about = resolve(&app, &Auth::None, "/team").await.body;
    assert_eq!(blocks(&about), ["main/layout.text", "side/layout.menu"]);
    assert_eq!(
        block(&about, "layout.text")["data"]["body_html"],
        "<h2>Hi</h2>"
    );
    assert_eq!(block(&about, "layout.menu")["data"][0]["label"], "Home");
    let native = resolve(&app, &Auth::None, "/team&platform=native")
        .await
        .body;
    assert_eq!(blocks(&native).len(), 3);

    let invalid = |blocks: Value| json!({ "uri": "/bad", "layout": "single", "blocks": blocks });
    for (body, field) in [
        (
            invalid(json!([{ "cell": "main", "kind": "nope.nope" }])),
            "blocks[0].kind",
        ),
        (
            invalid(json!([{ "cell": "side", "kind": "timeline.public" }])),
            "blocks[0].cell",
        ),
        (
            invalid(
                json!([{ "cell": "main", "kind": "timeline.public", "params": { "limit": "lots" } }]),
            ),
            "blocks[0].params",
        ),
        (
            invalid(
                json!([{ "cell": "main", "kind": "timeline.public", "params": { "extra": 1 } }]),
            ),
            "blocks[0].params",
        ),
        // `/bad` has no `{id}` for the post to come from.
        (
            invalid(json!([{ "cell": "main", "kind": "posts.view" }])),
            "blocks[0].params",
        ),
        (json!({ "uri": "about", "layout": "single" }), "uri"),
    ] {
        let reply = app
            .post("/api/v1/admin/layout/pages", &boss.auth, body)
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            reply.body
        );
        assert_eq!(reply.body["errors"][0]["field"], field, "{}", reply.body);
    }
    // With an `{id}` in the path, the post's id comes from it.
    let with_id = app
        .post(
            "/api/v1/admin/layout/pages",
            &boss.auth,
            json!({ "uri": "/read/{id}", "layout": "single", "blocks": [{ "cell": "main", "kind": "posts.view" }] }),
        )
        .await;
    assert_eq!(with_id.status, StatusCode::CREATED, "{}", with_id.body);
    assert_eq!(with_id.body["blocks"][0]["params"], json!({}));

    let replaced = app
        .put(
            &format!("/api/v1/admin/layout/pages/{id}"),
            &boss.auth,
            json!({ "uri": "/team", "layout": "single", "visible_to": ["member"], "blocks": [] }),
        )
        .await;
    assert_eq!(replaced.status, StatusCode::OK, "{}", replaced.body);
    assert_eq!(
        resolve(&app, &Auth::None, "/team").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        resolve(&app, &ana.auth, "/team").await.body["cells"][0]["blocks"],
        json!([])
    );

    assert_eq!(
        app.delete(&format!("/api/v1/admin/layout/pages/{id}"), &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    let actions: Vec<&str> = audit["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["action"].as_str().unwrap())
        .collect();
    assert!(actions.contains(&"layout.page_created") && actions.contains(&"layout.page_deleted"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn forms_describe_request_bodies(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let names: Vec<String> = app
        .get("/api/v1/forms", &Auth::None)
        .await
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_owned())
        .collect();
    for name in [
        "identity.login",
        "posts.new",
        "discussions.new",
        "timeline.post",
        "groups.new",
        "social.comment",
    ] {
        assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
    }

    // Defaults in schemas are values the type takes, so forms can show them.
    for name in &names {
        let form = app
            .get(&format!("/api/v1/forms/{name}"), &ana.auth)
            .await
            .body;
        let schema = &form["schema"];
        for (field, prop) in schema["properties"].as_object().unwrap() {
            let (Some(default), Some(target)) = (prop.get("default"), prop["$ref"].as_str()) else {
                continue;
            };
            let target = &schema["$defs"][target.rsplit('/').next().unwrap()];
            assert!(
                target["enum"].as_array().unwrap().contains(default),
                "{name}.{field}: {default} isn't one of {}",
                target["enum"]
            );
        }
    }

    let form = app.get("/api/v1/forms/posts.new", &ana.auth).await.body;
    assert_eq!(
        (form["method"].as_str(), form["action"].as_str()),
        (Some("POST"), Some("/api/v1/posts"))
    );
    assert_eq!(form["allowed"], true);
    assert_eq!(form["schema"]["properties"]["title"]["type"], "string");
    // Absent, the author's default (`getContentDefaults`): no default here.
    assert_eq!(
        form["schema"]["properties"]["audience"]["oneOf"][0]["$ref"],
        "#/$defs/Audience"
    );
    assert!(
        form["schema"]["properties"]["audience"]
            .get("default")
            .is_none()
    );
    assert!(
        form["schema"]["$defs"]["Audience"]["enum"].is_array(),
        "{}",
        form["schema"]
    );
    assert_eq!(
        form["fields"][2],
        json!({
            "field": "body_html", "widget": "rich_text", "options": null, "accept": null, "link": null,
            "label_key": null, "audience": null, "entry": null, "when": null,
        })
    );
    assert_eq!(
        form["fields"][5],
        json!({
            "field": "category_id", "widget": "select", "options": "/posts/categories", "accept": null,
            "link": null, "label_key": null, "audience": null, "entry": null, "when": null,
        })
    );
    assert_eq!(
        app.get("/api/v1/forms/posts.new", &Auth::None).await.body["allowed"],
        false
    );
    assert_eq!(
        app.get("/api/v1/forms/identity.login", &Auth::None)
            .await
            .body["allowed"],
        true
    );
    // A form about the viewer's own account fills from it, and isn't a guest's.
    let email = app
        .get("/api/v1/forms/identity.email", &ana.auth)
        .await
        .body;
    assert_eq!(email["allowed"], true);
    assert!(
        email["values"]["email"]
            .as_str()
            .is_some_and(|e| e.contains('@')),
        "{email}"
    );
    // A name an edit may leave out but not empty is marked so.
    for (form, field) in [
        ("photos.edit", "title"),
        ("videos.edit", "title"),
        ("files.edit", "title"),
        ("identity.profile", "display_name"),
    ] {
        let form = app
            .get(&format!("/api/v1/forms/{form}"), &ana.auth)
            .await
            .body;
        let marked = form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["field"] == field && f["required"] == true);
        assert!(marked, "{field} in {form}");
    }
    let guest = app.get("/api/v1/forms/identity.email", &Auth::None).await;
    assert_eq!(guest.status, StatusCode::OK);
    assert_eq!(guest.body["allowed"], false);
    assert!(guest.body["values"].is_null(), "{}", guest.body);

    app.state()
        .modules()
        .set_enabled(app.state().db(), "posts", false)
        .await
        .unwrap();
    assert_eq!(
        app.get("/api/v1/forms/posts.new", &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn edit_forms_come_filled(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let made = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Draft one", "body_html": "<p>Body</p>", "status": "draft" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["id"].as_str().unwrap();

    // The edit page's form block takes the item from the path.
    let page = resolve(&app, &ana.auth, &format!("/posts/{id}/edit")).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let form = block(&page.body, "layout.form");
    assert_eq!(
        form["endpoint"],
        format!("/api/v1/forms/posts.edit?id={id}")
    );
    let form = &form["data"];
    assert_eq!(form["action"], format!("/api/v1/posts/{id}"));
    assert_eq!(form["method"], "PATCH");
    assert_eq!(form["allowed"], true);
    assert_eq!(form["values"]["title"], "Draft one");
    assert_eq!(form["values"]["body_html"], "<p>Body</p>");
    // `status` reads the item's `state`; `category_id` reads `category`.
    assert_eq!(form["values"]["status"], "draft");
    assert_eq!(form["values"]["category_id"], Value::Null);
    assert_eq!(form["values"]["media_ids"], json!([]));

    // Someone else's draft doesn't exist for them, and a published post
    // they can read isn't theirs to edit.
    let theirs = app
        .get(&format!("/api/v1/forms/posts.edit?id={id}"), &bob.auth)
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND, "{}", theirs.body);
    app.patch(
        &format!("/api/v1/posts/{id}"),
        &ana.auth,
        json!({ "status": "published" }),
    )
    .await;
    let theirs = app
        .get(&format!("/api/v1/forms/posts.edit?id={id}"), &bob.auth)
        .await;
    assert_eq!(theirs.status, StatusCode::OK);
    assert_eq!(theirs.body["allowed"], false);
    // Guests don't get the page at all.
    assert_eq!(
        resolve(&app, &Auth::None, &format!("/posts/{id}/edit"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get("/api/v1/forms/posts.edit?id=123", &ana.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Profiles: only the owner's comes filled.
    let mine = app
        .get(
            &format!("/api/v1/forms/identity.profile?id={}", ana.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(mine.status, StatusCode::OK, "{}", mine.body);
    assert_eq!(mine.body["values"]["handle"], "ana");
    assert_eq!(
        app.get(
            &format!("/api/v1/forms/identity.profile?id={}", ana.profile_id),
            &bob.auth,
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Sign-in and sign-up pages are open to guests, and the new-post page
    // isn't.
    let login = resolve(&app, &Auth::None, "/login").await;
    assert_eq!(
        block(&login.body, "layout.form")["data"]["name"],
        "identity.login"
    );
    assert_eq!(
        resolve(&app, &Auth::None, "/posts/new").await.status,
        StatusCode::NOT_FOUND
    );
    let new = resolve(&app, &ana.auth, "/posts/new").await.body;
    assert_eq!(
        block(&new, "layout.form")["data"]["action"],
        "/api/v1/posts"
    );
}

/// What an edit form can't show, a save takes for taken away: a cover, the
/// roles an item is for and its group come with the form too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn edit_forms_come_with_cover_roles_and_group(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut uploads = Vec::new();
    for name in ["cover.png", "one.png", "two.png"] {
        let sent = app.upload(&ana.auth, name, &png()).await;
        assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
        uploads.push(sent.body["id"].clone());
    }
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Walkers" }),
        )
        .await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    let made = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({
                "title": "A walk", "body_html": "<p>Up</p>",
                "cover_media_id": uploads[0], "media_ids": [uploads[1], uploads[2]],
                "context_id": group.body["id"], "audience": "selected", "selected_roles": ["premium"],
            }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["id"].as_str().unwrap();
    let form = app
        .get(&format!("/api/v1/forms/posts.edit?id={id}"), &ana.auth)
        .await
        .body;
    let values = &form["values"];
    assert_eq!(values["cover_media_id"], uploads[0], "{values}");
    assert_eq!(values["media_ids"], json!([uploads[1], uploads[2]]));
    assert_eq!(values["audience"], "selected");
    assert_eq!(values["selected_roles"], json!(["premium"]));
    assert_eq!(values["selected_profiles"], json!([]));
    assert_eq!(values["context_id"], group.body["id"]);
    // An edit's body requires nothing; its form says what can't be emptied.
    for field in form["fields"].as_array().unwrap() {
        let must = matches!(field["field"].as_str().unwrap(), "title" | "body_html");
        assert_eq!(field["required"] == json!(true), must, "{field}");
    }

    // One that has none of them says so, and no group.
    let plain = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "Plain", "body_html": "<p>Up</p>" }),
        )
        .await;
    let id = plain.body["id"].as_str().unwrap();
    let values = &app
        .get(&format!("/api/v1/forms/posts.edit?id={id}"), &ana.auth)
        .await
        .body["values"];
    assert_eq!(values["cover_media_id"], Value::Null);
    assert_eq!(values["context_id"], Value::Null, "{values}");
}

/// An album's photo is shown to whoever sees the album, so its own form
/// doesn't ask; a photo of its own does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_albums_photo_isnt_asked_who_sees_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut sent = Vec::new();
    for name in ["in.png", "out.png"] {
        sent.push(app.upload(&ana.auth, name, &png()).await.body["id"].clone());
    }
    let album = app
        .post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Trip", "media_ids": [sent[0]] }),
        )
        .await;
    assert_eq!(album.status, StatusCode::CREATED, "{}", album.body);
    let items = app
        .get(
            &format!(
                "/api/v1/albums/{}/items",
                album.body["id"].as_str().unwrap()
            ),
            &ana.auth,
        )
        .await;
    let alone = app
        .post(
            "/api/v1/photos",
            &ana.auth,
            json!({ "media_ids": [sent[1]] }),
        )
        .await;
    assert_eq!(alone.status, StatusCode::CREATED, "{}", alone.body);
    for (photo, asked) in [(&items.body["items"][0], false), (&alone.body[0], true)] {
        let id = photo["id"].as_str().unwrap();
        let form = app
            .get(&format!("/api/v1/forms/photos.edit?id={id}"), &ana.auth)
            .await
            .body;
        let fields: Vec<&str> = form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["field"].as_str().unwrap())
            .collect();
        assert_eq!(fields.contains(&"audience"), asked, "{fields:?}");
        assert_eq!(
            form["schema"]["properties"]["audience"].is_object(),
            asked,
            "{form}"
        );
        assert_eq!(form["values"]["audience"].is_string(), asked);
        assert_eq!(form["values"]["title"], photo["title"]);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn moderators_see_everything_waiting(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, mod_) = (app.member("ana").await, app.member("mod").await);
    app.grant(&mod_, "moderator").await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_posts::PostsSettings {
                moderate_new_posts: true,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app.post(
        "/api/v1/posts",
        &ana.auth,
        json!({ "title": "Review me", "body_html": "<p>x</p>" }),
    )
    .await;
    let queue = app.get("/api/v1/moderation/pending", &mod_.auth).await;
    assert_eq!(queue.status, StatusCode::OK, "{}", queue.body);
    let item = &queue.body["items"][0];
    assert_eq!(
        (
            item["kind"].as_str(),
            item["card"]["title"].as_str(),
            item["author"]["handle"].as_str()
        ),
        (Some("post"), Some("Review me"), Some("ana"))
    );
    assert_eq!(
        app.get("/api/v1/moderation/pending", &ana.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_starting_site_uses_real_block_types(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    assert_eq!(pages.as_array().unwrap().len(), 80);
    for page in pages.as_array().unwrap() {
        let id = page["id"].as_str().unwrap();
        let definition = app
            .get(&format!("/api/v1/admin/layout/pages/{id}"), &boss.auth)
            .await
            .body;
        // Saving it unchanged passes every check a Studio edit would.
        let saved = app
            .put(
                &format!("/api/v1/admin/layout/pages/{id}"),
                &boss.auth,
                definition.clone(),
            )
            .await;
        assert_eq!(
            saved.status,
            StatusCode::OK,
            "{} {}",
            page["uri"],
            saved.body
        );
        assert_eq!(
            saved.body["blocks"].as_array().unwrap().len(),
            definition["blocks"].as_array().unwrap().len()
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn group_forms(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let reply = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Bakers", "post_policy": "admins" }),
        )
        .await;
    let id = reply.body["id"].as_str().unwrap().to_owned();
    app.post(
        &format!("/api/v1/groups/{id}/membership"),
        &bob.auth,
        json!({}),
    )
    .await;

    // The group picker lists the viewer's groups and says where they may post.
    let new_post = app.get("/api/v1/forms/posts.new", &bob.auth).await.body;
    let picker = new_post["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["field"] == "context_id")
        .unwrap()
        .clone();
    assert_eq!(picker["widget"], "context");
    assert_eq!(picker["options"], "/me/groups");
    let mine = |who| app.get("/api/v1/me/groups", who);
    let bobs = mine(&bob.auth).await.body;
    assert_eq!(bobs[0]["viewer"]["can_post"], false, "admins only");
    assert_eq!(bobs[0]["viewer"]["can_edit"], false);
    let anas = mine(&ana.auth).await.body;
    assert_eq!(anas[0]["viewer"]["can_post"], true);
    assert_eq!(anas[0]["viewer"]["can_edit"], true);

    // Its admins edit it from its edit page, filled with what it has now.
    let page = resolve(&app, &ana.auth, &format!("/groups/{id}/edit")).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let form = &block(&page.body, "layout.form")["data"];
    assert_eq!(form["action"], format!("/api/v1/groups/{id}"));
    assert_eq!(form["method"], "PATCH");
    assert_eq!(form["allowed"], true);
    assert_eq!(form["values"]["display_name"], "Bakers");
    assert_eq!(form["values"]["post_policy"], "admins");

    // Members and outsiders get the form, but not to send.
    for who in [&bob, &cyd] {
        let theirs = app
            .get(&format!("/api/v1/forms/groups.edit?id={id}"), &who.auth)
            .await;
        assert_eq!(theirs.status, StatusCode::OK, "{}", theirs.body);
        assert_eq!(theirs.body["allowed"], false);
    }
    assert_eq!(
        app.patch(
            &format!("/api/v1/groups/{id}"),
            &bob.auth,
            json!({ "about": "Ours now" })
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        resolve(&app, &Auth::None, &format!("/groups/{id}/edit"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_take_path_values_they_name(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, boss) = (app.member("ana").await, admin(&app).await);

    // The starting profile page lists the profile's photos and videos.
    let page = resolve(&app, &Auth::None, &format!("/people/{}", ana.profile_id)).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    let photos = block(&page.body, "photos.list");
    assert!(photos["error"].is_null(), "{photos}");
    assert!(
        photos["endpoint"]
            .as_str()
            .unwrap()
            .contains(&format!("author={}", ana.profile_id)),
        "{photos}"
    );
    assert!(block(&page.body, "videos.list")["error"].is_null());

    // Studio keeps what was written for the path, and refuses what isn't a
    // path segment.
    let blocks = |author: &str| {
        json!({
            "uri": "/people/{id}/photos",
            "layout": "single",
            "title": "Photos",
            "blocks": [
                { "cell": "main", "kind": "photos.list", "params": { "author": author } },
                { "cell": "main", "kind": "timeline.profile", "params": {} },
            ],
        })
    };
    let saved = app
        .post("/api/v1/admin/layout/pages", &boss.auth, blocks("{id}"))
        .await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.body);
    assert_eq!(
        saved.body["blocks"][0]["params"],
        json!({ "author": "{id}" })
    );
    assert_eq!(saved.body["blocks"][1]["params"], json!({}));
    let wrong = app
        .post("/api/v1/admin/layout/pages", &boss.auth, blocks("{handle}"))
        .await;
    assert_eq!(wrong.code(), Some("invalid_input"), "{}", wrong.body);
}

/// A module's own type of profile: its pages at `/companies/{id}`.
struct Companies;

impl una_kernel::Module for Companies {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "companies",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.profile_type(
            una_kernel::ProfileType::new("company", "companies").with_sections(&["about", "jobs"]),
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_page_is_its_types(pool: PgPool) {
    let app = app_with(&pool, vec![Arc::new(Companies)]).await;
    let ana = app.member("ana").await;
    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Bakery" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let bakery = made.body["id"].as_str().unwrap().to_owned();
    let profile_of = |page: &Value| block(page, "identity.profile")["data"]["id"].clone();

    // A person's page and an organization's, each its type's, the same blocks to start with.
    let person = resolve(&app, &Auth::None, &format!("/people/{}", ana.profile_id)).await;
    assert_eq!(person.status, StatusCode::OK, "{}", person.body);
    assert_eq!(person.body["uri"], "/people/{id}");
    assert_eq!(person.body["section"], Value::Null);
    assert_eq!(profile_of(&person.body), json!(ana.profile_id.to_string()));
    let organization = resolve(&app, &Auth::None, &format!("/organizations/{bakery}")).await;
    assert_eq!(organization.status, StatusCode::OK, "{}", organization.body);
    assert_eq!(organization.body["uri"], "/organizations/{id}");
    assert_eq!(organization.body["title_key"], "page.organization");
    assert_eq!(profile_of(&organization.body), json!(bakery));
    assert_eq!(blocks(&organization.body), blocks(&person.body));

    // The old address is the page of the profile's type, for clients that still ask for it.
    for (id, uri) in [
        (ana.profile_id.to_string(), "/people/{id}"),
        (bakery.clone(), "/organizations/{id}"),
    ] {
        let page = resolve(&app, &Auth::None, &format!("/profiles/{id}")).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        assert_eq!(page.body["uri"], uri);
        assert_eq!(page.body["params"], json!({ "id": id }));
        assert_eq!(profile_of(&page.body), json!(id));
    }

    // A section with no page of its own is the profile's page, which names it.
    for section in ["about", "content", "followers", "following", "friends"] {
        for who in [&Auth::None, &ana.auth] {
            let page = resolve(&app, who, &format!("/organizations/{bakery}/{section}")).await;
            assert_eq!(page.status, StatusCode::OK, "{section}: {}", page.body);
            assert_eq!(page.body["uri"], "/organizations/{id}");
            assert_eq!(page.body["section"], section);
            assert_eq!(profile_of(&page.body), json!(bakery));
        }
    }
    // Nothing else under it, nor a profile that isn't there, nor a group's old address as a person's.
    for path in [
        format!("/people/{}/photos", ana.profile_id),
        format!("/people/{}/about/more", ana.profile_id),
        format!("/profiles/{}/about", ana.profile_id),
        "/profiles/999999999".to_owned(),
        "/profiles/ana".to_owned(),
        "/people/ana/about".to_owned(),
    ] {
        assert_eq!(
            resolve(&app, &Auth::None, &path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }

    // A page Studio adds for a section takes its place.
    let boss = admin(&app).await;
    let saved = app
        .post(
            "/api/v1/admin/layout/pages",
            &boss.auth,
            json!({
                "uri": "/people/{id}/about",
                "layout": "single",
                "title": "About",
                "blocks": [{ "cell": "main", "kind": "identity.profile", "params": {} }],
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.body);
    let about = resolve(
        &app,
        &Auth::None,
        &format!("/people/{}/about", ana.profile_id),
    )
    .await;
    assert_eq!(about.body["uri"], "/people/{id}/about");
    assert_eq!(about.body["section"], Value::Null);

    // A module's own type: its address, and its sections resolved as its page.
    let types = app.state().profile_types();
    assert_eq!(types.path("company", 5), "/companies/5");
    assert_eq!(types.of_kind("company").unwrap().module, "companies");
    let saved = app
        .post(
            "/api/v1/admin/layout/pages",
            &boss.auth,
            json!({
                "uri": "/companies/{id}",
                "layout": "single",
                "title": "Company",
                "blocks": [{ "cell": "main", "kind": "identity.profile", "params": {} }],
            }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.body);
    let jobs = resolve(&app, &Auth::None, &format!("/companies/{bakery}/jobs")).await;
    assert_eq!(jobs.status, StatusCode::OK, "{}", jobs.body);
    assert_eq!(jobs.body["uri"], "/companies/{id}");
    assert_eq!(jobs.body["section"], "jobs");
}

#[test]
fn a_type_of_profile_is_declared_once() {
    struct Again;
    impl una_kernel::Module for Again {
        fn manifest(&self) -> una_kernel::Manifest {
            una_kernel::Manifest {
                name: "again",
                version: "1",
                core: false,
                depends_on: &[],
            }
        }
        fn register(&self, r: &mut una_kernel::Registrar<'_>) {
            r.profile_type(una_kernel::ProfileType::new("person", "persons"));
        }
    }
    let modules: Vec<Arc<dyn una_kernel::Module>> =
        vec![Arc::new(una_identity::IdentityModule), Arc::new(Again)];
    let error = una_kernel::Registry::build(&modules)
        .err()
        .unwrap()
        .to_string();
    assert!(
        error.contains("profile kind `person` is declared by `identity` and `again`"),
        "{error}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_search_page_takes_its_words_from_the_url(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.post(
        "/api/v1/posts",
        &ana.auth,
        json!({ "title": "Rust tip", "body_html": "<p>Borrowing, explained</p>" }),
    )
    .await;
    let items = |b: &Value| b["data"]["items"].as_array().unwrap().clone();

    let page = resolve(&app, &Auth::None, "/search%3Fq%3Drust").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(page.body["params"], json!({}), "only the path's own values");
    let found = block(&page.body, "search.content");
    assert!(
        found["endpoint"].as_str().unwrap().contains("q=rust"),
        "{found}"
    );
    let hits = items(found);
    assert_eq!(hits.len(), 1, "{found}");
    assert_eq!(hits[0]["kind"], "post");
    assert_eq!(hits[0]["card"]["title"], "Rust tip");
    assert_eq!(hits[0]["author"]["id"], json!(ana.profile_id.to_string()));
    let people = block(&page.body, "search.profiles");
    assert_eq!(people["data"], json!([]), "{people}");

    // A value that doesn't fit a block is left out; the others still apply.
    let page = resolve(&app, &ana.auth, "/search%3Fkind%3D%26q%3Dana%26limit%3Dabc").await;
    let people = block(&page.body, "search.profiles");
    assert_eq!(people["data"][0]["handle"], "ana", "{people}");
    assert!(block(&page.body, "search.content")["error"].is_null());

    // Without words the lists are empty, not broken.
    let page = resolve(&app, &Auth::None, "/search").await;
    for kind in ["search.content", "search.profiles"] {
        let b = block(&page.body, kind);
        assert!(b["error"].is_null(), "{b}");
    }
    assert!(items(block(&page.body, "search.content")).is_empty());

    // Unplain names and long values go nowhere.
    let long = "x".repeat(201);
    let page = resolve(
        &app,
        &Auth::None,
        &format!("/search%3FQ%3Drust%26q%3D{long}"),
    )
    .await;
    assert!(items(block(&page.body, "search.content")).is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_add_profiles_from_their_own_page(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    assert_eq!(
        resolve(&app, &Auth::None, "/profiles/new").await.status,
        StatusCode::NOT_FOUND
    );
    let page = resolve(&app, &ana.auth, "/profiles/new").await;
    assert_eq!(page.body["uri"], "/profiles/new", "not a profile's page");
    let form = block(&page.body, "layout.form");
    assert_eq!(form["data"]["name"], "identity.new_profile", "{form}");
    assert_eq!(form["data"]["allowed"], true, "{form}");

    // What the form sends makes a profile of the account.
    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Bakery" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let me = app.get("/api/v1/me", &ana.auth).await.body;
    assert_eq!(me["profiles"].as_array().unwrap().len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_get_pages_from_memory_for_a_while(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, boss) = (app.member("ana").await, admin(&app).await);
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::LayoutSettings {
                guest_cache_seconds: 60,
            },
        )
        .await
        .unwrap();
    let titles = |page: &Value| -> Vec<String> {
        block(page, "posts.list")["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["title"].as_str().unwrap().to_owned())
            .collect()
    };
    assert!(titles(&resolve(&app, &Auth::None, "/posts").await.body).is_empty());
    app.post(
        "/api/v1/posts",
        &ana.auth,
        json!({ "title": "Fresh", "body_html": "<p>x</p>" }),
    )
    .await;

    // Guests get the page they got; members see it as it is.
    assert!(titles(&resolve(&app, &Auth::None, "/posts").await.body).is_empty());
    assert_eq!(
        titles(&resolve(&app, &ana.auth, "/posts").await.body),
        ["Fresh"]
    );

    // Changing a page starts over for everyone.
    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let posts = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/posts")
        .unwrap();
    let id = posts["id"].as_str().unwrap();
    let mut definition = app
        .get(&format!("/api/v1/admin/layout/pages/{id}"), &boss.auth)
        .await
        .body;
    definition["title"] = json!("All posts");
    let saved = app
        .put(
            &format!("/api/v1/admin/layout/pages/{id}"),
            &boss.auth,
            definition,
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let fresh = resolve(&app, &Auth::None, "/posts").await.body;
    assert_eq!(titles(&fresh), ["Fresh"]);
    assert_eq!(fresh["title"], "All posts");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_site_has_about_terms_and_privacy(pool: PgPool) {
    let app = app(&pool).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_kernel::SiteSettings {
                name: "Ana & Co".into(),
                ..una_kernel::SiteSettings::default()
            },
        )
        .await
        .unwrap();
    for (path, title_key) in [
        ("/about", "page.about"),
        ("/terms", "page.terms"),
        ("/privacy", "page.privacy"),
    ] {
        let page = resolve(&app, &Auth::None, path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}: {}", page.body);
        assert_eq!(page.body["title_key"], title_key, "{path}");
        let text = block(&page.body, "layout.text");
        let html = text["data"]["body_html"].as_str().unwrap();
        assert!(!html.contains("{site_title}"), "{path}");
        if path != "/about" {
            assert!(
                html.contains("Ana &amp; Co"),
                "{path}: the site's name, escaped"
            );
        }
    }
    let footer = app.get("/api/v1/layout/menus/footer", &Auth::None).await;
    assert_eq!(footer.status, StatusCode::OK);
    let paths: Vec<&str> = footer.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["target"]["path"].as_str())
        .collect();
    assert_eq!(paths, ["/about", "/terms", "/privacy", "/contact"]);

    // System pages can be edited, but not deleted or moved.
    let boss = admin(&app).await;
    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let about = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/about")
        .unwrap();
    assert_eq!(about["system"], true);
    let id = about["id"].as_str().unwrap();
    let path = format!("/api/v1/admin/layout/pages/{id}");
    let mut page = app.get(&path, &boss.auth).await.body;
    let deleted = app.delete(&path, &boss.auth).await;
    assert_eq!(deleted.code(), Some("system_page"));
    page["uri"] = json!("/about-us");
    let moved = app.put(&path, &boss.auth, page.clone()).await;
    assert_eq!(moved.code(), Some("system_page_path"));

    // A text block can carry other languages; each is sanitized.
    page["uri"] = json!("/about");
    page["blocks"][0]["params"] = json!({
        "body_html": "<p>Hello {site_title}</p>",
        "translations": { "de": "<p>Hallo</p><script>alert(1)</script>", "pt-BR": "<p>Olá</p>" },
    });
    let saved = app.put(&path, &boss.auth, page.clone()).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let resolved = resolve(&app, &Auth::None, "/about").await.body;
    let data = &block(&resolved, "layout.text")["data"];
    assert_eq!(data["body_html"], "<p>Hello Ana &amp; Co</p>");
    assert_eq!(data["translations"]["de"], "<p>Hallo</p>");
    assert_eq!(data["translations"]["pt-BR"], "<p>Olá</p>");
    page["blocks"][0]["params"] =
        json!({ "body_html": "<p>x</p>", "translations": { "not a locale": "x" } });
    let bad = app.put(&path, &boss.auth, page).await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// `/` is a page per audience, as Vercel's and Expo's root: guests the
/// landing at /home, everyone signed in their dashboard, each at its own address too.
/// A member opening /home sees the landing with a way to their dashboard
/// where guests have the sign-in form.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_root_is_a_page_per_audience(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let home = resolve(&app, &Auth::None, "/").await.body;
    assert_eq!(home["uri"], "/home");
    assert!(home["splash"].is_null(), "no splash on the web by default");
    assert_eq!(blocks(&home), ["main/layout.intro", "side/layout.form"]);
    let intro = &block(&home, "layout.intro")["data"];
    assert_eq!(intro["title"], "Connect. Share. Create.");
    assert_eq!(intro["illustration"], true);
    assert_eq!(intro["signed_in"], false);
    assert_eq!(
        intro["translations"]["ru"]["title"],
        "Общайтесь. Делитесь. Создавайте."
    );
    assert_eq!(
        block(&home, "layout.form")["data"]["name"],
        "identity.login"
    );
    assert_eq!(resolve(&app, &Auth::None, "/home").await.body, home);

    let mine = resolve(&app, &ana.auth, "/").await.body;
    assert_eq!(mine["uri"], "/dashboard");
    assert_eq!(blocks(&mine), ["main/identity.dashboard"]);
    let landing = resolve(&app, &ana.auth, "/home").await.body;
    assert_eq!(blocks(&landing), ["main/layout.intro"]);
    assert_eq!(block(&landing, "layout.intro")["data"]["signed_in"], true);
    assert_eq!(
        blocks(&resolve(&app, &ana.auth, "/feed").await.body)[0],
        "main/timeline.post"
    );

    // Signed in but not yet a member (the email isn't confirmed): their
    // dashboard too, never the guests' landing.
    let joined = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": "newcomer@example.com",
                "password": "a long passphrase",
                "display_name": "Newcomer",
                "handle": "newcomer",
                "client": "native",
            }),
        )
        .await;
    assert_eq!(joined.status, StatusCode::CREATED, "{}", joined.body);
    let newcomer = Auth::Bearer(joined.body["session"]["token"].as_str().unwrap().to_owned());
    let theirs = resolve(&app, &newcomer, "/").await;
    assert_eq!(theirs.status, StatusCode::OK, "{}", theirs.body);
    assert_eq!(theirs.body["uri"], "/dashboard");
    assert!(block(&theirs.body, "identity.dashboard")["data"].is_array());
    // So do a profile that waits for a moderator and a suspended one.
    let bob = app.member("bob").await;
    for status in ["pending", "suspended"] {
        sqlx::query("UPDATE profiles SET status = $2::text::profile_status WHERE id = $1")
            .bind(bob.profile_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
        let theirs = resolve(&app, &bob.auth, "/").await;
        assert_eq!(theirs.status, StatusCode::OK, "{status}: {}", theirs.body);
        assert_eq!(theirs.body["uri"], "/dashboard", "{status}");
        assert_eq!(blocks(&theirs.body), ["main/identity.dashboard"]);
    }
    assert_eq!(
        resolve(&app, &Auth::None, "/dashboard").await.status,
        StatusCode::NOT_FOUND
    );

    // Studio names each audience's page; it must be one there is.
    let boss = admin(&app).await;
    let mut nav = app
        .get("/api/v1/admin/settings/navigation", &boss.auth)
        .await
        .body["value"]
        .clone();
    nav["member_home"] = json!("/feed");
    let saved = app
        .put("/api/v1/admin/settings/navigation", &boss.auth, nav.clone())
        .await;
    assert!(saved.status.is_success(), "{}", saved.body);
    app.sync().await;
    assert_eq!(resolve(&app, &ana.auth, "/").await.body["uri"], "/feed");
    for (path, code) in [
        ("/nowhere", "unknown_page"),
        ("/", "invalid_path"),
        ("/people/{id}", "invalid_path"),
    ] {
        let mut bad = nav.clone();
        bad["guest_home"] = json!(path);
        let refused = app
            .put("/api/v1/admin/settings/navigation", &boss.auth, bad)
            .await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        assert_eq!(
            refused.body["errors"][0]["field"], "guest_home",
            "{}",
            refused.body
        );
        assert_eq!(refused.body["errors"][0]["code"], code, "{}", refused.body);
    }
    let denied = app
        .put("/api/v1/admin/settings/navigation", &ana.auth, nav)
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

/// The splash is a stage before the home page, as UNA's: on in the apps,
/// off on the web unless a site turns it on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_splash_shows_before_the_home_page_where_it_is_on(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let native = resolve(&app, &Auth::None, "/&platform=native").await.body;
    assert_eq!(native["splash"]["title"], "Connect. Share. Create.");
    assert_eq!(native["splash"]["sign_in"], true);
    // Behind the splash only the home page's sign-in form, which it shows, rounded on every screen as UNA's.
    assert_eq!(
        blocks(&native),
        ["side/layout.form"],
        "only the sign-in form behind the splash"
    );
    let form = block(&native, "layout.form");
    assert_eq!(form["data"]["name"], "identity.login");
    assert_eq!(
        form["design"]["rounded_on"],
        json!(["phone", "tablet", "desktop"])
    );
    // Members get their home page; other pages never have a splash.
    let mine = resolve(&app, &ana.auth, "/&platform=native").await.body;
    assert!(mine["splash"].is_null());
    assert!(!blocks(&mine).is_empty());
    assert!(resolve(&app, &Auth::None, "/explore").await.body["splash"].is_null());
    assert!(
        resolve(&app, &Auth::None, "/home&platform=native")
            .await
            .body["splash"]
            .is_null(),
        "only `/` has the splash"
    );

    // Admins edit it as settings; on for the web too, guests get it there.
    let boss = admin(&app).await;
    let saved = app
        .put(
            "/api/v1/admin/settings/splash",
            &boss.auth,
            json!({ "web": true, "title": "Hello", "translations": { "de": { "title": "Hallo", "slogan": "" } } }),
        )
        .await;
    assert!(saved.status.is_success(), "{}", saved.body);
    app.sync().await;
    let web = resolve(&app, &Auth::None, "/").await.body;
    assert_eq!(web["splash"]["title"], "Hello");
    assert_eq!(web["splash"]["translations"]["de"]["title"], "Hallo");
    assert_eq!(blocks(&web), ["side/layout.form"]);
    let bad = app
        .put(
            "/api/v1/admin/settings/splash",
            &boss.auth,
            json!({ "title": " " }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let denied = app
        .put(
            "/api/v1/admin/settings/splash",
            &ana.auth,
            json!({ "web": false }),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

/// An intro's words are checked when its page is saved.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn intro_blocks_check_their_words(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let id = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/home")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/v1/admin/layout/pages/{id}");
    let mut page = app.get(&path, &boss.auth).await.body;
    page["blocks"][0]["params"] =
        json!({ "title": "Hi {site_title}", "slogan": "", "illustration": false });
    let saved = app.put(&path, &boss.auth, page.clone()).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let resolved = resolve(&app, &Auth::None, "/home").await.body;
    let intro = &block(&resolved, "layout.intro")["data"];
    let title = intro["title"].as_str().unwrap();
    assert!(title.starts_with("Hi ") && !title.contains('{'), "{title}");
    assert_eq!(intro["illustration"], false);
    // What a block saved without them says of its picture and its button.
    assert_eq!(intro["picture"], "shapes");
    assert_eq!(intro["action"], Value::Null);

    // A phone, and a button to a page of the site or to another site.
    for href in ["/contact", "https://example.com/hello"] {
        page["blocks"][0]["params"] = json!({
            "title": "x",
            "picture": "phone",
            "action": { "label": "Get in touch", "href": href },
            "translations": { "de": { "title": "y", "slogan": "", "action": "Kontakt" } },
        });
        let saved = app.put(&path, &boss.auth, page.clone()).await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
        let resolved = resolve(&app, &Auth::None, "/home").await.body;
        let intro = &block(&resolved, "layout.intro")["data"];
        assert_eq!(intro["picture"], "phone");
        assert_eq!(
            intro["action"],
            json!({ "label": "Get in touch", "href": href })
        );
        assert_eq!(intro["translations"]["de"]["action"], "Kontakt");
    }
    for params in [
        json!({ "title": " " }),
        json!({ "title": "x".repeat(121) }),
        json!({ "title": "x", "slogan": "x".repeat(301) }),
        json!({ "title": "x", "translations": { "not a locale": { "title": "x" } } }),
        json!({ "title": "x", "html": "<b>x</b>" }),
        json!({ "title": "x", "picture": "cat" }),
        json!({ "title": "x", "action": { "label": " ", "href": "/contact" } }),
        json!({ "title": "x", "action": { "label": "x".repeat(41), "href": "/contact" } }),
        json!({ "title": "x", "action": { "label": "x", "href": "javascript:alert(1)" } }),
        json!({ "title": "x", "action": { "label": "x", "href": "//example.com" } }),
        json!({ "title": "x", "translations": { "de": { "title": "y", "action": "" } } }),
    ] {
        page["blocks"][0]["params"] = params.clone();
        let bad = app.put(&path, &boss.auth, page.clone()).await;
        assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{params}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_preview_pages_before_saving_them(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let boss = admin(&app).await;
    let post = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "A post", "body_html": "<p>Body</p>" }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    let post_id = post.body["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();

    let draft = json!({
        "uri": "/showcase/{id}",
        "layout": "sidebar_right",
        "title": "Showcase",
        "blocks": [
            { "cell": "main", "kind": "layout.text", "params": { "body_html": "<p>Hi {site_title}</p><script>x()</script>" } },
            { "cell": "main", "kind": "posts.view", "params": {} },
            { "cell": "side", "kind": "layout.menu", "params": { "menu": "main" }, "visible_to": ["member"] },
            { "cell": "side", "kind": "timeline.public", "params": { "limit": 3 }, "enabled": false },
        ],
    });
    let preview = |body: serde_json::Value| {
        let app = &app;
        let auth = boss.auth.clone();
        async move { app.post("/api/v1/admin/layout/preview", &auth, body).await }
    };

    // Without a path, blocks that need the item say so.
    let bare = preview(json!({ "page": draft })).await;
    assert_eq!(bare.status, StatusCode::OK, "{}", bare.body);
    assert_eq!(
        blocks(&bare.body),
        ["main/layout.text", "main/posts.view", "side/layout.menu"]
    );
    let text = block(&bare.body, "layout.text");
    assert_eq!(text["id"], "1");
    assert!(
        !text["data"]["body_html"]
            .as_str()
            .unwrap()
            .contains("script")
    );
    assert!(block(&bare.body, "posts.view")["error"].is_object());

    // With one, they're filled; nothing is saved.
    let real = preview(json!({ "page": draft, "path": format!("/showcase/{post_id}") })).await;
    assert_eq!(block(&real.body, "posts.view")["data"]["title"], "A post");
    // With its way back, as the page itself would have it.
    assert_eq!(real.body["up"][0]["path"], "/posts");
    assert_eq!(
        resolve(&app, &boss.auth, &format!("/showcase/{post_id}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // As a guest: member-only blocks drop out.
    let guest = preview(json!({ "page": draft, "as_guest": true })).await;
    assert_eq!(blocks(&guest.body), ["main/layout.text", "main/posts.view"]);

    let mismatch = preview(json!({ "page": draft, "path": "/elsewhere/1" })).await;
    assert_eq!(mismatch.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut broken = draft.clone();
    broken["blocks"][0]["kind"] = json!("nope.nothing");
    assert_eq!(
        preview(json!({ "page": broken })).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let denied = app
        .post(
            "/api/v1/admin/layout/preview",
            &ana.auth,
            json!({ "page": draft }),
        )
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
}

/// A block's design per screen, as UNA's Pages builder sets it, is kept and
/// sent with the page; screens are UNA's names, each once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_keep_their_design_per_screen(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let page = |design: Value| {
        json!({
            "uri": "/designed",
            "layout": "single",
            "title": "Designed",
            "blocks": [
                { "cell": "main", "kind": "layout.text", "title": "Welcome",
                  "params": { "body_html": "<p>Hi</p>" }, "design": design },
                { "cell": "main", "kind": "layout.text", "params": { "body_html": "<p>Plain</p>" } },
            ],
        })
    };
    let refused = app
        .post(
            "/api/v1/admin/layout/pages",
            &boss.auth,
            page(json!({ "hidden_on": ["watch"] })),
        )
        .await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.body
    );

    let design = json!({
        "frame": { "title": true, "bg": false, "padding": true },
        "hidden_on": ["mobile-app"],
        "title_hidden_on": ["phone", "phone"],
        "bg_hidden_on": ["desktop", "tablet"],
    });
    let created = app
        .post("/api/v1/admin/layout/pages", &boss.auth, page(design))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let saved = &created.body["blocks"][0]["design"];
    assert_eq!(saved["title_hidden_on"], json!(["phone"]));
    assert_eq!(saved["bg_hidden_on"], json!(["tablet", "desktop"]));
    assert!(created.body["blocks"][1].get("design").is_none());

    let resolved = resolve(&app, &Auth::None, "/designed").await.body;
    let blocks = resolved["cells"][0]["blocks"].as_array().unwrap();
    assert_eq!(
        blocks[0]["design"],
        json!({
            "frame": { "title": true, "bg": false, "padding": true },
            "hidden_on": ["mobile-app"],
            "title_hidden_on": ["phone"],
            "bg_hidden_on": ["tablet", "desktop"],
            "rounded_on": null,
            "view": null,
            "more_path": null,
        })
    );
    assert_eq!(
        blocks[1]["design"],
        json!({ "frame": null, "rounded_on": null, "view": null, "more_path": null })
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_dashboard_counts_the_members_own_things(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    app.post(
        "/api/v1/posts",
        &ana.auth,
        json!({ "title": "Mine", "body_html": "<p>x</p>", "audience": "public" }),
    )
    .await;
    app.post(
        &format!("/api/v1/profiles/{}/follow", ana.profile_id),
        &bob.auth,
        json!({}),
    )
    .await;

    let tiles = app.get("/api/v1/me/dashboard", &ana.auth).await;
    assert_eq!(tiles.status, StatusCode::OK, "{}", tiles.body);
    let count = |key: &str| {
        tiles
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["key"] == key)
            .map(|t| t["count"].as_i64().unwrap())
    };
    assert_eq!(count("bx_posts"), Some(1));
    assert_eq!(count("followers"), Some(1));
    assert_eq!(count("friends"), Some(0));
    assert_eq!(count("bx_groups"), Some(0));
    // The connections' tiles lead to their sections of the member's page.
    let path = |key: &str| {
        tiles
            .body
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["key"] == key)
            .map(|t| t["path"].as_str().unwrap().to_owned())
    };
    for key in ["followers", "friends"] {
        assert_eq!(
            path(key),
            Some(format!("/people/{}/{key}", ana.profile_id)),
            "{}",
            tiles.body
        );
    }
    // Bob's are his own.
    let bobs = app.get("/api/v1/me/dashboard", &bob.auth).await.body;
    let posts = bobs
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["key"] == "bx_posts")
        .unwrap();
    assert_eq!(posts["count"], 0);
    // A module that's off leaves its tile out.
    app.state()
        .modules()
        .set_enabled(app.state().db(), "posts", false)
        .await
        .unwrap();
    let without = app.get("/api/v1/me/dashboard", &ana.auth).await.body;
    assert!(
        without
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["key"] != "bx_posts"),
        "{without}"
    );

    assert_eq!(
        app.get("/api/v1/me/dashboard", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let page = resolve(&app, &ana.auth, "/dashboard").await.body;
    assert!(
        block(&page, "identity.dashboard")["data"].is_array(),
        "{page}"
    );
    assert_eq!(
        resolve(&app, &Auth::None, "/dashboard").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_say_how_they_sit_on_each_screen(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    // The starting site's feeds run to the screen's edges on phones.
    let home = resolve(&app, &Auth::None, "/explore").await.body;
    assert_eq!(
        home["design"],
        json!({
            "inherit_section_layout": true,
            "width": "auto",
            "sticky_columns": true,
            "side_fallback": "above",
            "padding_hidden_on": ["phone"],
            "guest_layout": null,
        })
    );
    // A page without a design of its own says nothing.
    assert!(
        resolve(&app, &Auth::None, "/about")
            .await
            .body
            .get("design")
            .is_none()
    );

    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let about = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/about")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/v1/admin/layout/pages/{about}");
    let mut definition = app.get(&path, &boss.auth).await.body;
    definition["design"] = json!({ "gap_hidden_on": ["desktop", "phone", "phone"] });
    let saved = app.put(&path, &boss.auth, definition.clone()).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let expected_design = json!({
        "inherit_section_layout": true,
        "width": "auto",
        "sticky_columns": true,
        "side_fallback": "above",
        "gap_hidden_on": ["phone", "desktop"],
        "guest_layout": null,
    });
    assert_eq!(saved.body["design"], expected_design);
    app.sync().await;
    assert_eq!(
        resolve(&app, &Auth::None, "/about").await.body["design"],
        expected_design
    );
    // A save without it keeps it.
    definition.as_object_mut().unwrap().remove("design");
    let kept = app.put(&path, &boss.auth, definition).await;
    assert_eq!(kept.body["design"], expected_design);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn explore_shows_what_staff_feature_in_rows(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Bakers" }),
        )
        .await;
    assert_eq!(group.status, StatusCode::CREATED, "{}", group.body);
    let group = group.body["id"].as_str().unwrap().to_owned();

    // Only staff feature profiles; guests and members are refused.
    let path = format!("/api/v1/profiles/{}/featured", ana.profile_id);
    assert_eq!(
        app.put(&path, &Auth::None, json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.put(&path, &bob.auth, json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.put(&path, &boss.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    let group_path = format!("/api/v1/profiles/{group}/featured");
    assert_eq!(
        app.put(&group_path, &boss.auth, json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    let nobody = "/api/v1/profiles/123/featured";
    assert_eq!(
        app.put(nobody, &boss.auth, json!({})).await.status,
        StatusCode::NOT_FOUND
    );

    // Everyone is listed newest first; featured people only with `featured`.
    let people = app.get("/api/v1/people", &Auth::None).await.body;
    let names: Vec<&str> = people["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["display_name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"ana") && names.contains(&"bob"),
        "{names:?}"
    );
    let featured = app
        .get("/api/v1/people?featured=true", &Auth::None)
        .await
        .body;
    assert_eq!(featured["items"].as_array().unwrap().len(), 1);
    assert_eq!(featured["items"][0]["id"], ana.profile_id.to_string());
    let groups = app
        .get("/api/v1/groups?featured=true", &Auth::None)
        .await
        .body;
    assert_eq!(groups["items"][0]["id"], group);
    assert_eq!(groups["items"][0]["featured"], true);
    let profile = format!("/api/v1/profiles/{}", ana.profile_id);
    assert_eq!(app.get(&profile, &Auth::None).await.body["featured"], true);

    // Explore shows them in rows that link to the rest.
    app.sync().await;
    let explore = resolve(&app, &Auth::None, "/explore").await.body;
    let row = block(&explore, "identity.people");
    assert_eq!(
        row["design"],
        json!({ "frame": null, "rounded_on": null, "view": "row", "more_path": "/people" })
    );
    assert_eq!(row["data"]["items"][0]["id"], ana.profile_id.to_string());
    assert_eq!(
        block(&explore, "groups.list")["data"]["items"][0]["id"],
        group
    );
    assert!(
        block(&explore, "events.list")["data"]["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Unfeatured, they leave the row.
    assert_eq!(
        app.delete(&path, &boss.auth).await.status,
        StatusCode::NO_CONTENT
    );
    let featured = app
        .get("/api/v1/people?featured=true", &Auth::None)
        .await
        .body;
    assert!(featured["items"].as_array().unwrap().is_empty());

    // A block's "more" link must be a path on this site.
    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let explore_id = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/explore")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = format!("/api/v1/admin/layout/pages/{explore_id}");
    let mut page = app.get(&path, &boss.auth).await.body;
    page["blocks"][0]["design"]["more_path"] = json!("javascript:alert(1)");
    app.confirm(&boss).await;
    assert_eq!(
        app.put(&path, &boss.auth, page).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_main_menu_is_unas_site_menu(pool: PgPool) {
    let app = app(&pool).await;
    // Each module's home in UNA's install order and About last; Explore is a tab, not here.
    let main = app.get("/api/v1/layout/menus/main", &Auth::None).await.body;
    let labels: Vec<&str> = main["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        [
            "Home",
            "People",
            "Posts",
            "Groups",
            "Discussions",
            "Photos",
            "Videos",
            "Files",
            "Albums",
            "Events",
            "About"
        ]
    );
    // Home is hidden on phones, as UNA's install hides it: the logo and the tab bar lead home there.
    assert_eq!(main["items"][0]["hidden_on"], json!(["phone"]));
    assert!(main["items"][1].get("hidden_on").is_none());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_footer_is_unas(pool: PgPool) {
    let app = app(&pool).await;
    let footer = app
        .get("/api/v1/layout/menus/footer", &Auth::None)
        .await
        .body;
    let kinds: Vec<&str> = footer["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["target"]["type"].as_str().unwrap())
        .collect();
    // The language switcher is left out: the site serves one language.
    assert_eq!(
        kinds,
        [
            "route",
            "route",
            "route",
            "route",
            "copyright",
            "powered_by"
        ]
    );
    let copyright = &footer["items"][4];
    assert_eq!(copyright["label_key"], "menu.copyright");
    assert_eq!(copyright["owner"], "UNA", "the site's name");
    assert!(copyright.get("locales").is_none());
    assert_eq!(footer["items"][5]["label_key"], "menu.powered_by");
    assert!(footer["items"][5].get("owner").is_none());
    // The site's name is the owner.
    let boss = admin(&app).await;
    let saved = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "Ana & Co", "default_locale": "en" }),
        )
        .await;
    assert!(saved.status.is_success(), "{}", saved.body);
    app.sync().await;
    let footer = app
        .get("/api/v1/layout/menus/footer", &Auth::None)
        .await
        .body;
    assert_eq!(footer["items"][4]["owner"], "Ana & Co");

    // Admins add the new kinds as any other; the switcher is still left out with one language.
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/footer",
            &boss.auth,
            json!({ "items": [
                { "label": "Made with care", "target": { "type": "text" } },
                { "label": "Language", "target": { "type": "action", "action": "switch_language" } },
                { "label": "Powered by UNA", "target": { "type": "powered_by" } },
            ] }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let footer = app
        .get("/api/v1/layout/menus/footer", &Auth::None)
        .await
        .body;
    let labels: Vec<&str> = footer["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Made with care", "Powered by UNA"]);
    assert_eq!(
        app.state().i18n().locales("en"),
        ["en"],
        "a second locale would bring the switcher back"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_have_unas_header(pool: PgPool) {
    let app = app(&pool).await;
    // The home page's sign-in form as UNA's: a title icon and a line under the title.
    let home = resolve(&app, &Auth::None, "/").await.body;
    let sign_in = block(&home, "layout.form");
    assert_eq!(sign_in["icon"], "user-round-key");
    assert_eq!(sign_in["description"], "");
    assert_eq!(sign_in["description_key"], "block.sign_in.description");
    assert!(sign_in["header_icon"].is_null());

    let boss = admin(&app).await;
    let page = |block: Value| {
        json!({
            "uri": "/headed",
            "layout": "single",
            "blocks": [block],
        })
    };
    for (bad, field) in [
        (json!({ "icon": "User Round" }), "blocks[0].icon"),
        (json!({ "header_icon": "<svg>" }), "blocks[0].header_icon"),
        (
            json!({ "description_key": "Not a key" }),
            "blocks[0].description_key",
        ),
        (
            json!({ "description": "x".repeat(301) }),
            "blocks[0].description",
        ),
    ] {
        let mut input = json!({ "cell": "main", "kind": "layout.text", "params": { "body_html": "<p>Hi</p>" } });
        input
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        let refused = app
            .post("/api/v1/admin/layout/pages", &boss.auth, page(input))
            .await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.body
        );
        assert!(
            refused.body.to_string().contains(field),
            "{field}: {}",
            refused.body
        );
    }
    let created = app
        .post(
            "/api/v1/admin/layout/pages",
            &boss.auth,
            page(json!({
                "cell": "main", "kind": "layout.text", "title": "Welcome",
                "description": "  A line under it.  ", "icon": "sparkles", "header_icon": "rocket",
                "params": { "body_html": "<p>Hi</p>" },
            })),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    let saved = &created.body["blocks"][0];
    assert_eq!(saved["description"], "A line under it.");
    assert_eq!(saved["icon"], "sparkles");
    assert_eq!(saved["header_icon"], "rocket");
    let resolved = resolve(&app, &Auth::None, "/headed").await.body;
    let text = block(&resolved, "layout.text");
    assert_eq!(text["description"], "A line under it.");
    assert!(text["description_key"].is_null());
    assert_eq!(text["icon"], "sparkles");
    assert_eq!(text["header_icon"], "rocket");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn forms_carry_their_label_style_links_and_notice(pool: PgPool) {
    let app = app(&pool).await;
    let login = app
        .get("/api/v1/forms/identity.login", &Auth::None)
        .await
        .body;
    assert_eq!(login["label_style"], "regular");
    let password = login["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["field"] == "password")
        .unwrap();
    assert_eq!(
        password["link"],
        json!({ "label_key": "form.identity.login.password.link", "path": "/forgot-password" })
    );
    assert!(
        login["fields"][0]["link"].is_null(),
        "only the password has one"
    );
    assert_eq!(login["notice"]["key"], "form.identity.login.notice");
    assert_eq!(
        login["notice"]["links"],
        json!([
            { "name": "terms", "path": "/terms", "label_key": "form.identity.notice.terms" },
            { "name": "privacy", "path": "/privacy", "label_key": "form.identity.notice.privacy" },
        ])
    );
    // Every word they name is in the catalog, and the notice's arguments are its links.
    let catalog = app.get("/api/v1/i18n/en", &Auth::None).await.body;
    for form in ["identity.login", "identity.register"] {
        let doc = app
            .get(&format!("/api/v1/forms/{form}"), &Auth::None)
            .await
            .body;
        for line in ["notice", "switch"] {
            let message = catalog["messages"][doc[line]["key"].as_str().unwrap()]
                .as_str()
                .unwrap_or_else(|| panic!("{form}: the {line}'s key is in the catalog"));
            for link in doc[line]["links"].as_array().unwrap() {
                assert!(
                    message.contains(&format!("{{{}}}", link["name"].as_str().unwrap())),
                    "{message}"
                );
                assert!(catalog["messages"][link["label_key"].as_str().unwrap()].is_string());
            }
        }
        for field in doc["fields"].as_array().unwrap() {
            if let Some(key) = field["link"]["label_key"].as_str() {
                assert!(catalog["messages"][key].is_string(), "{key}");
            }
        }
    }
    // A block can leave the notice out; forms without one send `null`.
    let bare = app
        .get("/api/v1/forms/identity.login?notice=false", &Auth::None)
        .await
        .body;
    assert!(bare["notice"].is_null());
    let forgot = app
        .get("/api/v1/forms/identity.forgot_password", &Auth::None)
        .await
        .body;
    assert!(forgot["notice"].is_null());
    assert!(forgot["switch"].is_null());
    assert_eq!(login["switch"]["key"], "form.identity.login.switch");
    assert_eq!(login["switch"]["links"][0]["path"], "/register");

    // The site's label style, and one form's own; only admins set them.
    let boss = admin(&app).await;
    let ana = app.member("ana").await;
    let style = json!({ "label_style": "adaptive", "label_style_overrides": { "identity.register": "regular" } });
    let denied = app
        .put("/api/v1/admin/settings/forms", &ana.auth, style.clone())
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let bad = app
        .put(
            "/api/v1/admin/settings/forms",
            &boss.auth,
            json!({ "label_style_overrides": { "Login Form": "adaptive" } }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let saved = app
        .put("/api/v1/admin/settings/forms", &boss.auth, style)
        .await;
    assert!(saved.status.is_success(), "{}", saved.body);
    app.sync().await;
    let style_of = |form: &'static str| {
        let app = &app;
        async move {
            app.get(&format!("/api/v1/forms/{form}"), &Auth::None)
                .await
                .body["label_style"]
                .clone()
        }
    };
    assert_eq!(style_of("identity.login").await, "adaptive");
    assert_eq!(style_of("identity.register").await, "regular");
}

/// The forms that set a new password say how long it may be, by the site's
/// setting, so a client can show the rule and check it as it is typed; a
/// form that asks for the current password doesn't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn new_password_fields_carry_the_sites_length(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let rule = |form: &'static str, field: &'static str| {
        let (app, auth) = (&app, &boss.auth);
        async move {
            let doc = app.get(&format!("/api/v1/forms/{form}"), auth).await.body;
            let property = doc["schema"]["properties"][field].clone();
            assert!(property.is_object(), "{form}: {field}");
            (property["minLength"].clone(), property["maxLength"].clone())
        }
    };
    for (form, field) in [
        ("identity.register", "password"),
        ("identity.reset_password", "password"),
        ("identity.password", "new_password"),
    ] {
        assert_eq!(rule(form, field).await, (json!(10), json!(128)), "{form}");
    }
    // Merged into the property the form has: its own keywords stay.
    let reset = app
        .get("/api/v1/forms/identity.reset_password", &Auth::None)
        .await
        .body;
    assert!(!reset["schema"]["properties"]["password"]["type"].is_null());
    assert_eq!(
        rule("identity.login", "password").await,
        (Value::Null, Value::Null)
    );
    assert_eq!(
        rule("identity.password", "current_password").await,
        (Value::Null, Value::Null)
    );
    // The register form's fields and required ones are as they were.
    let register = app
        .get("/api/v1/forms/identity.register", &Auth::None)
        .await
        .body;
    let passwords = register["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["field"] == "password")
        .count();
    assert_eq!(passwords, 1);
    assert!(
        register["schema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("password"))
    );

    let saved = app
        .put(
            "/api/v1/admin/settings/identity",
            &boss.auth,
            json!({ "min_password_length": 12 }),
        )
        .await;
    assert!(saved.status.is_success(), "{}", saved.body);
    app.sync().await;
    assert_eq!(rule("identity.register", "password").await.0, json!(12));
    assert_eq!(rule("identity.password", "new_password").await.0, json!(12));
}

/// A site's module with a second language.
struct German;

impl una_kernel::Module for German {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "german",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.translations(
            "de",
            r#"{"menu.copyright": "© {year} {owner}. Alle Rechte vorbehalten."}"#,
        );
    }
}

/// The catalogs the server ships in other languages (this module's
/// German, the layout's own Russian) are offered to a site: none is in
/// its switcher until the site makes it its default or switches it on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_footer_switches_between_the_sites_languages(pool: PgPool) {
    let app = app_with(&pool, vec![Arc::new(German)]).await;
    let footer = || async {
        app.get("/api/v1/layout/menus/footer", &Auth::None)
            .await
            .body
    };
    let kinds = |footer: &Value| -> Vec<String> {
        footer["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["target"]["type"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        kinds(&footer().await),
        [
            "route",
            "route",
            "route",
            "route",
            "copyright",
            "powered_by"
        ],
        "a site that took up no other language has no switcher"
    );
    let known: Vec<String> = app
        .state()
        .languages()
        .into_iter()
        .map(|l| l.locale)
        .collect();
    assert_eq!(
        known,
        ["en", "de", "ru"],
        "the server has them all the same"
    );

    // German made the site's default is served, and comes first.
    let boss = admin(&app).await;
    let saved = app
        .put(
            "/api/v1/admin/settings/site",
            &boss.auth,
            json!({ "name": "UNA", "default_locale": "de" }),
        )
        .await;
    assert!(saved.status.is_success(), "{}", saved.body);
    app.sync().await;
    let with_german = footer().await;
    assert_eq!(
        kinds(&with_german),
        [
            "route",
            "route",
            "route",
            "route",
            "copyright",
            "action",
            "powered_by"
        ],
        "with two languages the switcher is in"
    );
    let items = with_german["items"].as_array().unwrap();
    let switcher = &items[5];
    assert_eq!(switcher["target"]["action"], "switch_language");
    assert_eq!(switcher["locales"], json!(["de", "en"]));
    assert!(items[4].get("locales").is_none());

    // Russian switched on joins them, after the default.
    let on = app
        .patch(
            "/api/v1/admin/i18n/languages/ru",
            &boss.auth,
            json!({ "enabled": true }),
        )
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);
    assert_eq!(
        footer().await["items"][5]["locales"],
        json!(["de", "en", "ru"])
    );
}

/// A language the site added is in the switcher as a built-in one is;
/// switched off, it is in it no more.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_footer_switches_to_the_languages_the_site_added(pool: PgPool) {
    let app = app(&pool).await;
    let switcher = || async {
        let footer = app
            .get("/api/v1/layout/menus/footer", &Auth::None)
            .await
            .body;
        footer["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["target"]["action"] == "switch_language")
            .map(|i| i["locales"].clone())
    };
    assert_eq!(switcher().await, None, "English alone");
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, position) VALUES ('ru', 'Русский', 1), ('he', 'עברית', 2)",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(switcher().await, Some(json!(["en", "ru", "he"])));
    sqlx::query("UPDATE i18n_languages SET enabled = false WHERE locale = 'ru'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(switcher().await, Some(json!(["en", "he"])));
    sqlx::query("DELETE FROM i18n_languages")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(switcher().await, None);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn nothing_leads_to_sign_up_while_registration_is_closed(pool: PgPool) {
    let app = app(&pool).await;
    let form = app.get("/api/v1/forms/identity.login", &Auth::None).await;
    assert_eq!(form.status, StatusCode::OK);
    assert_eq!(form.body["switch"]["links"][0]["path"], "/register");
    let account = app
        .get("/api/v1/layout/menus/account", &Auth::None)
        .await
        .body;
    let actions = |menu: &Value| -> Vec<String> {
        menu["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|i| i["target"]["action"].as_str().map(str::to_owned))
            .collect()
    };
    assert!(actions(&account).iter().any(|a| a == "sign_up"));
    assert_eq!(
        resolve(&app, &Auth::None, "/&platform=native").await.body["splash"]["sign_up"],
        true
    );

    app.state()
        .settings()
        .update(
            app.state().db(),
            una_identity::IdentitySettings {
                allow_registration: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let form = app.get("/api/v1/forms/identity.login", &Auth::None).await;
    assert_eq!(form.status, StatusCode::OK);
    assert!(form.body["switch"].is_null(), "{}", form.body["switch"]);
    // The rest of the form is as it was.
    assert_eq!(form.body["notice"]["key"], "form.identity.login.notice");
    let account = app
        .get("/api/v1/layout/menus/account", &Auth::None)
        .await
        .body;
    assert!(!actions(&account).iter().any(|a| a == "sign_up"));
    assert!(actions(&account).iter().any(|a| a == "sign_in"));
    // Nor the splash; its sign-in form block's line is gone with the form's.
    let home = resolve(&app, &Auth::None, "/?fresh=1&platform=native")
        .await
        .body;
    assert_eq!(home["splash"]["sign_up"], false, "{}", home["splash"]);
    assert!(block(&home, "layout.form")["data"]["switch"].is_null());
    // Sign-up's own line back to sign-in stays.
    let register = app
        .get("/api/v1/forms/identity.register", &Auth::None)
        .await;
    assert_eq!(register.body["switch"]["links"][0]["path"], "/login");
}

/// A profile's page is all there for those its `visible_to` reaches, and
/// for everyone else it is the profile's card alone, as UNA's private
/// profile page: no blocks answered with refusals, and none of the blocks
/// that list what the profile made. The change shows in the next page.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_private_profiles_page_is_its_card_alone(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let member = app.member("member").await;
    let friend = app.member("friend").await;
    for (who, whom) in [(&friend, &ana), (&ana, &friend)] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/friend", whom.profile_id),
                &who.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let blocked = app.member("blocked").await;
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", blocked.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    let staff = app.member("staff").await;
    app.grant(&staff, "moderator").await;
    // Past a profile's audience only under an elevation (A5).
    app.elevate(&staff, "moderator", "identity.profiles.view_restricted")
        .await;
    let said = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    let path = format!("/people/{}", ana.profile_id);
    let set = |audience: &'static str| {
        let (app, ana) = (&app, &ana);
        async move {
            let reply = app
                .patch(
                    &format!("/api/v1/profiles/{}", ana.profile_id),
                    &ana.auth,
                    json!({ "about": "Sails.", "visible_to": audience }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        }
    };
    let everything = [
        "main/identity.profile",
        "main/timeline.post",
        "main/timeline.profile",
        "side/fields.profile_info",
        "side/photos.list",
        "side/videos.list",
    ];
    let viewers: [(&str, &Auth, bool); 6] = [
        ("guest", &Auth::None, false),
        ("member", &member.auth, false),
        ("blocked", &blocked.auth, false),
        ("friend", &friend.auth, true),
        ("owner", &ana.auth, true),
        ("staff", &staff.auth, true),
    ];

    // Open to everyone: the whole page, for everyone but one ana blocks,
    // to whom it is a private profile's: its card alone, restricted.
    set("public").await;
    for (who, auth, _) in viewers {
        let page = resolve(&app, auth, &path).await;
        assert_eq!(page.status, StatusCode::OK, "{who}: {}", page.body);
        if who == "blocked" {
            assert_eq!(blocks(&page.body), ["main/identity.profile"], "{who}");
            let card = block(&page.body, "identity.profile");
            assert_eq!(card["data"]["restricted"], true, "{who}: {card}");
            continue;
        }
        assert_eq!(blocks(&page.body), everything, "{who}");
        let card = block(&page.body, "identity.profile");
        assert_eq!(card["data"]["restricted"], false, "{who}");
        assert_eq!(card["data"]["about"], "Sails.", "{who}");
        // The composer answers its owner alone: anyone else's is a refusal, which clients leave out.
        let composer = block(&page.body, "timeline.post");
        assert_eq!(
            composer["error"].is_null(),
            who == "owner",
            "{who}: {composer}"
        );
    }

    // For friends: at once, without a word to the caches.
    set("friends").await;
    for (who, auth, reached) in viewers {
        let page = resolve(&app, auth, &path).await;
        assert_eq!(page.status, StatusCode::OK, "{who}: {}", page.body);
        let card = block(&page.body, "identity.profile");
        assert!(card["error"].is_null(), "{who}: {card}");
        assert_eq!(card["data"]["handle"], "ana", "{who}");
        assert_eq!(card["data"]["restricted"], !reached, "{who}");
        if reached {
            assert_eq!(blocks(&page.body), everything, "{who}");
            assert_eq!(card["data"]["about"], "Sails.", "{who}");
            assert!(
                block(&page.body, "timeline.profile")["error"].is_null(),
                "{who}"
            );
        } else {
            assert_eq!(blocks(&page.body), ["main/identity.profile"], "{who}");
            assert_eq!(card["data"]["about"], "", "{who}");
        }
    }

    // Open again, and the page is whole again.
    set("public").await;
    let page = resolve(&app, &Auth::None, &path).await;
    assert_eq!(blocks(&page.body), everything);

    // A page without the card is closed by what its other blocks answer:
    // the photos and videos, which answer anyone, go with them.
    set("private").await;
    sqlx::query("DELETE FROM page_blocks WHERE page_id = 9 AND kind = 'identity.profile'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let page = resolve(&app, &member.auth, &path).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(blocks(&page.body), Vec::<String>::new(), "{}", page.body);
    let page = resolve(&app, &ana.auth, &path).await;
    assert_eq!(blocks(&page.body), everything[1..], "{}", page.body);
}

/// The profile forms offer who may see the profile and who may contact
/// it, after the description, worded by the catalog with UNA's labels, and
/// the edit form starts from what the profile has.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_forms_choose_their_audiences(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let set = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "visible_to": "friends", "contactable_by": "followers" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let catalog = app.get("/api/v1/i18n/en", &Auth::None).await.body;
    let audiences = ["public", "members", "followers", "friends", "private"];

    let edit = app
        .get(
            &format!("/api/v1/forms/identity.profile?id={}", ana.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(edit.status, StatusCode::OK, "{}", edit.body);
    let new = app
        .get("/api/v1/forms/identity.new_profile", &ana.auth)
        .await;
    assert_eq!(new.status, StatusCode::OK, "{}", new.body);
    for (form, after) in [(&edit.body, "about"), (&new.body, "handle")] {
        let fields: Vec<&str> = form["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["field"].as_str().unwrap())
            .collect();
        let at = fields.iter().position(|f| *f == after).unwrap();
        assert_eq!(
            fields[at + 1..at + 3],
            ["visible_to", "contactable_by"],
            "{fields:?}"
        );
        for field in ["visible_to", "contactable_by"] {
            let hint = form["fields"]
                .as_array()
                .unwrap()
                .iter()
                .find(|f| f["field"] == field)
                .unwrap();
            assert_eq!(hint["widget"], "select", "{hint}");
            // The choices are the five audiences, never content's `context`.
            let property = &form["schema"]["properties"][field];
            assert_eq!(
                property["oneOf"][0]["$ref"], "#/$defs/FieldAudience",
                "{property}"
            );
            assert_eq!(
                form["schema"]["$defs"]["FieldAudience"]["enum"],
                json!(audiences)
            );
            for audience in audiences {
                let key = format!("form.identity.{field}.{audience}");
                assert!(catalog["messages"][&key].is_string(), "{key}");
            }
            for key in [
                format!("form.identity.{field}"),
                format!("form.identity.{field}.help"),
            ] {
                assert!(catalog["messages"][&key].is_string(), "{key}");
            }
        }
    }
    assert_eq!(
        catalog["messages"]["form.identity.visible_to"],
        "Visible to"
    );
    assert_eq!(
        catalog["messages"]["form.identity.contactable_by"],
        "Who can contact me"
    );
    assert_eq!(edit.body["values"]["visible_to"], "friends");
    assert_eq!(edit.body["values"]["contactable_by"], "followers");
    assert!(catalog["messages"]["problem.profile_restricted"].is_string());
}

/// Inserts a block on a page, as Studio would, and waits for the caches.
async fn add_block(app: &TestApp, pool: &PgPool, id: i64, page: i64, kind: &str, params: Value) {
    sqlx::query(
        "INSERT INTO page_blocks (id, page_id, cell, position, kind, params)
         VALUES ($1, $2, 'main', $1, $3, $4)",
    )
    .bind(id)
    .bind(page)
    .bind(kind)
    .bind(params)
    .execute(pool)
    .await
    .unwrap();
    app.sync().await;
}

async fn set_visible_to(app: &TestApp, who: &Member, audience: &str) {
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", who.profile_id),
            &who.auth,
            json!({ "about": "Sails.", "visible_to": audience }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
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

/// A member closing their profile can't take apart a page an admin
/// composed: where the profile is shown on a page that isn't its own, its
/// card stays as a private profile, a block about it that refuses the
/// viewer is left out, and every other block is as it was.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_closed_profile_on_another_page_takes_nothing_else_away(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let member = app.member("member").await;
    let friend = app.member("friend").await;
    befriend(&app, &ana, &friend).await;
    set_visible_to(&app, &ana, "public").await;
    let viewers: [(&str, &Auth, bool); 4] = [
        ("guest", &Auth::None, false),
        ("member", &member.auth, false),
        ("friend", &friend.auth, true),
        ("owner", &ana.auth, true),
    ];
    // What the page holds for each, before ana is on it.
    let mut explore = Vec::new();
    for (who, auth, _) in viewers {
        let page = resolve(&app, auth, "/explore").await;
        assert_eq!(page.status, StatusCode::OK, "{who}: {}", page.body);
        let there = blocks(&page.body);
        assert!(there.len() >= 2, "{who}: {there:?}");
        explore.push(there);
    }
    let with = |before: &[String], added: &[&str]| -> Vec<String> {
        let mut all = before.to_vec();
        all.extend(added.iter().map(|kind| format!("main/{kind}")));
        all.sort();
        all
    };
    let sorted = |page: &Value| {
        let mut there = blocks(page);
        there.sort();
        there
    };

    // Ana's card, featured on Explore by an admin.
    let pinned = json!({ "id": ana.profile_id.to_string() });
    add_block(&app, &pool, 9001, 2, "identity.profile", pinned.clone()).await;
    for audience in ["friends", "followers", "private"] {
        set_visible_to(&app, &ana, audience).await;
        for ((who, auth, friendly), before) in viewers.iter().zip(&explore) {
            // A friend follows too, so both audiences reach them.
            let reached = *who == "owner" || (*friendly && audience != "private");
            let page = resolve(&app, auth, "/explore").await;
            let at = format!("{audience}, {who}");
            assert_eq!(
                sorted(&page.body),
                with(before, &["identity.profile"]),
                "{at}"
            );
            let card = block(&page.body, "identity.profile");
            assert!(card["error"].is_null(), "{at}: {card}");
            assert_eq!(card["data"]["handle"], "ana", "{at}");
            assert_eq!(card["data"]["restricted"], !reached, "{at}");
        }
    }

    // And her timeline beside it: left out for those it refuses, with
    // nothing else, and there for those it takes.
    add_block(&app, &pool, 9002, 2, "timeline.profile", pinned.clone()).await;
    for audience in ["followers", "friends"] {
        set_visible_to(&app, &ana, audience).await;
        for ((who, auth, friendly), before) in viewers.iter().zip(&explore) {
            // A friend follows too, so both audiences reach them.
            let reached = *who == "owner" || (*friendly && audience != "private");
            let page = resolve(&app, auth, "/explore").await;
            let at = format!("{audience}, {who}");
            let expected: &[&str] = if reached {
                &["identity.profile", "timeline.profile"]
            } else {
                &["identity.profile"]
            };
            assert_eq!(sorted(&page.body), with(before, expected), "{at}");
        }
    }

    // The timeline alone, without the card: the page loses that block and
    // no other.
    sqlx::query("DELETE FROM page_blocks WHERE id = 9001")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    set_visible_to(&app, &ana, "followers").await;
    for ((who, auth, _), before) in viewers.iter().zip(&explore) {
        let page = resolve(&app, auth, "/explore").await;
        let expected: &[&str] = if matches!(*who, "owner" | "friend") {
            &["timeline.profile"]
        } else {
            &[]
        };
        assert_eq!(sorted(&page.body), with(before, expected), "{who}");
        // Left out, not shown as a refusal.
        let refusals = page.body["cells"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|c| c["blocks"].as_array().unwrap())
            .filter(|b| b["error"]["code"] == "profile_restricted")
            .count();
        assert_eq!(refusals, 0, "{who}: {}", page.body);
    }
}

/// On a profile's own page the card decides alone: a page with the card
/// and only blocks that answer anyone (the profile's photos and videos)
/// is still the card alone for a viewer the profile doesn't reach, and
/// whole for one it does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_closed_profiles_own_page_needs_no_refusal_to_close(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let member = app.member("member").await;
    let friend = app.member("friend").await;
    befriend(&app, &ana, &friend).await;
    sqlx::query(
        "DELETE FROM page_blocks WHERE page_id = 9 AND kind IN ('timeline.post', 'timeline.profile', 'fields.profile_info')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    set_visible_to(&app, &ana, "friends").await;
    let path = format!("/people/{}", ana.profile_id);
    let whole = [
        "main/identity.profile",
        "side/photos.list",
        "side/videos.list",
    ];
    for (who, auth, reached) in [
        ("guest", &Auth::None, false),
        ("member", &member.auth, false),
        ("friend", &friend.auth, true),
        ("owner", &ana.auth, true),
    ] {
        let page = resolve(&app, auth, &path).await;
        assert_eq!(page.status, StatusCode::OK, "{who}: {}", page.body);
        if reached {
            assert_eq!(blocks(&page.body), whole, "{who}");
        } else {
            assert_eq!(blocks(&page.body), ["main/identity.profile"], "{who}");
        }
        assert_eq!(
            block(&page.body, "identity.profile")["data"]["restricted"],
            !reached,
            "{who}"
        );
    }

    // Another closed profile's card on ana's page is a card like any
    // other: it doesn't close the page of a profile that is open.
    let bea = app.member("bea").await;
    set_visible_to(&app, &bea, "private").await;
    set_visible_to(&app, &ana, "public").await;
    add_block(
        &app,
        &pool,
        9003,
        9,
        "identity.profile",
        json!({ "id": bea.profile_id.to_string() }),
    )
    .await;
    let page = resolve(&app, &Auth::None, &path).await;
    assert_eq!(
        blocks(&page.body),
        [
            "main/identity.profile",
            "main/identity.profile",
            "side/photos.list",
            "side/videos.list"
        ],
        "{}",
        page.body
    );
}

/// Guests' pages are kept in memory for a while, but not past a change of
/// who may see a profile: the database says so, and every page kept for
/// guests is dropped. Other changes of a profile wait for the page to age,
/// as any content does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_kept_page_doesnt_outlive_a_profile_going_private(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::LayoutSettings {
                guest_cache_seconds: 300,
            },
        )
        .await
        .unwrap();
    set_visible_to(&app, &ana, "public").await;
    let said = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    let path = format!("/people/{}", ana.profile_id);
    let about = |page: &Value| block(page, "identity.profile")["data"]["about"].clone();

    let first = resolve(&app, &Auth::None, &path).await;
    assert_eq!(about(&first.body), "Sails.");
    assert!(blocks(&first.body).len() > 1);
    // Kept: a new description isn't seen yet.
    let renamed = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "about": "Sails less." }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    let kept = resolve(&app, &Auth::None, &path).await;
    assert_eq!(about(&kept.body), "Sails.", "from memory");

    // Ana goes private: the very next page a guest gets is the private one.
    let closed = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "visible_to": "private" }),
        )
        .await;
    assert_eq!(closed.status, StatusCode::OK, "{}", closed.body);
    let after = resolve(&app, &Auth::None, &path).await;
    assert_eq!(
        blocks(&after.body),
        ["main/identity.profile"],
        "{}",
        after.body
    );
    let card = block(&after.body, "identity.profile");
    assert_eq!(card["data"]["restricted"], true);
    assert_eq!(card["data"]["about"], "");
    // And that one is kept in turn, until she opens it again.
    let reopened = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "visible_to": "public" }),
        )
        .await;
    assert_eq!(reopened.status, StatusCode::OK, "{}", reopened.body);
    let again = resolve(&app, &Auth::None, &path).await;
    assert_eq!(about(&again.body), "Sails less.");
    assert!(blocks(&again.body).len() > 1);
}

/// The seeded rail and phone bar lead members to the web app's messenger and
/// their threads after Home, with the count of unread ones when the module
/// is on; guests don't see them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_find_messages_and_threads_in_the_rail_and_the_bar(pool: PgPool) {
    let app = app_with(
        &pool,
        vec![
            Arc::new(una_messages::MessagesModule),
            Arc::new(una_threads::ThreadsModule),
        ],
    )
    .await;
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(item_labels(&nav["rail"]), ["Home", "About", "Contact"]);
    assert_eq!(item_labels(&nav["bar"]), ["Home", "About"]);

    let ana = app.member("ana").await;
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(
        item_labels(&nav["rail"])[..5],
        ["Home", "Feed", "Messages", "Threads", "People"]
    );
    assert_eq!(
        item_labels(&nav["bar"]),
        ["Home", "Feed", "Messages", "Threads", "About"]
    );
    for (menu, at, name, icon) in [
        ("rail", 2, "messages", "message-square"),
        ("bar", 2, "messages", "message-square"),
        ("rail", 3, "threads", "message-circle"),
        ("bar", 3, "threads", "message-circle"),
    ] {
        let item = &nav[menu]["items"][at];
        assert_eq!(item["label_key"], format!("menu.{name}"), "{item}");
        assert_eq!(item["icon"], icon, "{item}");
        assert_eq!(
            item["target"],
            json!({ "type": "route", "path": format!("/{name}") })
        );
        assert_eq!(
            item["count"],
            json!({ "source": "badge", "badge": name }),
            "{item}"
        );
    }
}

fn item_labels(menu: &Value) -> Vec<String> {
    menu["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items in {menu}"))
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_owned())
        .collect()
}

/// A guest meets a website: the top bar's content keeps to a 1280 px
/// column in the middle, while members' bar spans the window as an app's.
/// Studio can change either.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_header_width_is_answered_for_each_audience(pool: PgPool) {
    let app = app(&pool).await;
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["header_width"], "contained");
    let ana = app.member("ana").await;
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["header_width"], "full");

    let boss = admin(&app).await;
    let saved = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "member_header": "contained", "guest_header": "full" }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    app.sync().await;
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["header_width"], "contained");
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["header_width"], "full");

    let wrong = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "guest_header": "wide" }),
        )
        .await;
    assert_eq!(
        wrong.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        wrong.body
    );
}

/// The footer is UNA's `sys_footer` under every page: the menu the
/// `navigation` settings name, answered for the viewer beside the rest of
/// the navigation, and how much of it each audience sees (guests the full
/// footer, members a quiet line), which Studio can change or turn off.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_footer_is_answered_for_each_audience(pool: PgPool) {
    let app = app(&pool).await;
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["footer"]["name"], "footer");
    // One language served: no switcher.
    assert_eq!(
        item_labels(&nav["footer"]),
        [
            "About",
            "Terms",
            "Privacy",
            "Contact",
            "Copyright",
            "Powered by UNA"
        ]
    );
    assert_eq!(
        nav["footer"]["items"][4]["target"],
        json!({ "type": "copyright" })
    );
    assert_eq!(nav["footer"]["items"][4]["owner"], "UNA");
    assert_eq!(nav["footer_style"], "full");

    let ana = app.member("ana").await;
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(
        item_labels(&nav["footer"])[..4],
        ["About", "Terms", "Privacy", "Contact"]
    );
    assert_eq!(nav["footer_style"], "compact");

    // Members' turned off, guests' made quiet.
    let boss = admin(&app).await;
    let saved = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "member_footer": "none", "guest_footer": "compact" }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    app.sync().await;
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["footer_style"], "none");
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["footer_style"], "compact");
    assert_eq!(nav["rail"]["name"], "visitor");

    // A footer menu that isn't there can't be named; a style that isn't
    // one is refused.
    let typo = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "footer_menu": "fotter" }),
        )
        .await;
    assert_eq!(
        typo.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        typo.body
    );
    assert_eq!(typo.body["errors"][0]["field"], "footer_menu");
    let odd = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "member_footer": "huge" }),
        )
        .await;
    assert_eq!(odd.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", odd.body);
    // Members can't change it.
    let refused = app
        .put(
            "/api/v1/admin/settings/navigation",
            &ana.auth,
            json!({ "member_footer": "full" }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
}

/// The frame's navigation is three menus the `navigation` settings name,
/// each answered for the viewer, with UNA's application menu in the phone
/// bar, and counts where an item's target carries one. Members and guests
/// have a main menu and a layout per screen size each, as UNA's Designer
/// sets a page type and a header menu for visitors and for members.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_navigation_follows_its_settings(pool: PgPool) {
    let app = app(&pool).await;
    let guest = app.get("/api/v1/layout/navigation", &Auth::None).await;
    assert_eq!(guest.status, StatusCode::OK, "{}", guest.body);
    let nav = guest.body;
    // Guests: UNA's visitors' site menu, in the top bar on every screen.
    assert_eq!(nav["layout"], "top");
    assert_eq!(
        nav["arrangement"],
        json!({ "desktop": "horizontal", "tablet": "horizontal", "phone": "horizontal", "phone_bar": false })
    );
    assert_eq!(nav["bar_items"], 4);
    assert_eq!(nav["rail"]["name"], "visitor");
    assert_eq!(item_labels(&nav["rail"]), ["Home", "About", "Contact"]);
    // UNA's sys_application: Home and About; More is the client's.
    assert_eq!(nav["bar"]["name"], "application");
    assert_eq!(item_labels(&nav["bar"]), ["Home", "About"]);
    assert_eq!(nav["bar"]["items"][0]["icon"], "house");
    assert_eq!(item_labels(&nav["account"]), ["Sign in", "Sign up"]);
    // Every link says where its count comes from, null when it has none.
    assert_eq!(nav["rail"]["items"][0]["count"], Value::Null);

    let ana = app.member("ana").await;
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    // Members: the site menu in a sidebar, a drawer on phones, and the phone bar.
    assert_eq!(nav["layout"], "rail");
    assert_eq!(
        nav["arrangement"],
        json!({ "desktop": "vertical", "tablet": "vertical", "phone": "vertical", "phone_bar": true })
    );
    assert_eq!(nav["rail"]["name"], "main");
    let main = item_labels(&nav["rail"]);
    assert!(main.iter().any(|l| l == "People"), "{main:?}");
    let account = nav["account"]["items"].as_array().unwrap();
    let notifications = account
        .iter()
        .find(|i| i["label"] == "Notifications")
        .unwrap_or_else(|| panic!("no Notifications in {}", nav["account"]));
    assert_eq!(
        notifications["count"],
        json!({ "source": "badge", "badge": "notifications" })
    );
    assert!(
        !account.iter().any(|i| i["label"] == "Studio"),
        "members get no Studio: {account:?}"
    );

    let boss = admin(&app).await;
    let nav = app.get("/api/v1/layout/navigation", &boss.auth).await.body;
    let studio = nav["account"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "Studio")
        .unwrap_or_else(|| panic!("no Studio in {}", nav["account"]))
        .clone();
    assert_eq!(
        studio["count"],
        json!({ "source": "studio_notices", "fields": ["moderation", "invite_requests", "failed_jobs"] })
    );

    // The messenger's count is the messages module's: without it, none.
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/application",
            &boss.auth,
            json!({ "items": [
                { "label": "Home", "target": { "type": "route", "path": "/" } },
                { "label": "Activity", "target": { "type": "route", "path": "/notifications" }, "visible_to": ["member"] },
                { "label": "Chats", "target": { "type": "route", "path": "/messenger" }, "visible_to": ["member"] },
            ] }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(item_labels(&nav["bar"]), ["Home", "Activity", "Chats"]);
    assert_eq!(nav["bar"]["items"][1]["count"]["badge"], "notifications");
    assert_eq!(nav["bar"]["items"][2]["count"], Value::Null);
    // A guest sees only Home: `visible_to` applies to each slot.
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(item_labels(&nav["bar"]), ["Home"]);

    // A menu that isn't there can't be named: a typo would empty a slot
    // for everyone.
    let typo = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "rail_menu": "mian", "bar_menu": "nowhere" }),
        )
        .await;
    assert_eq!(
        typo.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        typo.body
    );
    assert_eq!(
        typo.body["errors"],
        json!([
            { "field": "rail_menu", "code": "unknown_menu", "message": "No menu of links has this name." },
            { "field": "bar_menu", "code": "unknown_menu", "message": "No menu of links has this name." },
        ])
    );
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["rail"]["name"], "visitor");

    // A bar menu deleted since it was named shows the rail's items, and
    // the rest of the group still changes with its name kept.
    let spare = app
        .put(
            "/api/v1/admin/layout/menus/spare",
            &boss.auth,
            json!({ "items": [{ "label": "Home", "target": { "type": "route", "path": "/" } }] }),
        )
        .await;
    assert_eq!(spare.status, StatusCode::OK, "{}", spare.body);
    let changed = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "bar_menu": "spare" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let deleted = app
        .delete("/api/v1/admin/layout/menus/spare", &boss.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let changed = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({
                "bar_menu": "spare",
                "bar_items": 3,
                "guest_menu": "main",
                "member": { "desktop": "horizontal", "tablet": "vertical", "phone": "horizontal", "phone_bar": false },
            }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["layout"], "top");
    assert_eq!(nav["arrangement"]["tablet"], "vertical");
    assert_eq!(nav["arrangement"]["phone_bar"], false);
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["rail"]["name"], "main");
    assert_eq!(nav["bar_items"], 3);
    assert_eq!(nav["bar"]["name"], "main");
    assert_eq!(item_labels(&nav["bar"]), item_labels(&nav["rail"]));

    // So does one with nothing for this viewer, and a menu changed outside
    // the API is seen once its trigger has told the servers.
    let changed = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "bar_menu": "application" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    sqlx::query("UPDATE menu_items SET visible_to = '{member}' WHERE menu = 'application'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    // The PUT left the guests' menu at its default: the bar falls back to it.
    let nav = app.get("/api/v1/layout/navigation", &Auth::None).await.body;
    assert_eq!(nav["bar"]["name"], "visitor");
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["bar"]["name"], "application");
    assert_eq!(item_labels(&nav["bar"]), ["Home", "Activity", "Chats"]);

    // A deleted account menu leaves its slot empty.
    let deleted = app
        .delete("/api/v1/admin/layout/menus/account", &boss.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["account"], json!({ "name": "account", "items": [] }));

    // Names and counts are checked.
    let bad = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "rail_menu": "Main menu", "guest_menu": "", "bar_items": 9 }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let fields: Vec<&str> = bad.body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["rail_menu", "guest_menu", "bar_items"]);

    // A layout names a way for each screen size.
    let bad = app
        .put(
            "/api/v1/admin/settings/navigation",
            &boss.auth,
            json!({ "guest": { "desktop": "diagonal", "tablet": "vertical", "phone": "vertical", "phone_bar": true } }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);

    // Members and guests change nothing.
    for who in [&ana.auth, &Auth::None] {
        let denied = app
            .put(
                "/api/v1/admin/settings/navigation",
                who,
                json!({ "guest_menu": "main" }),
            )
            .await;
        assert!(
            matches!(
                denied.status,
                StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED
            ),
            "{}",
            denied.status
        );
    }
}

/// The navigation is Studio's Navigation part's to change, as the menus it
/// names are: a Studio role holding `studio.structure` alone opens this
/// group and no other.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_navigation_is_the_structure_parts(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO studio_roles (key, title, description, position) VALUES ('builder', 'Builder', '', 5)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO studio_role_permissions (role, permission) VALUES ('builder', 'studio.structure')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let builder = app.member("builder").await;
    app.grant_studio(&builder, "builder").await;
    app.confirm(&builder).await;
    let listed = app.get("/api/v1/admin/settings", &builder.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let keys: Vec<&str> = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["navigation"]);
    let changed = app
        .put(
            "/api/v1/admin/settings/navigation",
            &builder.auth,
            json!({ "guest_menu": "main" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let other = app
        .put(
            "/api/v1/admin/settings/layout",
            &builder.auth,
            json!({ "guest_cache_seconds": 1 }),
        )
        .await;
    assert_eq!(other.status, StatusCode::FORBIDDEN, "{}", other.body);
}

/// The phone bar shows the rail's items when its own menu has nothing a
/// phone shows: every item hidden on phones, or only actions run in place
/// and words, would leave a bar of More alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_bar_falls_back_when_a_phone_shows_none_of_its_items(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;
    for items in [
        json!([
            { "label": "Home", "target": { "type": "route", "path": "/" }, "hidden_on": ["phone"] },
            { "label": "About", "target": { "type": "route", "path": "/about" }, "hidden_on": ["phone", "tablet"] },
        ]),
        json!([
            { "label": "Sign out", "target": { "type": "action", "action": "sign_out" } },
            { "label": "Words", "target": { "type": "text" } },
        ]),
    ] {
        let saved = app
            .put(
                "/api/v1/admin/layout/menus/application",
                &boss.auth,
                json!({ "items": items }),
            )
            .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
        let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
        assert_eq!(nav["bar"]["name"], "main", "{items}");
        assert_eq!(item_labels(&nav["bar"]), item_labels(&nav["rail"]));
    }
    // One item a phone opens is enough to keep the bar's own menu.
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/application",
            &boss.auth,
            json!({ "items": [
                { "label": "Sign out", "target": { "type": "action", "action": "sign_out" } },
                { "label": "About", "target": { "type": "route", "path": "/about" }, "hidden_on": ["desktop"] },
            ] }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let nav = app.get("/api/v1/layout/navigation", &ana.auth).await.body;
    assert_eq!(nav["bar"]["name"], "application");
    assert_eq!(item_labels(&nav["bar"]), ["Sign out", "About"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn page_headers_inherit_sections_and_override(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;

    // Seeded Discussions pages inherit the `discussions` section: capsule tabs, and a quiet New discussion for members.
    let member_disc = app
        .get(
            "/api/v1/layout/resolve?path=/discussions/popular",
            &ana.auth,
        )
        .await;
    assert_eq!(member_disc.status, StatusCode::OK);
    let h = &member_disc.body["header"];
    assert_eq!(h["section"], "discussions");
    assert_eq!(h["title_key"], "page.discussions");
    assert_eq!(h["icon"], "messages-square");
    assert_eq!(h["title_visible"], true);
    assert_eq!(h["cover_visible"], false);
    assert_eq!(h["tabs_variant"], "capsule");
    assert_eq!(h["tabs_size"], "md");
    assert_eq!(h["tabs"].as_array().unwrap().len(), 3);
    assert_eq!(h["actions"].as_array().unwrap().len(), 1);
    assert_eq!(h["actions"][0]["label_key"], "menu.new_discussion");
    assert_eq!(h["actions"][0]["icon"], "plus");
    assert_eq!(h["actions"][0]["emphasis"], "default");

    // Guests see tabs but not member-only actions.
    let guest_disc = app
        .get("/api/v1/layout/resolve?path=/discussions", &Auth::None)
        .await;
    assert_eq!(guest_disc.status, StatusCode::OK);
    assert!(guest_disc.body["header"]["actions"].is_null());

    // Section update via Studio API switches tabs to capsule/sm and enables cover for all.
    let saved_sec = app
        .put(
            "/api/v1/admin/layout/sections/discussions",
            &boss.auth,
            json!({
                "title": "",
                "title_key": "page.discussions",
                "icon": "messages-square",
                "submenu": "discussions",
                "actions_menu": "discussions_actions",
                "design": {
                    "cover": "all",
                    "title_show": "all",
                    "tabs_variant": "capsule",
                    "tabs_size": "sm",
                    "actions_max_visible": 2
                }
            }),
        )
        .await;
    assert_eq!(saved_sec.status, StatusCode::OK, "{}", saved_sec.body);

    let after = app
        .get("/api/v1/layout/resolve?path=/discussions", &ana.auth)
        .await;
    assert_eq!(after.body["header"]["cover_visible"], true);
    assert_eq!(after.body["header"]["tabs_variant"], "capsule");
    assert_eq!(after.body["header"]["tabs_size"], "sm");
    assert_eq!(after.body["header"]["actions_max_visible"], 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guest_layout_override_and_side_fallback(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;

    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let disc_id = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/discussions")
        .unwrap()["id"]
        .as_str()
        .unwrap();
    let mut def = app
        .get(&format!("/api/v1/admin/layout/pages/{disc_id}"), &boss.auth)
        .await
        .body;
    def["design"]["width"] = json!("wide");
    def["design"]["guest_layout"] = json!({
        "layout": "single",
        "width": "narrow",
        "sticky_columns": false,
        "side_fallback": "above",
        "padding_hidden_on": ["phone"]
    });
    let saved = app
        .put(
            &format!("/api/v1/admin/layout/pages/{disc_id}"),
            &boss.auth,
            def.clone(),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    let member_page = app
        .get("/api/v1/layout/resolve?path=/discussions", &ana.auth)
        .await
        .body;
    assert_eq!(member_page["layout"], "sidebar_left");
    assert_eq!(member_page["design"]["width"], "wide");

    let guest_page = app
        .get("/api/v1/layout/resolve?path=/discussions", &Auth::None)
        .await
        .body;
    assert_eq!(guest_page["layout"], "single");
    assert_eq!(guest_page["design"]["width"], "narrow");
    assert_eq!(guest_page["design"]["sticky_columns"], false);
    assert_eq!(
        blocks(&guest_page),
        vec!["main/discussions.categories", "main/discussions.list"]
    );

    def["design"]["guest_layout"]["side_fallback"] = json!("hide");
    let saved = app
        .put(
            &format!("/api/v1/admin/layout/pages/{disc_id}"),
            &boss.auth,
            def,
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let guest_hidden = app
        .get("/api/v1/layout/resolve?path=/discussions", &Auth::None)
        .await
        .body;
    assert_eq!(blocks(&guest_hidden), vec!["main/discussions.list"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_inherit_section_layout_and_can_override(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;

    let sections = app
        .get("/api/v1/admin/layout/sections", &boss.auth)
        .await
        .body;
    let mut disc_section = sections
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "discussions")
        .unwrap()
        .clone();
    disc_section["layout"] = json!({
        "layout": "sidebar_right",
        "width": "wide",
        "sticky_columns": false,
        "side_fallback": "below",
        "guest_layout": {
            "layout": "single",
            "width": "narrow",
            "sticky_columns": false,
            "side_fallback": "hide",
        }
    });
    let saved = app
        .put(
            "/api/v1/admin/layout/sections/discussions",
            &boss.auth,
            disc_section,
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(saved.body["layout"]["layout"], "sidebar_right");

    // Every page in the discussions section inherits the section layout for both members and guests.
    for path in [
        "/discussions",
        "/discussions/popular",
        "/discussions/unanswered",
    ] {
        let member = app
            .get(&format!("/api/v1/layout/resolve?path={path}"), &ana.auth)
            .await
            .body;
        assert_eq!(member["layout"], "sidebar_right", "{path}");
        assert_eq!(member["design"]["width"], "wide", "{path}");
        assert_eq!(member["design"]["sticky_columns"], false, "{path}");

        let guest = app
            .get(&format!("/api/v1/layout/resolve?path={path}"), &Auth::None)
            .await
            .body;
        assert_eq!(guest["layout"], "single", "{path}");
        assert_eq!(guest["design"]["width"], "narrow", "{path}");
        assert_eq!(blocks(&guest), vec!["main/discussions.list"], "{path}");
    }

    // Opting one subpage out of section layout inheritance overrides only that page.
    let pages = app.get("/api/v1/admin/layout/pages", &boss.auth).await.body;
    let popular_id = pages
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["uri"] == "/discussions/popular")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut popular_def = app
        .get(
            &format!("/api/v1/admin/layout/pages/{popular_id}"),
            &boss.auth,
        )
        .await
        .body;
    popular_def["layout"] = json!("sidebar_left");
    popular_def["design"]["inherit_section_layout"] = json!(false);
    popular_def["design"]["width"] = json!("standard");
    popular_def["design"]["guest_layout"] = json!(null);
    let saved_page = app
        .put(
            &format!("/api/v1/admin/layout/pages/{popular_id}"),
            &boss.auth,
            popular_def,
        )
        .await;
    assert_eq!(saved_page.status, StatusCode::OK, "{}", saved_page.body);

    let custom_member = app
        .get(
            "/api/v1/layout/resolve?path=/discussions/popular",
            &ana.auth,
        )
        .await
        .body;
    assert_eq!(custom_member["layout"], "sidebar_left");
    assert_eq!(custom_member["design"]["width"], "standard");
    let custom_guest = app
        .get(
            "/api/v1/layout/resolve?path=/discussions/popular",
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(custom_guest["layout"], "sidebar_left");

    // Sibling pages still inherit the section layout.
    let sibling_guest = app
        .get(
            "/api/v1/layout/resolve?path=/discussions/unanswered",
            &Auth::None,
        )
        .await
        .body;
    assert_eq!(sibling_guest["layout"], "single");
    assert_eq!(sibling_guest["design"]["width"], "narrow");
}

/// The discussions tabs' lists let the address change them; other blocks
/// only take what they leave unset, and nothing changes what the path says.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_address_changes_a_tabs_list_but_never_its_path(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let endpoint = |page: &Value, kind: &str| {
        let b = block(page, kind);
        assert!(b["error"].is_null(), "{b}");
        b["endpoint"].as_str().unwrap().to_owned()
    };
    let list = |page: &una_testkit::Reply| {
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        endpoint(&page.body, "discussions.list")
    };

    // A tab's own settings are its defaults.
    let popular = resolve(&app, &Auth::None, "/discussions/popular").await;
    assert!(list(&popular).contains("sort=top"), "{}", list(&popular));
    // The address replaces them, an empty value removes one, and a value
    // that doesn't fit is left out.
    let recent = resolve(&app, &Auth::None, "/discussions/popular%3Fsort%3Drecent").await;
    let recent = list(&recent);
    assert!(
        recent.contains("sort=recent") && !recent.contains("top"),
        "{recent}"
    );
    let all = resolve(&app, &Auth::None, "/discussions/popular%3Fsort%3D").await;
    assert!(!list(&all).contains("sort"), "{}", list(&all));
    // A discussions tab is a view the Display menu changes
    // (docs/list-navigation.md): its filter and period too.
    let unanswered = resolve(&app, &Auth::None, "/discussions/unanswered%3Ffilter%3D").await;
    assert!(
        !list(&unanswered).contains("filter="),
        "{}",
        list(&unanswered)
    );
    let period = resolve(&app, &Auth::None, "/discussions/popular%3Fperiod%3Dyear").await;
    assert!(list(&period).contains("period=year"), "{}", list(&period));
    // A flag is a word in the address: Featured posts with Show: All are
    // every post, and every tab can show the featured ones.
    for (asked, kept) in [
        ("/posts/featured", true),
        ("/posts/featured%3Ffeatured%3D", false),
        ("/posts/featured%3Ffeatured%3Dfalse", false),
        ("/posts/featured%3Ffeatured%3Dsideways", true),
        ("/posts%3Ffeatured%3Dtrue", true),
        ("/photos/popular%3Ffeatured%3Dtrue", true),
        ("/albums%3Ffeatured%3Dtrue", true),
    ] {
        let page = resolve(&app, &Auth::None, asked).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        let kind = format!("{}.list", asked[1..].split(['/', '%']).next().unwrap());
        let url = endpoint(&page.body, &kind);
        assert_eq!(url.contains("featured=true"), kept, "{asked}: {url}");
    }
    let odd = resolve(&app, &Auth::None, "/discussions/popular%3Fsort%3Dsideways").await;
    assert!(list(&odd).contains("sort=top"), "{}", list(&odd));

    // Blocks that don't let it keep their own: the feed's side list and
    // explore's curated rows.
    let feed = resolve(&app, &ana.auth, "/feed%3Flimit%3D50").await;
    assert!(endpoint(&feed.body, "discussions.list").contains("limit=5"));
    let explore = resolve(&app, &Auth::None, "/explore%3Fsort%3Drecent").await;
    assert!(endpoint(&explore.body, "posts.list").contains("sort=featured"));

    // A list that does still keeps what the path gives it.
    let people: i64 = sqlx::query_scalar("SELECT id FROM pages WHERE uri = '/people/{id}'")
        .fetch_one(&pool)
        .await
        .unwrap();
    add_block(
        &app,
        &pool,
        9001,
        people,
        "discussions.list",
        json!({ "author": "{id}" }),
    )
    .await;
    sqlx::query("UPDATE page_blocks SET url_overrides = true WHERE id = 9001")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let bob = app.member("bob").await;
    let page = resolve(
        &app,
        &ana.auth,
        &format!(
            "/people/{}%3Fauthor%3D{}%26sort%3Drecent",
            ana.profile_id, bob.profile_id
        ),
    )
    .await;
    let mine = list(&page);
    assert!(
        mine.contains(&format!("author={}", ana.profile_id)),
        "{mine}"
    );
    assert!(mine.contains("sort=recent"), "{mine}");
}

/// Studio keeps whether the address may change a block.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_choose_which_blocks_the_address_changes(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let page = json!({
        "uri": "/talk",
        "layout": "single",
        "blocks": [
            { "cell": "main", "kind": "discussions.list", "params": { "sort": "top" }, "url_overrides": true },
        ],
    });
    let made = app
        .post("/api/v1/admin/layout/pages", &boss.auth, page)
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["id"].as_str().unwrap();
    let stored = app
        .get(&format!("/api/v1/admin/layout/pages/{id}"), &boss.auth)
        .await;
    assert_eq!(
        stored.body["blocks"][0]["url_overrides"], true,
        "{}",
        stored.body
    );
    let page = resolve(&app, &Auth::None, "/talk%3Fsort%3Drecent").await;
    let b = block(&page.body, "discussions.list");
    assert!(
        b["endpoint"].as_str().unwrap().contains("sort=recent"),
        "{b}"
    );
}

/// The categories filter the discussions list wherever the two sit on a
/// page, and lead to the list's own page from a page without it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn categories_filter_the_list_on_their_page_or_lead_to_it(pool: PgPool) {
    let app = app(&pool).await;
    let target = |page: &Value| block(page, "discussions.categories")["target"].clone();

    let page = resolve(&app, &Auth::None, "/discussions/popular").await;
    assert_eq!(target(&page.body), "/discussions/popular");
    assert!(block(&page.body, "discussions.list")["target"].is_null());
    // With a query string the target is still the page alone.
    let page = resolve(&app, &Auth::None, "/discussions/popular%3Fsort%3Drecent").await;
    assert_eq!(target(&page.body), "/discussions/popular");

    // Swapped cells change nothing.
    sqlx::query(
        "UPDATE page_blocks SET cell = CASE cell WHEN 'main' THEN 'side' ELSE 'main' END,
             position = position + CASE cell WHEN 'main' THEN 10 ELSE 20 END
         WHERE page_id = 80",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let page = resolve(&app, &Auth::None, "/discussions/popular").await;
    assert_eq!(
        blocks(&page.body),
        ["side/discussions.list", "main/discussions.categories"]
    );
    assert_eq!(target(&page.body), "/discussions/popular");

    // Without the list they lead to its page.
    sqlx::query(
        "UPDATE page_blocks SET enabled = false WHERE page_id = 80 AND kind = 'discussions.list'",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let page = resolve(&app, &Auth::None, "/discussions/popular").await;
    assert_eq!(target(&page.body), "/discussions");

    // Without the categories the list still takes a category from the address.
    sqlx::query("UPDATE page_blocks SET enabled = false WHERE page_id = 5 AND kind = 'discussions.categories'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let page = resolve(&app, &Auth::None, "/discussions%3Fcategory%3D42").await;
    assert_eq!(blocks(&page.body), ["main/discussions.list"]);
    let list = block(&page.body, "discussions.list");
    assert!(
        list["endpoint"].as_str().unwrap().contains("category=42"),
        "{list}"
    );
}

/// A list beside its categories is titled by the one it shows, as the
/// categories' lit row says it; a title an admin gave it stands until the
/// address chooses a category.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_list_is_titled_by_the_category_it_shows(pool: PgPool) {
    let app = app(&pool).await;
    // With no categories yet there is nothing beside it to say "all" of.
    let bare = resolve(&app, &Auth::None, "/discussions").await;
    assert!(block(&bare.body, "discussions.list")["title_key"].is_null());
    sqlx::query(
        "INSERT INTO discussion_categories (id, slug, name, visible_to)
         VALUES (42, 'news', 'News & notes', NULL), (43, 'staff', 'Staff only', '{admin}')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let title = async |path: &str| {
        let page = resolve(&app, &Auth::None, path).await;
        let list = block(&page.body, "discussions.list").clone();
        (list["title"].clone(), list["title_key"].clone())
    };
    let all = (json!(""), json!("web.discussions.all_categories"));
    let news = (json!("News & notes"), Value::Null);
    assert_eq!(title("/discussions").await, all);
    assert_eq!(title("/discussions/popular").await, all);
    assert_eq!(title("/discussions%3Fcategory%3D42").await, news);
    assert_eq!(
        title("/discussions/popular%3Fcategory%3D42%26sort%3Drecent").await,
        news
    );
    // One the viewer may not see isn't named, nor one that isn't there.
    let none = (json!(""), Value::Null);
    assert_eq!(title("/discussions%3Fcategory%3D43").await, none);
    assert_eq!(title("/discussions%3Fcategory%3D99").await, none);

    // A list kept to a category is titled by it.
    let set = async |params: Value, title: &str| {
        sqlx::query("UPDATE page_blocks SET params = $1, title = $2 WHERE page_id = 5 AND kind = 'discussions.list'")
            .bind(params)
            .bind(title)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    set(json!({ "category": "42" }), "").await;
    assert_eq!(title("/discussions").await, news);
    assert_eq!(title("/discussions%3Fcategory%3D").await, all);

    // Posts' categories don't title their list.
    let posts = resolve(&app, &Auth::None, "/posts").await;
    let list = block(&posts.body, "posts.list");
    assert_eq!(
        (&list["title"], &list["title_key"]),
        (&json!(""), &Value::Null)
    );

    // The admin's own title, until the address chooses.
    set(json!({}), "Talk").await;
    assert_eq!(title("/discussions").await, (json!("Talk"), Value::Null));
    assert_eq!(title("/discussions%3Fsort%3Dtop").await.0, "Talk");
    assert_eq!(title("/discussions%3Fcategory%3D42").await, news);

    // Without the categories beside it, the list keeps what it has.
    sqlx::query("UPDATE page_blocks SET enabled = false WHERE page_id = 5 AND kind = 'discussions.categories'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(title("/discussions%3Fcategory%3D42").await.0, "Talk");
}

/// A list the address may change names the view its page is (`preset`) and
/// the section's other views of it (`section_views`), so a client can tell a changed
/// list from its view, reset it, and show a change that lands on another
/// view as that view. The address may set the discussions' filter and period
/// too, which makes Unanswered a filter of All.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_list_names_its_view_and_its_sections_views(pool: PgPool) {
    let app = app(&pool).await;
    let all = resolve(&app, &Auth::None, "/discussions").await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.body);
    let list = block(&all.body, "discussions.list");
    assert_eq!(
        list["address"],
        json!(["sort", "category", "filter", "period"])
    );
    assert!(list["preset"].is_null(), "All sets nothing: {list}");
    let views = list["section_views"].as_array().expect("section_views");
    let by_path = |path: &str| {
        views
            .iter()
            .find(|v| v["path"] == path)
            .unwrap_or_else(|| panic!("{path} in {views:?}"))["params"]
            .clone()
    };
    assert_eq!(by_path("/discussions"), json!({}));
    assert_eq!(
        by_path("/discussions/popular"),
        json!({ "sort": "top", "period": "month" })
    );
    assert_eq!(
        by_path("/discussions/unanswered"),
        json!({ "filter": "unreplied" })
    );

    // Popular is its own preset, and an address can change any of it.
    let popular = resolve(&app, &Auth::None, "/discussions/popular").await;
    let list = block(&popular.body, "discussions.list");
    assert_eq!(list["preset"], json!({ "sort": "top", "period": "month" }));
    let changed = resolve(
        &app,
        &Auth::None,
        "/discussions/unanswered%3Ffilter%3D%26period%3Dweek",
    )
    .await;
    let endpoint = block(&changed.body, "discussions.list")["endpoint"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        !endpoint.contains("filter=") && endpoint.contains("period=week"),
        "{endpoint}"
    );
}

/// The page's `?q=` searches the list the address may change, beside what
/// else the address sets: no other block, and no part of a view.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_pages_words_search_its_list(pool: PgPool) {
    let app = app(&pool).await;
    let list = async |path: &str, kind: &str| {
        let page = resolve(&app, &Auth::None, path).await;
        assert_eq!(page.status, StatusCode::OK, "{}", page.body);
        let b = block(&page.body, kind).clone();
        assert!(b["error"].is_null(), "{b}");
        b
    };
    let endpoint = async |path: &str| {
        let b = list(path, "discussions.list").await;
        b["endpoint"].as_str().unwrap().to_owned()
    };
    for (path, kind) in [
        ("/discussions", "discussions.list"),
        ("/posts", "posts.list"),
        ("/photos", "photos.list"),
        ("/videos", "videos.list"),
        ("/files", "files.list"),
        ("/albums", "albums.list"),
        ("/events", "events.list"),
        ("/events/past", "events.list"),
        ("/groups", "groups.list"),
        ("/groups/featured", "groups.list"),
        ("/people", "identity.people"),
        ("/people/featured", "identity.people"),
    ] {
        let b = list(&format!("{path}%3Fq%3Dkay%2520ak"), kind).await;
        assert_eq!(b["searchable"], true, "{kind}");
        assert!(b["endpoint"].as_str().unwrap().contains("q=kay+ak"), "{b}");
        // The words are no part of what a view of it is.
        let address = b["address"].as_array();
        assert!(!address.is_some_and(|a| a.contains(&json!("q"))), "{b}");
        assert!(b["preset"]["q"].is_null(), "{b}");
        // A section's tabs are its list's too, so they keep the words.
        let tabs = b["section_views"].as_array().unwrap();
        assert!(tabs.iter().any(|v| v["path"] == path), "{b}");
    }
    // Every section's page is as wide, whatever it lists.
    for path in [
        "/discussions",
        "/posts",
        "/photos",
        "/videos",
        "/files",
        "/albums",
        "/events",
        "/groups",
        "/people",
    ] {
        let page = resolve(&app, &Auth::None, path).await.body;
        let wide = page["layout"] != "single" || page["design"]["width"] == "wide";
        assert!(wide, "{path}: {} {}", page["layout"], page["design"]);
    }
    // With a tab's own view and what the address changes in it.
    let both = endpoint("/discussions/popular%3Fq%3Dkayak%26sort%3Drecent").await;
    for part in ["q=kayak", "sort=recent", "period=month"] {
        assert!(both.contains(part), "{part} in {both}");
    }
    // Words no list would take leave it whole, rather than failing it.
    for q in ["", "k", "%2520k%2520"] {
        let bare = endpoint(&format!("/discussions%3Fq%3D{q}")).await;
        assert!(!bare.contains("q="), "{bare}");
    }
    // A list that keeps its own values, as a side column's, isn't searched.
    let side = list("/feed%3Fq%3Dkayak", "discussions.list").await;
    assert_eq!(side["searchable"], false, "{side}");
    assert!(!side["endpoint"].as_str().unwrap().contains("q="), "{side}");
}

/// Each module's tabs, the orders its list offers and an item's way back
/// (docs/list-navigation.md), as the starting site and its migrations made
/// them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_list_offers_what_suits_its_module(pool: PgPool) {
    let app = app(&pool).await;
    let page = |reply: una_testkit::Reply| {
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        reply.body
    };
    let endpoint = |page: &Value, kind: &str| {
        let b = block(page, kind);
        assert!(b["error"].is_null(), "{b}");
        b["endpoint"].as_str().unwrap().to_owned()
    };
    let tabs = |page: &Value| -> Vec<String> {
        page["header"]["tabs"]
            .as_array()
            .map(|tabs| {
                tabs.iter()
                    .map(|t| t["target"]["path"].as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };

    // Posts: the order, the category, the time and Featured come from the
    // address, beside its categories; Popular is the month's top and
    // Featured a filter, and an address changes either.
    let posts = page(resolve(&app, &Auth::None, "/posts").await);
    assert!(
        blocks(&posts).contains(&"side/posts.categories".to_owned()),
        "{:?}",
        blocks(&posts)
    );
    assert_eq!(
        block(&posts, "posts.list")["address"],
        json!(["sort", "category", "featured", "period"])
    );
    let popular = page(
        resolve(
            &app,
            &Auth::None,
            "/posts/popular%3Fsort%3Drecent%26period%3Dyear",
        )
        .await,
    );
    let popular = endpoint(&popular, "posts.list");
    assert!(
        popular.contains("sort=recent") && popular.contains("period=year"),
        "{popular}"
    );
    let featured = page(
        resolve(
            &app,
            &Auth::None,
            "/posts/featured%3Fsort%3Dtop%26period%3Dweek",
        )
        .await,
    );
    let featured = endpoint(&featured, "posts.list");
    assert!(
        featured.contains("sort=top")
            && featured.contains("featured=true")
            && featured.contains("period=week"),
        "{featured}"
    );

    // Media and albums: the same but a category, and no tab that is an
    // order only. Their headers search their own kind.
    for (section, kind) in [
        ("photos", "photos.list"),
        ("videos", "videos.list"),
        ("files", "files.list"),
        ("albums", "albums.list"),
    ] {
        let home = page(resolve(&app, &Auth::None, &format!("/{section}")).await);
        assert_eq!(
            block(&home, kind)["address"],
            json!(["sort", "featured", "period"]),
            "{section}"
        );
        assert_eq!(home["header"]["search_scope"], section, "{section}");
        assert!(
            !tabs(&home).contains(&format!("/{section}/updated")),
            "{section}: {:?}",
            tabs(&home)
        );
        let popular = page(resolve(&app, &Auth::None, &format!("/{section}/popular")).await);
        let popular = endpoint(&popular, kind);
        assert!(
            popular.contains("sort=top") && popular.contains("period=month"),
            "{popular}"
        );
    }

    // Events are dated, not ordered: their tabs say which, and the address
    // sets nothing.
    let events = page(resolve(&app, &Auth::None, "/events").await);
    assert!(block(&events, "events.list")["address"].is_null());

    // An item's way back: its list, then its category on that list.
    let boss = admin(&app).await;
    let guides = app
        .post(
            "/api/v1/admin/posts/categories",
            &boss.auth,
            json!({ "slug": "guides", "name": "Guides" }),
        )
        .await
        .body;
    let guides = guides["id"].as_str().unwrap();
    let post = app
        .post(
            "/api/v1/posts",
            &boss.auth,
            json!({ "title": "How", "body_html": "<p>x</p>", "audience": "public", "category_id": guides }),
        )
        .await
        .body;
    let item = page(
        resolve(
            &app,
            &Auth::None,
            &format!("/posts/{}", post["id"].as_str().unwrap()),
        )
        .await,
    );
    let up = item["up"].as_array().unwrap();
    assert_eq!(up.len(), 2, "{up:?}");
    assert_eq!(up[0]["path"], "/posts");
    assert_eq!(up[1]["path"], format!("/posts?category={guides}"));
    assert_eq!(up[1]["label"], "Guides");
    // With the icon the list's page has; a post's category has none.
    assert_eq!(up[0]["icon"], "file-text");
    assert_eq!(up[1]["icon"], Value::Null);
    // A discussion's category has its own, or the folder its list draws.
    for (slug, icon, shown) in [
        ("news", json!("megaphone"), "megaphone"),
        ("plain", Value::Null, "folder"),
    ] {
        let category = app
            .post(
                "/api/v1/admin/discussions/categories",
                &boss.auth,
                json!({ "slug": slug, "name": slug, "icon": icon }),
            )
            .await
            .body;
        let talk = app
            .post(
                "/api/v1/discussions",
                &boss.auth,
                json!({ "title": "Why", "body_html": "<p>x</p>", "audience": "public", "category_id": category["id"] }),
            )
            .await
            .body;
        let item = page(
            resolve(
                &app,
                &Auth::None,
                &format!("/discussions/{}", talk["id"].as_str().unwrap()),
            )
            .await,
        );
        assert_eq!(item["up"][0]["icon"], "messages-square", "{item}");
        assert_eq!(item["up"][1]["icon"], shown, "{item}");
    }
    // A list page has none.
    assert!(posts["up"].is_null());

    // A feed post leads back to the feed, which is in no section.
    let said = app
        .post(
            "/api/v1/feed-posts",
            &boss.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await
        .body;
    let said = page(
        resolve(
            &app,
            &boss.auth,
            &format!("/feed-posts/{}", said["object"]["id"].as_str().unwrap()),
        )
        .await,
    );
    let up = said["up"].as_array().unwrap();
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(up[0]["path"], "/feed");

    let bakers = app
        .post(
            "/api/v1/groups",
            &boss.auth,
            json!({ "display_name": "Bakers" }),
        )
        .await
        .body;
    let group = page(
        resolve(
            &app,
            &boss.auth,
            &format!("/groups/{}", bakers["id"].as_str().unwrap()),
        )
        .await,
    );
    // A person's page leads back to the people; an organization's, which has
    // no list of its own, to nowhere.
    let bakery = app
        .post(
            "/api/v1/profiles",
            &boss.auth,
            json!({ "kind": "organization", "display_name": "Bakery" }),
        )
        .await;
    assert_eq!(bakery.status, StatusCode::CREATED, "{}", bakery.body);
    for (path, back) in [
        (format!("/people/{}", boss.profile_id), Some("/people")),
        (
            format!("/organizations/{}", bakery.body["id"].as_str().unwrap()),
            None,
        ),
    ] {
        let theirs = page(resolve(&app, &boss.auth, &path).await);
        assert_eq!(theirs["up"][0]["path"].as_str(), back, "{path}");
    }

    // A group's page leads back to the groups.
    let up = group["up"].as_array().unwrap();
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(up[0]["path"], "/groups");

    // What was said in a group leads back to the group.
    let said = app
        .post(
            "/api/v1/feed-posts",
            &boss.auth,
            json!({ "body_html": "<p>Rolls</p>", "context_id": bakers["id"] }),
        )
        .await;
    assert_eq!(said.status, StatusCode::CREATED, "{}", said.body);
    let said = page(
        resolve(
            &app,
            &boss.auth,
            &format!(
                "/feed-posts/{}",
                said.body["object"]["id"].as_str().unwrap()
            ),
        )
        .await,
    );
    let up = said["up"].as_array().unwrap();
    assert_eq!(up.len(), 1, "{up:?}");
    assert_eq!(
        up[0]["path"],
        format!("/groups/{}", bakers["id"].as_str().unwrap())
    );
}

/// Changing a tab changes the list its page shows, not one an admin turned
/// off above it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tabs_change_skips_a_list_that_is_off(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    sqlx::query(
        "INSERT INTO page_blocks (id, page_id, cell, position, kind, params, url_overrides, enabled)
         SELECT 999999, page_id, cell, -1, kind, params, true, false FROM page_blocks b
         JOIN pages p ON p.id = b.page_id WHERE p.uri = '/discussions' AND b.kind = 'discussions.list'",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let changed = app
        .patch(
            "/api/v1/admin/layout/tabs",
            &boss.auth,
            json!({ "path": "/discussions", "params": { "sort": "recent" } }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let all = resolve(&app, &Auth::None, "/discussions").await.body;
    assert_eq!(
        block(&all, "discussions.list")["preset"],
        json!({ "sort": "recent" })
    );
}

/// A tab for everyone takes a flag as the address writes it, a word, and
/// its page's list keeps it as the flag it is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tab_keeps_a_flag_the_address_set(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let made = app
        .post(
            "/api/v1/admin/layout/tabs",
            &boss.auth,
            json!({ "path": "/photos", "name": "Best", "slug": "best", "params": { "featured": "true", "sort": "top" } }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    app.sync().await;
    let best = resolve(&app, &Auth::None, "/photos/best").await.body;
    assert_eq!(
        block(&best, "photos.list")["preset"],
        json!({ "featured": true, "sort": "top" })
    );
}

/// A member saves a view of a section's list (docs/list-navigation.md,
/// "Views"): only what that page's address sets, at most fifty, theirs
/// alone to list, rename and delete, and kept in the change stream named by
/// their profile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_save_their_own_views_of_a_list(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let saved = app
        .post(
            "/api/v1/me/saved-views",
            &ana.auth,
            json!({ "path": "/discussions/", "name": " My questions ", "params": { "filter": "partaken", "sort": "recent" } }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::CREATED, "{}", saved.body);
    assert_eq!(saved.body["path"], "/discussions");
    assert_eq!(saved.body["name"], "My questions");
    assert_eq!(
        saved.body["params"],
        json!({ "filter": "partaken", "sort": "recent" })
    );
    // Shown among the tabs its page shows, as the page is laid out now.
    assert_eq!(saved.body["submenu"], "discussions");
    let id = saved.body["id"].as_str().unwrap().to_owned();

    // A flag is kept as the address writes it, on another kind's list too.
    let best = app
        .post(
            "/api/v1/me/saved-views",
            &bob.auth,
            json!({ "path": "/posts", "name": "Best", "params": { "featured": "true", "period": "week" } }),
        )
        .await;
    assert_eq!(best.status, StatusCode::CREATED, "{}", best.body);
    assert_eq!(
        best.body["params"],
        json!({ "featured": "true", "period": "week" })
    );
    let best = format!(
        "/api/v1/me/saved-views/{}",
        best.body["id"].as_str().unwrap()
    );
    assert_eq!(
        app.delete(&best, &bob.auth).await.status,
        StatusCode::NO_CONTENT
    );

    // What the page's address doesn't set, a page with no such list, and odd values are refused.
    for (body, field) in [
        (
            json!({ "path": "/discussions", "name": "x", "params": { "author": "1" } }),
            "params",
        ),
        (
            json!({ "path": "/discussions", "name": "x", "params": { "q": "kayak" } }),
            "params",
        ),
        (
            json!({ "path": "/about", "name": "x", "params": {} }),
            "path",
        ),
        (
            json!({ "path": "/discussions", "name": "", "params": {} }),
            "name",
        ),
        (
            json!({ "path": "/discussions", "name": "x", "params": { "sort": "a b" } }),
            "params",
        ),
    ] {
        let refused = app.post("/api/v1/me/saved-views", &ana.auth, body).await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            refused.body
        );
        assert_eq!(
            refused.body["errors"][0]["field"], field,
            "{}",
            refused.body
        );
    }

    // Each member lists their own; guests have none to list or save.
    let mine = app.get("/api/v1/me/saved-views", &ana.auth).await.body;
    assert_eq!(mine["items"].as_array().unwrap().len(), 1, "{mine}");
    let theirs = app.get("/api/v1/me/saved-views", &bob.auth).await.body;
    assert_eq!(theirs["items"], json!([]));
    assert_eq!(
        app.get("/api/v1/me/saved-views", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.post(
            "/api/v1/me/saved-views",
            &Auth::None,
            json!({ "path": "/discussions", "name": "x" })
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );

    // Another member can neither change nor delete it.
    let path = format!("/api/v1/me/saved-views/{id}");
    assert_eq!(
        app.patch(&path, &bob.auth, json!({ "name": "Mine now" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.delete(&path, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );

    // Held in the change stream: a rename changes it, and another profile's id is gone.
    let held = app
        .post(
            "/api/v1/sync",
            &ana.auth,
            json!({ "holds": [{ "type": "saved_views", "id": ana.profile_id, "version": "0" }, { "type": "saved_views", "id": bob.profile_id, "version": "0" }] }),
        )
        .await
        .body;
    let changes = held["changes"].as_array().unwrap();
    let own = changes
        .iter()
        .find(|c| c["id"] == ana.profile_id.to_string())
        .unwrap_or_else(|| panic!("{held}"));
    assert_eq!(own["data"]["items"][0]["name"], "My questions", "{held}");
    let version = own["version"].as_str().unwrap().to_owned();
    let other = changes
        .iter()
        .find(|c| c["id"] == bob.profile_id.to_string())
        .unwrap_or_else(|| panic!("{held}"));
    assert!(
        other["data"].is_null(),
        "another profile's views are gone: {other}"
    );

    let renamed = app
        .patch(
            &path,
            &ana.auth,
            json!({ "name": "Took part", "params": { "filter": "partaken" } }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    assert_eq!(renamed.body["params"], json!({ "filter": "partaken" }));
    let again = app
        .post(
            "/api/v1/sync",
            &ana.auth,
            json!({ "holds": [{ "type": "saved_views", "id": ana.profile_id, "version": version }] }),
        )
        .await
        .body;
    assert_eq!(
        again["changes"][0]["data"]["items"][0]["name"], "Took part",
        "{again}"
    );

    // At most fifty a profile.
    for n in 1..50 {
        let made = app
            .post(
                "/api/v1/me/saved-views",
                &ana.auth,
                json!({ "path": "/discussions", "name": format!("View {n}"), "params": { "sort": "top" } }),
            )
            .await;
        assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    }
    let full = app
        .post(
            "/api/v1/me/saved-views",
            &ana.auth,
            json!({ "path": "/discussions", "name": "One more", "params": {} }),
        )
        .await;
    assert_eq!(full.status, StatusCode::CONFLICT);
    assert_eq!(full.body["code"], "saved_views_full");

    assert_eq!(
        app.delete(&path, &ana.auth).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.delete(&path, &ana.auth).await.status,
        StatusCode::NOT_FOUND
    );
}

/// Saving a view is `layout.save_views`, which members hold unless a site
/// takes it away: then the save is refused, and `/me` no longer lists it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn saving_a_view_needs_its_permission(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let me = app.get("/api/v1/me", &ana.auth).await.body;
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "layout.save_views"),
        "{me}"
    );
    sqlx::query(
        "INSERT INTO role_permissions (role, permission, allowed) VALUES ('member', 'layout.save_views', false)
         ON CONFLICT (role, permission) DO UPDATE SET allowed = false",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let refused = app
        .post(
            "/api/v1/me/saved-views",
            &ana.auth,
            json!({ "path": "/discussions", "name": "Mine", "params": {} }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(
        refused.body["code"], "permission_denied",
        "{}",
        refused.body
    );
    let me = app.get("/api/v1/me", &ana.auth).await.body;
    assert!(
        !me["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "layout.save_views"),
        "{me}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_make_change_and_take_away_a_sections_tabs(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let ana = app.member("ana").await;
    let tab = json!({
        "path": "/discussions/popular",
        "name": "Top this year",
        "slug": "top-this-year",
        "params": { "sort": "top", "period": "year", "filter": "", "category": "" },
    });

    // Guests, members and an admin who hasn't confirmed lately make none.
    assert_eq!(
        app.post("/api/v1/admin/layout/tabs", &Auth::None, tab.clone())
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.post("/api/v1/admin/layout/tabs", &ana.auth, tab.clone())
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let fresh = app.member("fresh").await;
    app.grant(&fresh, "admin").await;
    app.grant_studio(&fresh, "owner").await;
    let unconfirmed = app
        .post("/api/v1/admin/layout/tabs", &fresh.auth, tab.clone())
        .await;
    assert_eq!(
        unconfirmed.status,
        StatusCode::FORBIDDEN,
        "{}",
        unconfirmed.body
    );
    assert_eq!(unconfirmed.body["code"], "confirmation_required");

    // A member's own view, which no change to the section's tabs touches.
    let kept = app
        .post(
            "/api/v1/me/saved-views",
            &ana.auth,
            json!({ "path": "/discussions/popular", "name": "Week", "params": { "sort": "top", "period": "week" } }),
        )
        .await;
    assert_eq!(kept.status, StatusCode::CREATED, "{}", kept.body);

    let made = app
        .post("/api/v1/admin/layout/tabs", &boss.auth, tab.clone())
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["path"], "/discussions/top-this-year");
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'layout.tab_created' AND target = '/discussions/top-this-year'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);

    // Guests see the tab after the section's others, and its page shows the list as it was saved.
    let all = resolve(&app, &Auth::None, "/discussions").await.body;
    let tabs: Vec<&str> = all["header"]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["target"]["path"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(tabs.last(), Some(&"/discussions/top-this-year"), "{tabs:?}");
    let page = resolve(&app, &Auth::None, "/discussions/top-this-year")
        .await
        .body;
    let list = block(&page, "discussions.list");
    assert_eq!(
        list["preset"],
        json!({ "sort": "top", "period": "year" }),
        "{list}"
    );
    // Its page is called what the tab is.
    assert_eq!(page["title"], "Top this year");
    assert_eq!(page["title_key"], Value::Null);

    // A slug an item's id could be, what the address doesn't set, a page with no list, and a taken path are refused.
    for (body, status) in [
        (
            json!({ "path": "/discussions", "name": "x", "slug": "123", "params": {} }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "path": "/discussions", "name": "x", "slug": "mine", "params": { "author": "1" } }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "path": "/about", "name": "x", "slug": "mine", "params": {} }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            json!({ "path": "/discussions", "name": "x", "slug": "mine", "params": { "sort": "bogus" } }),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (tab.clone(), StatusCode::CONFLICT),
    ] {
        let refused = app
            .post("/api/v1/admin/layout/tabs", &boss.auth, body.clone())
            .await;
        assert_eq!(refused.status, status, "{body}: {}", refused.body);
    }

    // The first tab's view is the list's default: an admin sets its display, and renames it.
    assert_eq!(
        app.patch(
            "/api/v1/admin/layout/tabs",
            &ana.auth,
            json!({ "path": "/discussions", "name": "Mine" })
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let changed = app
        .patch(
            "/api/v1/admin/layout/tabs",
            &boss.auth,
            json!({ "path": "/discussions", "name": "Everything", "params": { "sort": "recent" } }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    let all = resolve(&app, &Auth::None, "/discussions").await.body;
    assert_eq!(
        block(&all, "discussions.list")["preset"],
        json!({ "sort": "recent" })
    );
    // Its words are the name alone: a client shows a key's words before the label. Its page is still the section's.
    assert_eq!(all["header"]["tabs"][0]["label"], "Everything");
    assert_eq!(all["header"]["tabs"][0]["label_key"], Value::Null);
    assert_eq!(all["title_key"], "page.discussions");
    // Another tab's page takes the name too.
    let renamed = app
        .patch(
            "/api/v1/admin/layout/tabs",
            &boss.auth,
            json!({ "path": "/discussions/popular", "name": "Hot" }),
        )
        .await;
    assert_eq!(renamed.status, StatusCode::OK, "{}", renamed.body);
    let hot = resolve(&app, &Auth::None, "/discussions/popular")
        .await
        .body;
    assert_eq!(hot["header"]["tabs"][1]["label"], "Hot");
    assert_eq!(hot["header"]["tabs"][1]["label_key"], Value::Null);
    assert_eq!(hot["title"], "Hot");
    assert_eq!(hot["title_key"], Value::Null);
    for body in [
        json!({ "path": "/discussions" }),
        json!({ "path": "/discussions", "params": { "sort": "bogus" } }),
    ] {
        let refused = app
            .patch("/api/v1/admin/layout/tabs", &boss.auth, body.clone())
            .await;
        assert_eq!(
            refused.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{body}: {}",
            refused.body
        );
    }
    // The first tab, where the section opens, stays.
    let first = app
        .delete("/api/v1/admin/layout/tabs?path=/discussions", &boss.auth)
        .await;
    assert_eq!(
        first.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        first.body
    );
    assert_eq!(first.body["errors"][0]["code"], "first_tab");

    // Taken away, the tab is gone from the row and its page still opens.
    assert_eq!(
        app.delete(
            "/api/v1/admin/layout/tabs?path=/discussions/top-this-year",
            &ana.auth
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    let removed = app
        .delete(
            "/api/v1/admin/layout/tabs?path=/discussions/top-this-year",
            &boss.auth,
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let all = resolve(&app, &Auth::None, "/discussions").await.body;
    assert!(
        !all["header"]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["target"]["path"] == "/discussions/top-this-year"),
        "{}",
        all["header"]["tabs"]
    );
    let others: Vec<&str> = block(&all, "discussions.list")["section_views"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["path"].as_str())
        .collect();
    assert!(
        !others.contains(&"/discussions/top-this-year"),
        "{others:?}"
    );
    assert_eq!(
        resolve(&app, &Auth::None, "/discussions/top-this-year")
            .await
            .status,
        StatusCode::OK
    );
    for (action, times) in [("layout.tab_changed", 2), ("layout.tab_removed", 1)] {
        let audited: i64 = sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action = $1")
            .bind(action)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(audited, times, "{action}");
    }
    // The member's view shows what it did, among the same tabs.
    let mine = app.get("/api/v1/me/saved-views", &ana.auth).await.body;
    assert_eq!(
        mine["items"][0]["params"],
        json!({ "sort": "top", "period": "week" }),
        "{mine}"
    );
    assert_eq!(mine["items"][0]["submenu"], "discussions");
    assert_eq!(
        app.delete(
            "/api/v1/admin/layout/tabs?path=/discussions/top-this-year",
            &boss.auth
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
}

/// The categories beside the discussions come as a padded card with no
/// title, on each of the section's own pages; the posts' keep theirs.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_discussions_categories_come_as_a_card_with_no_title(pool: PgPool) {
    let app = app(&pool).await;
    for uri in [
        "/discussions",
        "/discussions/popular",
        "/discussions/unanswered",
    ] {
        let page = resolve(&app, &Auth::None, uri).await;
        assert_eq!(
            block(&page.body, "discussions.categories")["design"]["frame"],
            json!({ "title": false, "bg": true, "padding": true }),
            "{uri}"
        );
    }
    let posts = resolve(&app, &Auth::None, "/posts").await;
    assert!(block(&posts.body, "posts.categories")["design"]["frame"].is_null());
}

/// An upgrade gives that frame to every tab of the section, an admin's own
/// too, and leaves a block whose look or title somebody chose as it was.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_categories_frame_leaves_what_admins_chose(pool: PgPool) {
    const MIGRATION: &str =
        include_str!("../../../migrations/20261224000127_layout_discussions_categories_frame.sql");
    sqlx::raw_sql(
        r#"
        INSERT INTO pages (id, uri, layout, title, section)
        VALUES (900001, '/discussions/this-week', 'sidebar_left', 'This week', 'discussions'),
               (900002, '/discussions/named', 'sidebar_left', 'Named', 'discussions'),
               (900003, '/elsewhere', 'sidebar_left', 'Elsewhere', NULL);
        INSERT INTO page_blocks (id, page_id, cell, position, kind, title, title_key, design)
        VALUES (900001, 900001, 'side', 0, 'discussions.categories', '', 'block.categories', '{}'),
               (900002, 900002, 'side', 0, 'discussions.categories', 'Topics', NULL, '{}'),
               (900003, 900003, 'side', 0, 'discussions.categories', '', 'block.categories', '{}');
        UPDATE page_blocks SET design = '{"frame": null, "more_path": null}' WHERE id = 9;
        UPDATE page_blocks SET design = '{"frame": null, "bg_hidden_on": ["desktop"]}' WHERE id = 340;
        UPDATE page_blocks SET design = '{"frame": {"title": true, "bg": false, "padding": true}}' WHERE id = 342;
        "#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::raw_sql(MIGRATION).execute(&pool).await.unwrap();
    let designs: Vec<(i64, Value)> = sqlx::query_as(
        "SELECT id, design->'frame' FROM page_blocks
         WHERE kind = 'discussions.categories' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap()
    .into_iter()
    .map(|(id, frame): (i64, Option<Value>)| (id, frame.unwrap_or(Value::Null)))
    .collect();
    let card = json!({ "title": false, "bg": true, "padding": true });
    assert_eq!(
        designs,
        [
            (9, card.clone()),
            (340, Value::Null),
            (342, json!({ "title": true, "bg": false, "padding": true })),
            (900001, card),
            (900002, Value::Null),
            (900003, Value::Null),
        ]
    );
}

/// A page's or a section's cover is let go when another takes its place or
/// it is taken off, unless something else still shows it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_replaced_cover_goes_unless_something_shows_it(pool: PgPool) {
    let app = app(&pool).await;
    let boss = admin(&app).await;
    let mut cover = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(48, 16, image::Rgb([30, 60, 90]))
        .write_to(&mut cover, image::ImageFormat::Png)
        .unwrap();
    let cover = cover.into_inner();
    let upload = async || {
        let reply = app.upload(&boss.auth, "cover.png", &cover).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        reply.body["id"].as_str().unwrap().to_owned()
    };
    let expires = async |media: &str| -> bool {
        sqlx::query_scalar("SELECT expires_at IS NOT NULL FROM media WHERE id = $1")
            .bind(media.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let section = async |cover: Option<&str>| {
        let saved = app
            .put(
                "/api/v1/admin/layout/sections/harbour",
                &boss.auth,
                json!({ "title": "Harbour", "cover_media_id": cover }),
            )
            .await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    };
    let page = |cover: Option<&str>| {
        json!({
            "uri": "/harbour", "layout": "single", "title": "Harbour",
            "cover_media_id": cover, "blocks": [],
        })
    };
    let (first, second, face) = (upload().await, upload().await, upload().await);
    let made = app
        .post("/api/v1/admin/layout/pages", &boss.auth, page(Some(&first)))
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let uri = format!(
        "/api/v1/admin/layout/pages/{}",
        made.body["id"].as_str().unwrap()
    );
    let save = async |cover: Option<&str>| {
        let saved = app.put(&uri, &boss.auth, page(cover)).await;
        assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    };
    section(Some(&first)).await;
    assert!(!expires(&first).await, "a cover is kept");

    save(Some(&second)).await;
    assert!(!expires(&first).await, "the section shows it");
    section(Some(&second)).await;
    assert!(expires(&first).await, "nothing shows it");
    save(None).await;
    assert!(!expires(&second).await, "the section shows it");
    section(None).await;
    assert!(expires(&second).await, "nothing shows it");

    // A profile's picture stays the profile's.
    let set = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", boss.profile_id),
            &boss.auth,
            json!({ "media_id": face }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    save(Some(&face)).await;
    save(None).await;
    assert!(!expires(&face).await, "a profile shows it");
}
