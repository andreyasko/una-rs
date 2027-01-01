#![allow(dead_code)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, Reply, TestApp};
use una_workspaces::WorkspacesSettings;

/// A site that lets people make workspaces.
pub async fn app(pool: &PgPool) -> TestApp {
    let app = closed(pool).await;
    enable(&app, true).await;
    app
}

/// One that doesn't, as they are by default.
pub async fn closed(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_admin::AdminModule),
            Arc::new(una_invites::InvitesModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_messages::MessagesModule),
            Arc::new(una_threads::ThreadsModule),
            Arc::new(una_workspaces::WorkspacesModule),
        ],
    )
    .await
}

pub async fn enable(app: &TestApp, enabled: bool) {
    let settings = WorkspacesSettings {
        enabled,
        ..Default::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    app.sync().await;
}

pub async fn call(
    app: &TestApp,
    method: Method,
    path: &str,
    who: &Auth,
    body: Option<Value>,
) -> Reply {
    app.call(method, &format!("/api/v1{path}"), who, body).await
}

#[track_caller]
pub fn text(body: &Value, field: &str) -> String {
    match body[field].as_str() {
        Some(value) => value.to_owned(),
        None => panic!("no {field}: {body}"),
    }
}

/// What `member` signs up as, and the workspace they got.
pub struct Owner {
    pub member: Member,
    pub workspace: String,
}

/// Someone who signed up without an invitation: the owner of their own.
pub async fn owner(app: &TestApp, name: &str) -> Owner {
    let member = app.member(name).await;
    let mine = call(app, Method::GET, "/workspaces", &member.auth, None).await;
    Owner {
        workspace: text(&mine.body[0], "id"),
        member,
    }
}

/// A link into `owner`'s workspace; its code.
pub async fn link(app: &TestApp, owner: &Owner, role: &str, groups: &[&str]) -> String {
    let path = format!("/workspaces/{}/invitations", owner.workspace);
    let body = json!({ "role": role, "group_ids": groups });
    let made = call(app, Method::POST, &path, &owner.member.auth, Some(body)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    code(&text(&made.body, "link"))
}

pub fn code(link: &str) -> String {
    let code = link.split_once("invite=").unwrap().1;
    code.split(|c: char| c.is_whitespace())
        .next()
        .unwrap()
        .to_owned()
}

/// Signs `name` up with a code.
pub async fn sign_up(app: &TestApp, name: &str, code: &str) -> Reply {
    let body = json!({ "email": format!("{name}@example.com"), "password": "a long passphrase",
        "display_name": name, "client": "native", "invite": code });
    call(app, Method::POST, "/auth/register", &Auth::None, Some(body)).await
}

/// Someone new who signed up with a link into `owner`'s workspace.
pub async fn joined(
    app: &TestApp,
    owner: &Owner,
    name: &str,
    role: &str,
    groups: &[&str],
) -> Member {
    let code = link(app, owner, role, groups).await;
    let reply = sign_up(app, name, &code).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let member = Member {
        auth: Auth::Bearer(text(&reply.body["session"], "token")),
        account_id: serde_json::from_value(reply.body["account_id"].clone()).unwrap(),
        profile_id: serde_json::from_value(reply.body["profile"]["id"].clone()).unwrap(),
    };
    una_identity::mark_email_verified(app.state().db(), member.account_id)
        .await
        .unwrap();
    app.sync().await;
    member
}

pub async fn accept(app: &TestApp, who: &Member, code: &str) -> Reply {
    let body = json!({ "code": code, "display_name": "Joined" });
    call(
        app,
        Method::POST,
        "/workspaces/invitations/accept",
        &who.auth,
        Some(body),
    )
    .await
}

pub async fn act_as(app: &TestApp, who: &Member, profile: &str) -> StatusCode {
    let body = json!({ "profile_id": profile });
    call(
        app,
        Method::PUT,
        "/me/active-profile",
        &who.auth,
        Some(body),
    )
    .await
    .status
}

pub async fn group(app: &TestApp, who: &Member, body: Value) -> String {
    let made = call(app, Method::POST, "/groups", &who.auth, Some(body)).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    text(&made.body, "id")
}

pub async fn set_role(
    app: &TestApp,
    by: &Member,
    workspace: &str,
    of: &Member,
    role: &str,
) -> Reply {
    let path = format!("/workspaces/{workspace}/members/{}/role", of.profile_id);
    call(
        app,
        Method::PUT,
        &path,
        &by.auth,
        Some(json!({ "role": role })),
    )
    .await
}

pub async fn remove(app: &TestApp, by: &Member, workspace: &str, who: &Member) -> Reply {
    let path = format!("/workspaces/{workspace}/members/{}", who.profile_id);
    call(app, Method::DELETE, &path, &by.auth, None).await
}

/// The roles of who is in `workspace`, by name.
pub async fn roles(app: &TestApp, by: &Member, workspace: &str) -> Vec<(String, String)> {
    let path = format!("/workspaces/{workspace}/members");
    let list = call(app, Method::GET, &path, &by.auth, None).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let items = list.body["items"].as_array().unwrap();
    let mut roles: Vec<_> = items
        .iter()
        .map(|m| (text(m, "display_name"), text(m, "role")))
        .collect();
    roles.sort();
    roles
}
