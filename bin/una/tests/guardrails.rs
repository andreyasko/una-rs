//! Guardrails for what keeps una-rs fast as modules are added (AGENTS.md,
//! "Performance rules"):
//!
//! - Every paginated route costs a fixed number of queries: a page of 3
//!   items makes as many as a page of 1, and no more than its budget, both
//!   with the caches on (as servers run) and off (what a cold server or a
//!   cache miss costs). A new list route fails here until it has an entry
//!   in [`BUDGETS`] and seeded data.
//! - Every card source that's kept in memory and in prebuilt documents has
//!   the triggers that keep those copies current.
//!
//! And for what the API promises its clients (docs/api-versioning.md): a
//! deprecated operation says when it was deprecated and when it stops
//! working, with at least six months between them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::collections::BTreeSet;
use std::io::Cursor;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_kernel::Registry;
use una_testkit::{Auth, Member, TestApp};

/// Who requests a route.
#[derive(Debug, Clone, Copy)]
enum As {
    Guest,
    /// A member with content, friends, groups, invites and agent chats.
    Ana,
    /// A member who reacted to, commented on and saved ana's posts.
    Bob,
    /// An admin.
    Boss,
}

/// A paginated route's query budget: at most `warm` queries per page with
/// the caches on and `cold` with them off, whatever the page size. They
/// are what the route costs today in the seeded world; lower them when a
/// route gets cheaper, and justify raising one in review.
struct Budget {
    operation: &'static str,
    viewer: As,
    path: fn(&World) -> String,
    warm: i64,
    cold: i64,
}

const BUDGETS: &[Budget] = &[
    Budget {
        operation: "listAccounts",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/accounts".into(),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listAgentRuns",
        viewer: As::Boss,
        path: |w| format!("/api/v1/admin/agents/{}/runs", w.agent),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listAudit",
        viewer: As::Boss,
        path: |_| "/api/v1/admin/audit".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listMyAgentThreads",
        viewer: As::Ana,
        path: |w| format!("/api/v1/agents/{}/threads", w.agent),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listAlbums",
        viewer: As::Guest,
        path: |_| "/api/v1/albums".into(),
        warm: 4,
        cold: 7,
    },
    Budget {
        operation: "listAlbumItems",
        viewer: As::Guest,
        path: |w| format!("/api/v1/albums/{}/items", w.album),
        warm: 3,
        cold: 6,
    },
    Budget {
        operation: "listReplies",
        viewer: As::Guest,
        path: |w| format!("/api/v1/comments/{}/replies", w.comment),
        warm: 4,
        cold: 5,
    },
    Budget {
        operation: "listComments",
        viewer: As::Guest,
        path: |w| format!("/api/v1/content/{}/comments", w.post),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listReactions",
        viewer: As::Guest,
        path: |w| format!("/api/v1/content/{}/reactions", w.post),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listConversations",
        viewer: As::Ana,
        path: |_| "/api/v1/conversations".into(),
        // The page with each viewer's row and unread count, then the members shown.
        warm: 2,
        cold: 4,
    },
    Budget {
        operation: "listDiscussions",
        viewer: As::Guest,
        path: |_| "/api/v1/discussions".into(),
        warm: 5,
        cold: 7,
    },
    Budget {
        operation: "listEvents",
        viewer: As::Guest,
        path: |_| "/api/v1/events".into(),
        warm: 2,
        cold: 4,
    },
    Budget {
        operation: "listEventAttendees",
        viewer: As::Guest,
        path: |w| format!("/api/v1/events/{}/attendees", w.event),
        // The event's visibility, then the page; attendees' profiles are kept in memory.
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "forYouFeed",
        viewer: As::Ana,
        path: |_| "/api/v1/feeds/for-you".into(),
        warm: 4,
        cold: 9,
    },
    Budget {
        operation: "homeFeed",
        viewer: As::Ana,
        path: |_| "/api/v1/feeds/home".into(),
        warm: 3,
        cold: 8,
    },
    Budget {
        operation: "hotFeed",
        viewer: As::Guest,
        path: |_| "/api/v1/feeds/hot".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "publicFeed",
        viewer: As::Guest,
        path: |_| "/api/v1/feeds/public".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listFiles",
        viewer: As::Guest,
        path: |_| "/api/v1/files".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listGroups",
        viewer: As::Guest,
        path: |_| "/api/v1/groups".into(),
        warm: 2,
        cold: 2,
    },
    Budget {
        operation: "listPeople",
        viewer: As::Guest,
        path: |_| "/api/v1/people".into(),
        warm: 1,
        cold: 1,
    },
    Budget {
        operation: "listGroupContent",
        viewer: As::Guest,
        path: |w| format!("/api/v1/groups/{}/content", w.group),
        warm: 2,
        cold: 2,
    },
    Budget {
        operation: "listGroupMembers",
        viewer: As::Guest,
        path: |w| format!("/api/v1/groups/{}/members", w.group),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listMyInvites",
        viewer: As::Ana,
        path: |_| "/api/v1/invites".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listInviteRequests",
        viewer: As::Boss,
        path: |_| "/api/v1/invites/requests".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listFavorites",
        viewer: As::Bob,
        path: |_| "/api/v1/me/favorites".into(),
        warm: 1,
        cold: 4,
    },
    Budget {
        operation: "listFriendRequests",
        viewer: As::Ana,
        path: |_| "/api/v1/me/friend-requests".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listMyPosts",
        viewer: As::Ana,
        path: |_| "/api/v1/me/posts?state=published".into(),
        warm: 6,
        cold: 12,
    },
    Budget {
        operation: "listPendingContent",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/pending".into(),
        warm: 1,
        cold: 4,
    },
    Budget {
        operation: "listOpenReports",
        viewer: As::Boss,
        path: |_| "/api/v1/moderation/reports".into(),
        warm: 1,
        cold: 2,
    },
    Budget {
        operation: "listMessages",
        viewer: As::Ana,
        path: |w| format!("/api/v1/conversations/{}/messages", w.conversation),
        // Membership, the page with replies and upload ids, then the uploads.
        warm: 3,
        cold: 5,
    },
    Budget {
        operation: "listNotifications",
        viewer: As::Ana,
        path: |_| "/api/v1/notifications".into(),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listPhotos",
        viewer: As::Guest,
        path: |_| "/api/v1/photos".into(),
        warm: 2,
        cold: 5,
    },
    Budget {
        operation: "listPosts",
        viewer: As::Guest,
        path: |_| "/api/v1/posts".into(),
        warm: 4,
        cold: 7,
    },
    Budget {
        operation: "listFollowers",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/followers", w.ana_profile),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listFollowing",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/following", w.ana_profile),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "listFriends",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/friends", w.ana_profile),
        warm: 2,
        cold: 3,
    },
    Budget {
        operation: "profileTimeline",
        viewer: As::Guest,
        path: |w| format!("/api/v1/profiles/{}/timeline", w.ana_profile),
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "searchContent",
        viewer: As::Guest,
        path: |_| "/api/v1/search/content?q=rust".into(),
        // Hits carry cards (one query per kind) and authors, both kept in memory.
        warm: 1,
        cold: 3,
    },
    Budget {
        operation: "listTagged",
        viewer: As::Guest,
        path: |_| "/api/v1/tags/rust/content".into(),
        warm: 1,
        cold: 1,
    },
    Budget {
        operation: "listVideos",
        viewer: As::Guest,
        path: |_| "/api/v1/videos".into(),
        warm: 2,
        cold: 5,
    },
];

/// Ids the routes need, from [`seed`].
struct World {
    ana: Member,
    bob: Member,
    boss: Member,
    ana_profile: Id,
    post: String,
    comment: String,
    group: String,
    album: String,
    event: String,
    agent: String,
    conversation: String,
}

impl World {
    fn auth(&self, viewer: As) -> Auth {
        match viewer {
            As::Guest => Auth::None,
            As::Ana => self.ana.auth.clone(),
            As::Bob => self.bob.auth.clone(),
            As::Boss => self.boss.auth.clone(),
        }
    }
}

/// The operation ids of every GET route answering a `Page<T>`.
fn paginated_operations() -> BTreeSet<String> {
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let doc = serde_json::to_value(doc).unwrap();
    let mut found = BTreeSet::new();
    for (_, item) in doc["paths"].as_object().unwrap() {
        let Some(get) = item.get("get") else { continue };
        let schema = &get["responses"]["200"]["content"]["application/json"]["schema"]["$ref"];
        if schema
            .as_str()
            .is_some_and(|s| s.starts_with("#/components/schemas/Page_"))
        {
            found.insert(get["operationId"].as_str().unwrap().to_owned());
        }
    }
    found
}

#[test]
fn every_list_route_has_a_budget() {
    let routes = paginated_operations();
    let budgeted: BTreeSet<String> = BUDGETS.iter().map(|b| b.operation.to_owned()).collect();
    let missing: Vec<_> = routes.difference(&budgeted).collect();
    let stale: Vec<_> = budgeted.difference(&routes).collect();
    assert!(
        missing.is_empty(),
        "list routes without a query budget: {missing:?}. Add each to BUDGETS in \
         bin/una/tests/guardrails.rs, with data in `seed` so its page has at least 3 items."
    );
    assert!(
        stale.is_empty(),
        "BUDGETS names routes that no longer exist: {stale:?}"
    );
}

/// GET routes that answer a bare array, each with what bounds it. A list
/// that grows with a site's people or content is a `Page<T>` with a cursor
/// and a query budget instead; an array is for a set the site's setup
/// fixes, or one capped where its handler reads it.
const SHORT_LISTS: &[(&str, &str)] = &[
    ("getMyDashboard", "a tile per enabled module"),
    ("listAgentProviders", "set up by admins"),
    ("listAgentTools", "compiled in"),
    ("listAgents", "set up by admins"),
    ("listBlockTypes", "compiled in"),
    ("listChatAgents", "set up by admins; at most 100"),
    ("listDiscussionCategories", "set up by admins"),
    ("listDiscussionParticipants", "the 20 most active"),
    ("listForms", "compiled in"),
    ("listMenus", "set up by admins"),
    ("listModules", "compiled in"),
    ("listMyGroups", "capped at 500; to become a page"),
    ("listPages", "set up by admins"),
    ("listPermissions", "compiled in"),
    ("listPostCategories", "set up by admins"),
    ("listPostRevisions", "capped at 200; to become a page"),
    ("listReactionKinds", "a setting"),
    ("listRoles", "set up by admins"),
    ("listSessions", "one account's devices"),
    ("listSettings", "compiled in"),
    ("searchProfiles", "suggestions; `limit` caps it"),
];

/// Every notification kind and sync type a module declares is a member of
/// the documented union, so generated clients have a type for each, and
/// every type a sync source sends is declared.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn declared_payloads_are_documented(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let state = app.state();
    for (base, declared) in [
        ("Notification", state.notifications()),
        ("Change", state.sync_types()),
    ] {
        assert!(!declared.is_empty(), "{base}: nothing declared");
        let schema = &doc["components"]["schemas"][base];
        let mapping = schema["discriminator"]["mapping"].as_object().unwrap();
        let documented: BTreeSet<&str> = mapping.keys().map(String::as_str).collect();
        let declared: BTreeSet<&str> = declared.iter().map(|s| s.kind).collect();
        assert_eq!(documented, declared, "{base}");
        assert_eq!(schema["oneOf"].as_array().unwrap().len(), declared.len());
        for (kind, member) in mapping {
            let name = member.as_str().unwrap().rsplit('/').next().unwrap();
            let member = &doc["components"]["schemas"][name];
            assert!(member["properties"]["data"].is_object(), "{kind}: {name}");
        }
    }
    let sent: BTreeSet<&str> = state
        .ext::<una_realtime::SyncSources>()
        .sends()
        .into_iter()
        .collect();
    let declared: BTreeSet<&str> = state.sync_types().iter().map(|s| s.kind).collect();
    assert_eq!(sent, declared, "sync types sent and declared differ");
}

#[test]
fn every_bare_array_route_is_a_known_short_list() {
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let doc = serde_json::to_value(doc).unwrap();
    let mut arrays = BTreeSet::new();
    for (_, item) in doc["paths"].as_object().unwrap() {
        let Some(get) = item.get("get") else { continue };
        let schema = &get["responses"]["200"]["content"]["application/json"]["schema"];
        if schema["type"] == "array" {
            arrays.insert(get["operationId"].as_str().unwrap().to_owned());
        }
    }
    let known: BTreeSet<String> = SHORT_LISTS.iter().map(|(op, _)| (*op).to_owned()).collect();
    let unknown: Vec<_> = arrays.difference(&known).collect();
    let stale: Vec<_> = known.difference(&arrays).collect();
    assert!(
        unknown.is_empty(),
        "routes answering a bare array: {unknown:?}. A list that can grow takes `PageRequest` and \
         answers `Page<T>`; a short fixed one goes in SHORT_LISTS in bin/una/tests/guardrails.rs \
         with what bounds it."
    );
    assert!(
        stale.is_empty(),
        "SHORT_LISTS names routes that no longer answer an array: {stale:?}"
    );
}

fn jpeg(shade: u8) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(16, 12, image::Rgb([shade, 100, 50]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

fn pdf(n: u8) -> Vec<u8> {
    format!("%PDF-1.4\n% file {n}\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n")
        .into_bytes()
}

async fn ok(app: &TestApp, reply: una_testkit::Reply, what: &str) -> Value {
    let _ = app;
    assert!(
        reply.status.is_success(),
        "{what}: {} {}",
        reply.status,
        reply.body
    );
    reply.body
}

async fn upload(app: &TestApp, who: &Member, name: &str, bytes: &[u8]) -> String {
    let reply = app.upload(&who.auth, name, bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

/// A world in which every list route has at least 3 items for its viewer.
async fn seed(app: &TestApp, pool: &PgPool) -> World {
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::AdminSettings {
                require_two_factor: false,
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let cyd = app.member("cyd").await;
    let dan = app.member("dan").await;
    let eve = app.member("eve").await;
    let fay = app.member("fay").await;
    let gus = app.member("gus").await;
    app.grant(&boss, "admin").await;
    app.confirm(&boss).await;

    // Friends, followers and following; friend requests left open.
    for x in [&bob, &cyd, &dan] {
        let path = |m: &Member| format!("/api/v1/profiles/{}/friend", m.profile_id);
        ok(
            app,
            app.post(&path(x), &ana.auth, json!({})).await,
            "friend request",
        )
        .await;
        ok(
            app,
            app.post(&path(&ana), &x.auth, json!({})).await,
            "accept",
        )
        .await;
    }
    for x in [&eve, &fay, &gus] {
        let path = format!("/api/v1/profiles/{}/friend", ana.profile_id);
        ok(
            app,
            app.post(&path, &x.auth, json!({})).await,
            "friend request",
        )
        .await;
    }

    // Posts, also found by search and by tag.
    let mut posts = Vec::new();
    for n in 1..=3 {
        let body = json!({ "title": format!("Rust tip {n}"), "body_html": format!("<p>Tip number {n} about #rust</p>") });
        posts.push(id(&ok(
            app,
            app.post("/api/v1/posts", &ana.auth, body).await,
            "post",
        )
        .await));
    }
    for n in 1..=3 {
        let body = json!({ "title": format!("Question {n}"), "body_html": format!("<p>About question {n}</p>") });
        ok(
            app,
            app.post("/api/v1/discussions", &ana.auth, body).await,
            "discussion",
        )
        .await;
    }
    let mut groups = Vec::new();
    for name in ["Club A", "Club B", "Club C"] {
        groups.push(id(&ok(
            app,
            app.post("/api/v1/groups", &ana.auth, json!({ "display_name": name }))
                .await,
            "group",
        )
        .await));
    }
    for x in [&bob, &cyd] {
        ok(
            app,
            app.post(
                &format!("/api/v1/groups/{}/membership", groups[0]),
                &x.auth,
                json!({}),
            )
            .await,
            "join",
        )
        .await;
    }
    for n in 1..=3 {
        let body = json!({ "title": format!("Club post {n}"), "body_html": format!("<p>Club news {n}</p>"), "context_id": groups[0] });
        ok(
            app,
            app.post("/api/v1/posts", &ana.auth, body).await,
            "group post",
        )
        .await;
    }
    for _ in 0..3 {
        ok(
            app,
            app.post("/api/v1/invites", &ana.auth, json!({})).await,
            "invite",
        )
        .await;
    }

    // Photos, files, videos and albums.
    let mut photos = Vec::new();
    for n in 0..3 {
        photos.push(upload(app, &ana, &format!("photo{n}.jpg"), &jpeg(10 + n)).await);
    }
    ok(
        app,
        app.post("/api/v1/photos", &ana.auth, json!({ "media_ids": photos }))
            .await,
        "photos",
    )
    .await;
    let mut files = Vec::new();
    for n in 0..3 {
        files.push(upload(app, &ana, &format!("doc{n}.pdf"), &pdf(n)).await);
    }
    ok(
        app,
        app.post("/api/v1/files", &ana.auth, json!({ "media_ids": files }))
            .await,
        "files",
    )
    .await;
    for n in 1..=3 {
        let body = json!({ "embed_url": format!("https://video.example.com/watch?v={n}"), "title": format!("Talk {n}") });
        ok(
            app,
            app.post("/api/v1/videos", &ana.auth, body).await,
            "video",
        )
        .await;
    }
    let mut shots = Vec::new();
    for n in 0..5 {
        shots.push(upload(app, &ana, &format!("shot{n}.jpg"), &jpeg(100 + n)).await);
    }
    let album = id(&ok(
        app,
        app.post(
            "/api/v1/albums",
            &ana.auth,
            json!({ "title": "Trip", "media_ids": &shots[..3] }),
        )
        .await,
        "album",
    )
    .await);
    for (title, shot) in [("Family", &shots[3]), ("Pets", &shots[4])] {
        ok(
            app,
            app.post(
                "/api/v1/albums",
                &ana.auth,
                json!({ "title": title, "media_ids": [shot] }),
            )
            .await,
            "album",
        )
        .await;
    }

    // Events, and who's going to the first.
    let mut events = Vec::new();
    for n in 1..=3 {
        let body = json!({
            "title": format!("Meetup {n}"),
            "starts_at": format!("2099-01-0{n}T18:00:00Z"),
            "timezone": "Europe/Berlin",
            "location": format!("Room {n}"),
        });
        events.push(id(&ok(
            app,
            app.post("/api/v1/events", &ana.auth, body).await,
            "event",
        )
        .await));
    }
    for (x, status) in [(&bob, "going"), (&cyd, "maybe"), (&dan, "going")] {
        ok(
            app,
            app.put(
                &format!("/api/v1/events/{}/rsvp", events[0]),
                &x.auth,
                json!({ "status": status }),
            )
            .await,
            "rsvp",
        )
        .await;
    }

    // Reactions, comments, replies, favorites and reports.
    for x in [&bob, &cyd] {
        for p in &posts {
            ok(
                app,
                app.put(
                    &format!("/api/v1/content/{p}/reaction"),
                    &x.auth,
                    json!({ "kind": "like" }),
                )
                .await,
                "react",
            )
            .await;
        }
    }
    ok(
        app,
        app.put(
            &format!("/api/v1/content/{}/reaction", posts[0]),
            &dan.auth,
            json!({ "kind": "like" }),
        )
        .await,
        "react",
    )
    .await;
    let mut comment = String::new();
    for (n, x) in [&bob, &cyd, &dan].into_iter().enumerate() {
        let body = ok(
            app,
            app.post(
                &format!("/api/v1/content/{}/comments", posts[0]),
                &x.auth,
                json!({ "body": format!("Comment {n}") }),
            )
            .await,
            "comment",
        )
        .await;
        if comment.is_empty() {
            comment = id(&body);
        }
    }
    for (n, x) in [&ana, &cyd, &dan].into_iter().enumerate() {
        let body = json!({ "body": format!("Reply {n}"), "parent_id": comment });
        ok(
            app,
            app.post(
                &format!("/api/v1/content/{}/comments", posts[0]),
                &x.auth,
                body,
            )
            .await,
            "reply",
        )
        .await;
    }
    for p in &posts {
        ok(
            app,
            app.put(
                &format!("/api/v1/content/{p}/favorite"),
                &bob.auth,
                json!({}),
            )
            .await,
            "favorite",
        )
        .await;
        ok(
            app,
            app.post(
                &format!("/api/v1/content/{p}/report"),
                &eve.auth,
                json!({ "reason": "spam" }),
            )
            .await,
            "report",
        )
        .await;
    }

    // An agent with three of ana's chats; running one needs a model, so
    // the threads and runs are written directly.
    let provider = ok(app, app.post("/api/v1/admin/agents/providers", &boss.auth, json!({
        "name": "Claude", "kind": "anthropic", "base_url": "http://127.0.0.1:9", "model": "claude-opus-5-5",
    })).await, "provider").await;
    let agent = id(&ok(
        app,
        app.post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({
                "name": "Helper", "provider_id": provider["id"], "active": true,
            }),
        )
        .await,
        "agent",
    )
    .await);
    let agent_id: i64 = agent.parse().unwrap();
    for n in 0..3 {
        let thread = app.state().new_id().unwrap().get();
        sqlx::query("INSERT INTO agent_threads (id, agent_id, account_id, title, turns) VALUES ($1, $2, $3, $4, 1)")
            .bind(thread)
            .bind(agent_id)
            .bind(ana.account_id.get())
            .bind(format!("Chat {n}"))
            .execute(pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO agent_runs (id, agent_id, trigger, thread_id, status, input, output, finished_at)
             VALUES ($1, $2, 'chat', $3, 'done', 'hi', 'hello', now())",
        )
        .bind(app.state().new_id().unwrap().get())
        .bind(agent_id)
        .bind(thread)
        .execute(pool)
        .await
        .unwrap();
    }

    // Posts waiting for moderation.
    ok(
        app,
        app.put(
            "/api/v1/admin/settings/posts",
            &boss.auth,
            json!({ "moderate_new_posts": true }),
        )
        .await,
        "moderate posts",
    )
    .await;
    for n in 1..=3 {
        let body =
            json!({ "title": format!("Review {n}"), "body_html": format!("<p>Waiting {n}</p>") });
        ok(
            app,
            app.post("/api/v1/posts", &ana.auth, body).await,
            "pending post",
        )
        .await;
    }
    ok(
        app,
        app.put(
            "/api/v1/admin/settings/posts",
            &boss.auth,
            json!({ "moderate_new_posts": false }),
        )
        .await,
        "moderate posts",
    )
    .await;

    // Requests to join, which open while joining is invite-only.
    ok(
        app,
        app.put(
            "/api/v1/admin/settings/invites",
            &boss.auth,
            json!({ "invite_only": true }),
        )
        .await,
        "invite only",
    )
    .await;
    for n in 1..=3 {
        let body = json!({ "name": format!("Req {n}"), "email": format!("req{n}@example.org"), "note": "hi" });
        ok(
            app,
            app.post("/api/v1/invites/requests", &Auth::None, body)
                .await,
            "invite request",
        )
        .await;
    }

    // Conversations, a direct one with replies and an upload, and groups.
    let direct = id(&ok(
        app,
        app.post(
            "/api/v1/conversations",
            &ana.auth,
            json!({ "member_ids": [bob.profile_id], "text": "Hi Bob" }),
        )
        .await,
        "conversation",
    )
    .await);
    let mut said = Vec::new();
    for (n, x) in [&bob, &ana, &bob].into_iter().enumerate() {
        let photo = upload(app, x, &format!("chat{n}.jpg"), &jpeg(200 + n as u8)).await;
        let mut body = json!({ "text": format!("Message {n}"), "media_ids": [photo] });
        if let Some(previous) = said.last() {
            body["reply_to_id"] = json!(previous);
        }
        said.push(id(&ok(
            app,
            app.post(
                &format!("/api/v1/conversations/{direct}/messages"),
                &x.auth,
                body,
            )
            .await,
            "message",
        )
        .await));
    }
    for (title, members) in [("Crew", [&bob, &cyd]), ("Family", [&dan, &eve])] {
        let members: Vec<Id> = members.iter().map(|m| m.profile_id).collect();
        ok(
            app,
            app.post(
                "/api/v1/conversations",
                &ana.auth,
                json!({ "member_ids": members, "title": title, "text": "Welcome" }),
            )
            .await,
            "group conversation",
        )
        .await;
    }

    app.kernel.run_pending().await.unwrap();
    una_kernel::Job::run(una_timeline::RankHot, app.state().clone())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();

    World {
        ana_profile: ana.profile_id,
        ana,
        bob,
        boss,
        post: posts[0].clone(),
        comment,
        group: groups[0].clone(),
        album,
        event: events[0].clone(),
        agent,
        conversation: direct,
    }
}

fn with_limit(path: &str, limit: u32) -> String {
    let join = if path.contains('?') { '&' } else { '?' };
    format!("{path}{join}limit={limit}")
}

/// Checks every budget with the caches as `config` leaves them. `warm`
/// picks which budget applies.
async fn check_budgets(app: &TestApp, pool: &PgPool, warm: bool) {
    let world = seed(app, pool).await;
    let mut failures = Vec::new();
    let mut report = Vec::new();
    for budget in BUDGETS {
        let path = (budget.path)(&world);
        let auth = world.auth(budget.viewer);
        let mut counts = Vec::new();
        let mut last = Vec::new();
        for limit in [1, 3] {
            let url = with_limit(&path, limit);
            // Once to warm what a server would have warm, then counted.
            let first = app.get(&url, &auth).await;
            assert_eq!(
                first.status,
                StatusCode::OK,
                "{} {url}: {}",
                budget.operation,
                first.body
            );
            let (reply, statements) = app.statements(|| app.get(&url, &auth)).await;
            let queries: i64 = statements.iter().map(|(_, calls)| calls).sum();
            let items = reply.body["items"].as_array().map_or(0, Vec::len);
            counts.push((limit, items, queries));
            last = statements;
        }
        let allowed = if warm { budget.warm } else { budget.cold };
        let [(_, one, q1), (_, three, q3)] = [counts[0], counts[1]];
        report.push(format!(
            "{:<20} 1 item: {q1:>2}   {three} items: {q3:>2}   budget {allowed}",
            budget.operation
        ));
        if one < 1 || three < 2 {
            failures.push(format!(
                "{}: seed more data (pages had {one} and {three} items)",
                budget.operation
            ));
        }
        if q3 > q1 {
            failures.push(format!(
                "{}: a page of {three} items made {q3} queries and a page of 1 made {q1}; load related rows once per page, not per item",
                budget.operation
            ));
        }
        if q3 > allowed || q3 > q1 {
            let listed: Vec<String> = last
                .iter()
                .map(|(query, calls)| {
                    format!(
                        "    {calls} × {}",
                        query.split_whitespace().collect::<Vec<_>>().join(" ")
                    )
                })
                .collect();
            failures.push(format!(
                "{}: {q3} queries a page, budget {allowed}. The page of {three} ran:\n{}",
                budget.operation,
                listed.join("\n")
            ));
        }
    }
    eprintln!(
        "queries per page (caches {}):\n{}",
        if warm { "on" } else { "off" },
        report.join("\n")
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A test app's node id is fixed in code. One that claimed it would run a
/// keeper that writes to the database every two seconds, and a statement
/// of its could land inside a count below.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn test_apps_write_no_node_claim(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    assert!(app.state().new_id().is_ok());
    let touched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM node_claims WHERE holder IS NOT NULL OR round <> 0",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(touched, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn list_routes_cost_a_fixed_number_of_queries_with_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    check_budgets(&app, &pool, true).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn list_routes_cost_a_fixed_number_of_queries_without_caches(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |config| {
        config.cache.sessions_seconds = 0;
        config.cache.items_seconds = 0;
    })
    .await;
    check_budgets(&app, &pool, false).await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn kept_cards_have_the_triggers_that_keep_them_current(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let sources = app.state().ext::<una_content::Cards>().installed();
    assert!(!sources.is_empty());
    let mut failures = Vec::new();
    for source in sources.iter().filter(|s| s.cacheable) {
        let triggers: Vec<String> = sqlx::query_scalar(
            "SELECT pg_get_triggerdef(t.oid) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
             WHERE c.relname = $1 AND NOT t.tgisinternal",
        )
        .bind(source.table)
        .fetch_all(&pool)
        .await
        .unwrap();
        for event in ["UPDATE", "DELETE"] {
            for function in [
                "una_rows_changed('content.cards', 'id')",
                "content_docs_rows_changed('id')",
            ] {
                let found = triggers.iter().any(|t| {
                    t.contains(&format!("AFTER {event} ON public.{}", source.table))
                        && t.contains("FOR EACH STATEMENT")
                        && t.contains(function)
                });
                if !found {
                    failures.push(format!(
                        "kind `{}`: table `{}` needs a statement trigger AFTER {event} running {function}",
                        source.kind, source.table
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Foreign keys that may go without an index, each with its reason.
const UNINDEXED_FOREIGN_KEYS: &[(&str, &str)] = &[
    // A handful of rows.
    ("menu_items.parent_id", "menus are small"),
    ("pages.submenu", "pages are few"),
    ("site_images.media_id", "one row per branding slot"),
    ("agents.profile_id", "agents are few"),
    ("agents.provider_id", "agents are few"),
    // Set only on direct conversations, which `conversations_direct` leads with.
    (
        "conversations.direct_low",
        "covered by conversations_direct",
    ),
];

/// Deleting a row checks every foreign key that points at it, and without
/// an index leading on the referencing column that check reads the whole
/// referencing table. Accounts are closed, never deleted, so keys to them
/// are exempt.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn foreign_keys_to_deleted_rows_are_indexed(pool: PgPool) {
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT c.conrelid::regclass::text || '.' || a.attname
         FROM pg_constraint c
         JOIN pg_class t ON t.oid = c.conrelid
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
         WHERE c.contype = 'f' AND array_length(c.conkey, 1) = 1
           AND t.relnamespace = 'public'::regnamespace AND NOT t.relispartition
           AND c.confrelid <> 'accounts'::regclass
           AND NOT EXISTS (
               SELECT 1 FROM pg_index i
               WHERE i.indrelid = c.conrelid AND i.indkey[0] = c.conkey[1]
                 AND (i.indpred IS NULL
                      OR pg_get_expr(i.indpred, i.indrelid) = '(' || a.attname || ' IS NOT NULL)'))
         ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let missing: Vec<String> = missing
        .into_iter()
        .filter(|key| !UNINDEXED_FOREIGN_KEYS.iter().any(|(k, _)| k == key))
        .collect();
    assert!(
        missing.is_empty(),
        "these foreign keys need an index leading on their column (full, or `WHERE <column> IS NOT NULL`), \
         or an entry in UNINDEXED_FOREIGN_KEYS saying why not:\n{}",
        missing.join("\n")
    );
}

/// Discovery states the limits the socket enforces, from the same constants,
/// and the ping interval the server is configured with.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_states_the_realtime_limits(pool: PgPool) {
    // Not the default, so the answer can't be the constant by accident.
    let app = TestApp::with_modules(&pool, modules::all(), |config| {
        config
            .sections
            .insert("realtime".into(), json!({ "check_seconds": 7 }));
    })
    .await;
    let reply = app
        .call(
            axum::http::Method::GET,
            "/api/v1/system/discovery",
            &Auth::None,
            None,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let realtime = &reply.body["realtime"];
    assert_eq!(realtime["path"], "/api/v1/realtime");
    assert_eq!(realtime["protocols"], json!([una_realtime::PROTOCOL]));
    assert_eq!(
        realtime["limits"],
        json!({
            "max_frame_bytes": una_realtime::MAX_MESSAGE,
            "max_holds": una_realtime::MAX_HOLDS,
            "max_topics": una_realtime::MAX_TOPICS,
            "list_limit": una_realtime::LIST_LIMIT,
            "max_cursor_bytes": una_realtime::MAX_CURSOR,
            "ping_seconds": 7,
            "max_connections_per_profile": 8,
        })
    );
    // The socket is documented at the path discovery names.
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let servers = doc["servers"][0]["url"].as_str().unwrap();
    let path = realtime["path"].as_str().unwrap();
    assert!(doc["paths"][path.strip_prefix(servers).unwrap()].is_object());
    let names: Vec<&str> = reply.body["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"realtime"), "{names:?}");
}

/// Every operation's documented security is what it does: a guest gets
/// `401` from exactly the operations whose security doesn't allow anonymous
/// access, so clients know which calls need a session without trying.
/// An open route says so with `security((), ("session" = []), ("bearer" = []))`.
/// One that takes another credential names its scheme, and its `401` is its
/// own: only a route that wants a session answers `unauthenticated`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn documented_security_matches_what_routes_require(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let doc =
        serde_json::to_value(una_api::openapi(Registry::build(&modules::all()).unwrap())).unwrap();
    let mut wrong = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, operation) in item.as_object().unwrap() {
            if !["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                continue;
            }
            let method: axum::http::Method = method.to_uppercase().parse().unwrap();
            let open = operation["security"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r.as_object().is_some_and(|r| r.is_empty()));
            let relative: String = path
                .split('/')
                .map(|s| if s.starts_with('{') { "1" } else { s })
                .collect::<Vec<_>>()
                .join("/");
            let uri = format!("{}{relative}", doc["servers"][0]["url"].as_str().unwrap());
            let body = (method != axum::http::Method::GET).then(|| json!({}));
            let reply = app.call(method.clone(), &uri, &Auth::None, body).await;
            let refused = reply.status == StatusCode::UNAUTHORIZED;
            let session = operation["security"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| !r["session"].is_null());
            let wants_session = refused && reply.body["code"] == "unauthenticated";
            if refused == open || (!open && session != wants_session) {
                wrong.push(format!(
                    "{method} {path} ({}): documented {}, answered {}",
                    operation["operationId"].as_str().unwrap_or("?"),
                    if open { "open" } else { "signed-in only" },
                    reply.status,
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Operations given less than six months' notice, as `METHOD /path`, each
/// with why: a security problem can shorten it, and the changelog says so
/// too.
const SHORT_NOTICE: &[(&str, &str)] = &[];

/// What's wrong with the document's deprecations: an operation marked
/// `deprecated` without `x-una-deprecation` (Rust's `#[deprecated]` on a
/// handler does that, and it sends no headers) or the reverse, a marker
/// that isn't one, and a sunset less than six months after the deprecation.
fn deprecation_faults(doc: &Value, short_notice: &[(&str, &str)]) -> Vec<String> {
    use una_kernel::http::Deprecation;
    let mut faults = Vec::new();
    for (path, item) in doc["paths"].as_object().unwrap() {
        for (method, operation) in item.as_object().unwrap() {
            if !["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
                continue;
            }
            let name = format!("{} {path}", method.to_uppercase());
            let deprecated = operation["deprecated"] == true;
            let Some(marker) = operation.get(Deprecation::EXTENSION) else {
                if deprecated {
                    faults.push(format!(
                        "{name} is deprecated without `{}`",
                        Deprecation::EXTENSION
                    ));
                }
                continue;
            };
            if !deprecated {
                faults.push(format!(
                    "{name} has `{}` but isn't deprecated",
                    Deprecation::EXTENSION
                ));
            }
            match Deprecation::parse(marker) {
                Err(e) => faults.push(format!("{name}: {e}")),
                Ok(d) if !d.gives_notice() && !short_notice.iter().any(|(op, _)| *op == name) => {
                    faults.push(format!(
                        "{name} is deprecated on {} and stops on {}: less than {} months",
                        d.deprecated,
                        d.sunset,
                        Deprecation::NOTICE_MONTHS
                    ));
                }
                Ok(_) => {}
            }
        }
    }
    faults
}

/// Deprecation is declared in the route's `#[utoipa::path]` with
/// `extensions(("x-una-deprecation" = json!({...})))`, which the document's
/// `deprecated` and the `Deprecation`, `Sunset` and `Link` headers are both
/// made from, and clients get six months to move.
#[test]
fn deprecated_operations_have_dates_and_six_months_notice() {
    let doc = una_api::openapi(Registry::build(&modules::all()).unwrap());
    let faults = deprecation_faults(&doc, SHORT_NOTICE);
    assert!(faults.is_empty(), "{faults:#?}");
    for (operation, why) in SHORT_NOTICE {
        assert!(!why.is_empty(), "{operation} needs a reason");
    }
}

/// No route is deprecated most of the time, so the check above would pass
/// whatever it did: this one shows it each fault.
#[test]
fn the_deprecation_guardrail_sees_each_fault() {
    let marker = |deprecated: &str, sunset: &str| {
        json!({
            "deprecated": deprecated,
            "sunset": sunset,
            "link": "https://example.com/docs/api-changelog#old",
        })
    };
    let doc = json!({ "paths": {
        "/fine": {
            "get": { "deprecated": true, "x-una-deprecation": marker("2026-01-31", "2026-07-31") },
            "post": {},
        },
        "/unmarked": { "get": { "deprecated": true } },
        "/unflagged": { "put": { "x-una-deprecation": marker("2026-01-01", "2027-01-01") } },
        "/hasty": {
            "delete": { "deprecated": true, "x-una-deprecation": marker("2026-01-31", "2026-07-30") },
        },
        "/excused": {
            "patch": { "deprecated": true, "x-una-deprecation": marker("2026-01-01", "2026-02-01") },
        },
        "/undated": {
            "post": { "deprecated": true, "x-una-deprecation": { "sunset": "2027-01-01" } },
        },
    }});
    let faults = deprecation_faults(&doc, &[("PATCH /excused", "a security fix")]);
    let found = |start: &str| faults.iter().filter(|f| f.starts_with(start)).count();
    assert_eq!(faults.len(), 4, "{faults:#?}");
    assert_eq!(
        found("GET /unmarked is deprecated without"),
        1,
        "{faults:#?}"
    );
    assert_eq!(found("PUT /unflagged has"), 1, "{faults:#?}");
    assert_eq!(found("DELETE /hasty is deprecated on"), 1, "{faults:#?}");
    assert_eq!(found("POST /undated: "), 1, "{faults:#?}");
    assert_eq!(
        deprecation_faults(&doc, &[]).len(),
        5,
        "nothing is excused unless listed"
    );
}
