//! A group with channels, for the module's tests.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_kernel::Module;
use una_testkit::{Auth, Member, Reply, TestApp};

pub fn modules() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_groups::GroupsModule),
        Arc::new(una_threads::ThreadsModule),
    ]
}

/// A group of `visibility` with its owner, a moderator and two members,
/// someone outside it, and a channel for its members.
pub struct World {
    pub app: TestApp,
    pub pool: PgPool,
    pub group: String,
    pub channel: String,
    pub owner: Member,
    pub moderator: Member,
    pub ann: Member,
    pub ben: Member,
    pub outsider: Member,
}

pub async fn world(pool: &PgPool, visibility: &str) -> World {
    let app = TestApp::new(pool, modules()).await;
    let owner = app.member("olga").await;
    let moderator = app.member("mod").await;
    let ann = app.member("ann").await;
    let ben = app.member("ben").await;
    let outsider = app.member("dan").await;
    let group = app
        .post(
            "/api/v1/groups",
            &owner.auth,
            json!({ "display_name": "Makers", "visibility": visibility, "join_policy": "open" }),
        )
        .await;
    let group = id_of(&group.body);
    // A secret group is joined by invitation alone.
    if visibility == "secret" {
        for who in [&moderator, &ann, &ben] {
            app.post(
                &format!("/api/v1/groups/{group}/invitations"),
                &owner.auth,
                json!({ "profile_id": who.profile_id }),
            )
            .await;
        }
    }
    for who in [&moderator, &ann, &ben] {
        let joined = app
            .post(
                &format!("/api/v1/groups/{group}/membership"),
                &who.auth,
                json!({}),
            )
            .await;
        assert_eq!(joined.body["status"], "active", "{}", joined.body);
    }
    app.put(
        &format!(
            "/api/v1/groups/{group}/members/{}/role",
            moderator.profile_id
        ),
        &owner.auth,
        json!({ "role": "moderator" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    let mut world = World {
        app,
        pool: pool.clone(),
        group,
        channel: String::new(),
        owner,
        moderator,
        ann,
        ben,
        outsider,
    };
    world.channel = world.open("general", json!({})).await;
    world
}

pub fn id_of(body: &Value) -> String {
    body["id"]
        .as_str()
        .unwrap_or_else(|| panic!("no id in {body}"))
        .to_owned()
}

/// What each message of a list says, `-` where it says nothing.
pub fn said(list: &Value) -> Vec<String> {
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["message"]["body_html"].as_str().unwrap_or("-").to_owned())
        .collect()
}

pub fn png(shade: u8) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

impl World {
    /// A channel its owner makes, `with` besides its slug and name.
    pub async fn open(&self, slug: &str, with: Value) -> String {
        let made = self.make(&self.owner, slug, with).await;
        made.assert_status(StatusCode::CREATED);
        id_of(&made.body)
    }

    pub async fn make(&self, who: &Member, slug: &str, with: Value) -> Reply {
        let mut body = json!({ "context_id": self.group, "slug": slug, "name": slug });
        let all = body.as_object_mut().unwrap();
        all.extend(with.as_object().unwrap().clone());
        self.app
            .post("/api/v1/threads/channels", &who.auth, body)
            .await
    }

    pub async fn change(&self, who: &Member, channel: &str, with: Value) -> Reply {
        self.app
            .patch(
                &format!("/api/v1/threads/channels/{channel}"),
                &who.auth,
                with,
            )
            .await
    }

    pub async fn start(&self, who: &Member, channel: &str, text: &str) -> Reply {
        self.app
            .post(
                &format!("/api/v1/threads/channels/{channel}/messages"),
                &who.auth,
                json!({ "body_html": text }),
            )
            .await
    }

    /// A message starting a thread in the group's channel.
    pub async fn says(&self, who: &Member, text: &str) -> String {
        let reply = self.start(who, &self.channel, text).await;
        reply.assert_status(StatusCode::CREATED);
        id_of(&reply.body)
    }

    pub async fn answer(&self, who: &Member, to: &str, text: &str) -> Reply {
        self.app
            .post(
                &format!("/api/v1/threads/messages/{to}/replies"),
                &who.auth,
                json!({ "body_html": text }),
            )
            .await
    }

    pub async fn replies(&self, who: &Member, to: &str, text: &str) -> String {
        let reply = self.answer(who, to, text).await;
        reply.assert_status(StatusCode::CREATED);
        id_of(&reply.body)
    }

    pub async fn edit(&self, who: &Member, id: &str, with: Value) -> Reply {
        self.app
            .patch(&format!("/api/v1/threads/messages/{id}"), &who.auth, with)
            .await
    }

    pub async fn delete(&self, who: &Member, id: &str) -> Reply {
        self.app
            .delete(&format!("/api/v1/threads/messages/{id}"), &who.auth)
            .await
    }

    pub async fn message(&self, who: &Auth, id: &str) -> Reply {
        self.app
            .get(&format!("/api/v1/threads/messages/{id}"), who)
            .await
    }

    /// The channel's threads, with `query` (`?sort=active`).
    pub async fn threads(&self, who: &Auth, query: &str) -> Reply {
        let path = format!("/api/v1/threads/channels/{}/messages{query}", self.channel);
        self.app.get(&path, who).await
    }

    pub async fn under(&self, who: &Auth, id: &str) -> Reply {
        self.app
            .get(&format!("/api/v1/threads/messages/{id}/replies"), who)
            .await
    }

    pub async fn leave(&self, who: &Member) {
        self.app
            .delete(
                &format!("/api/v1/groups/{}/membership", self.group),
                &who.auth,
            )
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    pub async fn change_group(&self, with: Value) {
        self.app
            .patch(
                &format!("/api/v1/groups/{}", self.group),
                &self.owner.auth,
                with,
            )
            .await
            .assert_ok();
    }

    pub async fn settings(&self, with: Value) {
        let settings: una_threads::ThreadsSettings = serde_json::from_value(with).unwrap();
        self.app
            .state()
            .settings()
            .update(self.app.state().db(), settings)
            .await
            .unwrap();
    }

    /// Direct replies counted, as anyone in the group reads them.
    pub async fn count(&self, id: &str) -> i64 {
        let reply = self.message(&self.owner.auth, id).await;
        reply.assert_ok()["replies"].as_i64().unwrap()
    }
}
