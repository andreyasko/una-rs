#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp};

/// A stand-in for Anthropic's Messages API: answers each request with the
/// next scripted reply, as server-sent events, and records what it got.
#[derive(Clone, Default)]
struct FakeClaude {
    replies: Arc<Mutex<Vec<Vec<Value>>>>,
    seen: Arc<Mutex<Vec<(HeaderMap, Value)>>>,
}

impl FakeClaude {
    fn text(text: &str) -> Vec<Value> {
        vec![
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 10 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "thinking", "thinking": "", "signature": "" } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "signature_delta", "signature": "sig" } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "content_block_start", "index": 1, "content_block": { "type": "text", "text": "" } }),
            json!({ "type": "content_block_delta", "index": 1, "delta": { "type": "text_delta", "text": text } }),
            json!({ "type": "content_block_stop", "index": 1 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 5 } }),
            json!({ "type": "message_stop" }),
        ]
    }

    fn tool(name: &str, input: Value) -> Vec<Value> {
        let json = input.to_string();
        let (a, b) = json.split_at(json.len() / 2);
        vec![
            json!({ "type": "message_start", "message": { "usage": { "input_tokens": 20 } } }),
            json!({ "type": "content_block_start", "index": 0, "content_block": { "type": "tool_use", "id": "toolu_1", "name": name, "input": {} } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": a } }),
            json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "input_json_delta", "partial_json": b } }),
            json!({ "type": "content_block_stop", "index": 0 }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "tool_use" }, "usage": { "output_tokens": 7 } }),
            json!({ "type": "message_stop" }),
        ]
    }

    async fn start(&self) -> String {
        let fake = self.clone();
        let app = axum::Router::new().route(
            "/v1/messages",
            post(move |headers: HeaderMap, body: String| {
                let fake = fake.clone();
                async move {
                    let body: Value = serde_json::from_str(&body).unwrap();
                    fake.seen.lock().unwrap().push((headers, body));
                    let mut replies = fake.replies.lock().unwrap();
                    let events = if replies.is_empty() {
                        FakeClaude::text("(no reply scripted)")
                    } else {
                        replies.remove(0)
                    };
                    let stream: String = events
                        .iter()
                        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
                        .collect();
                    ([("content-type", "text/event-stream")], stream)
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }
}

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_agents::AgentsModule),
        ],
    )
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
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    (app, boss)
}

/// The data of each server-sent event.
fn events(body: &str) -> Vec<Value> {
    body.split("\n\n")
        .filter_map(|e| e.lines().find_map(|l| l.strip_prefix("data: ")))
        .filter_map(|d| serde_json::from_str(d).ok())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn agents_chat_and_act_as_their_own_profile(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let claude = FakeClaude::default();
    let base = claude.start().await;

    let provider = app
        .post(
            "/api/v1/admin/agents/providers",
            &boss.auth,
            json!({ "name": "Claude", "kind": "anthropic", "base_url": base, "model": "claude-opus-5-5", "api_key": "sk-test-secret" }),
        )
        .await;
    assert_eq!(provider.status, StatusCode::CREATED, "{}", provider.body);
    assert_eq!(provider.body["has_key"], true);
    assert!(
        !provider.body.to_string().contains("sk-test-secret"),
        "keys never come back"
    );
    let provider_id = provider.body["id"].as_str().unwrap().to_owned();

    let agent = app
        .post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({ "name": "Helper", "provider_id": provider_id, "instructions": "Be brief.",
                    "tools": ["post_to_feed", "recent_posts"], "active": true }),
        )
        .await;
    assert_eq!(agent.status, StatusCode::CREATED, "{}", agent.body);
    let id = agent.body["id"].as_str().unwrap().to_owned();
    let profile = agent.body["profile_id"].as_str().unwrap().to_owned();
    let bad = app
        .post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({ "name": "X", "provider_id": provider_id, "tools": ["sql"] }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Members see it and chat; the model posts as the agent, then answers.
    let listed = app.get("/api/v1/agents", &ana.auth).await.body;
    assert_eq!(listed[0]["name"], "Helper");
    claude.replies.lock().unwrap().extend([
        FakeClaude::tool("post_to_feed", json!({ "text": "Hello from <Helper>" })),
        FakeClaude::text("Posted it."),
    ]);
    let (status, body) = app
        .post_text(
            &format!("/api/v1/agents/{id}/chat"),
            &ana.auth,
            json!({ "message": "Say hello on your timeline" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let events = events(&body);
    let kinds: Vec<&str> = events.iter().map(|e| e["type"].as_str().unwrap()).collect();
    assert_eq!(kinds.first(), Some(&"RUN_STARTED"));
    assert_eq!(kinds.last(), Some(&"RUN_FINISHED"), "{body}");
    let said: String = events
        .iter()
        .filter(|e| e["type"] == "TEXT_MESSAGE_CONTENT")
        .map(|e| e["delta"].as_str().unwrap())
        .collect();
    assert_eq!(said, "Posted it.");
    let thread = events[0]["threadId"].as_str().unwrap().to_owned();

    // What the model was sent: the key, the version, cached instructions,
    // streamed tools, the tool's result, and Claude's turns replayed whole.
    let seen = claude.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].0["x-api-key"], "sk-test-secret");
    assert_eq!(seen[0].0["anthropic-version"], "2026-10-21");
    assert_eq!(seen[0].1["fallbacks"], "default");
    assert!(
        seen[0].1["system"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Be brief.")
    );
    assert_eq!(seen[0].1["tools"][0]["eager_input_streaming"], true);
    let second = &seen[1].1["messages"];
    assert_eq!(second[1]["content"][0]["type"], "tool_use");
    assert_eq!(second[2]["content"][0]["type"], "tool_result");
    assert_eq!(second[2]["content"][0]["is_error"], false);

    // The post is the agent's, its text escaped.
    let timeline = app
        .get(&format!("/api/v1/profiles/{profile}/timeline"), &Auth::None)
        .await
        .body;
    let item = &timeline["items"][0]["object"];
    assert_eq!(item["author"]["id"], profile.as_str(), "{timeline}");
    assert!(
        item["card"]["html"]
            .as_str()
            .unwrap_or_default()
            .contains("&lt;Helper&gt;")
            || item.to_string().contains("&lt;Helper&gt;")
    );

    // A second message continues the thread, with Claude's thinking replayed.
    claude
        .replies
        .lock()
        .unwrap()
        .push(FakeClaude::text("Again."));
    let (_, body) = app
        .post_text(
            &format!("/api/v1/agents/{id}/chat"),
            &ana.auth,
            json!({ "message": "And again?", "thread_id": thread }),
        )
        .await;
    assert!(body.contains("RUN_FINISHED"));
    let third = claude.seen.lock().unwrap()[2].1["messages"].clone();
    assert_eq!(third[3]["content"][0]["type"], "thinking");
    assert_eq!(third[3]["content"][0]["signature"], "sig");
    let view = app
        .get(&format!("/api/v1/agents/{id}/threads/{thread}"), &ana.auth)
        .await
        .body;
    let texts: Vec<&str> = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            "Say hello on your timeline",
            "Posted it.",
            "And again?",
            "Again."
        ]
    );

    // The run is in the activity log, with its tool call.
    let runs = app
        .get(&format!("/api/v1/admin/agents/{id}/runs"), &boss.auth)
        .await
        .body;
    let first = &runs["items"][1];
    assert_eq!(
        (first["status"].as_str(), first["trigger"].as_str()),
        (Some("done"), Some("chat"))
    );
    assert_eq!(
        first["tool_calls"],
        json!([{ "tool": "post_to_feed", "ok": true }])
    );

    // Other people's threads, guests, members without the role, and the admin API.
    let bob = app.member("bob").await;
    assert_eq!(
        app.get(&format!("/api/v1/agents/{id}/threads/{thread}"), &bob.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let (status, _) = app
        .post_text(
            &format!("/api/v1/agents/{id}/chat"),
            &Auth::None,
            json!({ "message": "hi" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    app.patch(
        &format!("/api/v1/admin/agents/{id}"),
        &boss.auth,
        json!({ "chat_roles": ["premium"] }),
    )
    .await;
    let (status, _) = app
        .post_text(
            &format!("/api/v1/agents/{id}/chat"),
            &bob.auth,
            json!({ "message": "hi" }),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        app.get("/api/v1/admin/agents/providers", &ana.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // Admins chat with any agent by holding agents.chat_any, which a site
    // can take from them.
    let listed = app.get("/api/v1/agents", &boss.auth).await.body;
    assert_eq!(listed[0]["name"], "Helper", "{listed}");
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "admin",
            una_agents::permissions::CHAT_ANY,
            Some(una_acl::Grant {
                allowed: false,
                quota: None,
            }),
        )
        .await
        .unwrap();
    assert_eq!(app.get("/api/v1/agents", &boss.auth).await.body, json!([]));
    assert_eq!(
        app.get(&format!("/api/v1/agents/{id}"), &boss.auth)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_and_webhooks_set_agents_off(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let claude = FakeClaude::default();
    let base = claude.start().await;
    let provider = app
        .post(
            "/api/v1/admin/agents/providers",
            &boss.auth,
            json!({ "name": "Claude", "kind": "anthropic", "base_url": base, "model": "claude-opus-5-5" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let watcher = app
        .post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({ "name": "Watcher", "provider_id": provider, "trigger": "event", "event_type": "content.item_published.post", "active": true }),
        )
        .await;
    assert_eq!(watcher.status, StatusCode::CREATED, "{}", watcher.body);
    let watcher = watcher.body["id"].as_str().unwrap().to_owned();

    app.post(
        "/api/v1/posts",
        &ana.auth,
        json!({ "title": "News", "body_html": "<p>Hi</p>" }),
    )
    .await;
    app.kernel.run_pending().await.unwrap();
    let runs = app
        .get(&format!("/api/v1/admin/agents/{watcher}/runs"), &boss.auth)
        .await
        .body;
    assert_eq!(runs["items"][0]["trigger"], "event", "{runs}");
    assert!(
        runs["items"][0]["input"]
            .as_str()
            .unwrap()
            .contains("content.item_published")
    );
    let sent = claude.seen.lock().unwrap()[0].1["messages"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(sent.contains("content.item_published"));

    // Webhooks: only with the key, and only for webhook agents.
    let hook = app
        .post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({ "name": "Hook", "provider_id": provider, "trigger": "webhook", "active": true }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let key = app
        .post(
            &format!("/api/v1/admin/agents/{hook}/webhook-key"),
            &boss.auth,
            json!({}),
        )
        .await
        .body;
    let key = key["key"].as_str().unwrap().to_owned();
    let url = format!("/api/v1/agents/{hook}/webhook");
    assert_eq!(
        app.post(&url, &Auth::Bearer("wrong".into()), json!({ "order": 1 }))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.post(&url, &Auth::Bearer(key.clone()), json!({ "order": 1 }))
            .await
            .status,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        app.post(
            &format!("/api/v1/agents/{watcher}/webhook"),
            &Auth::Bearer(key),
            json!({})
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    app.kernel.run_pending().await.unwrap();
    let runs = app
        .get(&format!("/api/v1/admin/agents/{hook}/runs"), &boss.auth)
        .await
        .body;
    assert_eq!(runs["items"][0]["trigger"], "webhook");

    // Providers in use stay; deleting the agent ends its profile's sessions.
    assert_eq!(
        app.delete(
            &format!("/api/v1/admin/agents/providers/{provider}"),
            &boss.auth
        )
        .await
        .code(),
        Some("provider_in_use")
    );
    assert_eq!(
        app.delete(&format!("/api/v1/admin/agents/{hook}"), &boss.auth)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
}

/// An agent writes through the same routes as anyone: what the site has
/// switched off is refused to its tools too, and it's told so.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_agents_comment_is_refused_while_comments_are_off(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let claude = FakeClaude::default();
    let base = claude.start().await;
    let provider = app
        .post(
            "/api/v1/admin/agents/providers",
            &boss.auth,
            json!({ "name": "Claude", "kind": "anthropic", "base_url": base, "model": "claude-opus-5-5", "api_key": "sk-test-secret" }),
        )
        .await;
    let agent = app
        .post(
            "/api/v1/admin/agents",
            &boss.auth,
            json!({ "name": "Helper", "provider_id": provider.body["id"], "instructions": "Be brief.",
                    "tools": ["comment"], "active": true }),
        )
        .await;
    assert_eq!(agent.status, StatusCode::CREATED, "{}", agent.body);
    let post = app
        .post(
            "/api/v1/posts",
            &ana.auth,
            json!({ "title": "A post", "body_html": "<p>Words</p>" }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    let switches = una_admin::FeatureSwitches {
        comments_enabled: false,
        ..Default::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), switches)
        .await
        .unwrap();
    claude.replies.lock().unwrap().extend([
        FakeClaude::tool("comment", json!({ "id": post.body["id"], "text": "Hello" })),
        FakeClaude::text("I couldn't."),
    ]);
    let chat = format!("/api/v1/agents/{}/chat", agent.body["id"].as_str().unwrap());
    let nul = app
        .post(&chat, &ana.auth, json!({ "message": "a\0b" }))
        .await;
    assert_eq!(nul.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(nul.body["errors"][0]["code"], "invalid_characters");
    let said = json!({ "message": "Comment on my post" });
    let (status, body) = app.post_text(&chat, &ana.auth, said).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let seen = claude.seen.lock().unwrap().clone();
    let result = &seen[1].1["messages"][2]["content"][0];
    assert_eq!(result["is_error"], true, "{result}");
    assert!(result.to_string().contains("feature_off"), "{result}");
    let comments: i64 = sqlx::query_scalar("SELECT count(*) FROM comments")
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    assert_eq!(comments, 0);
}
