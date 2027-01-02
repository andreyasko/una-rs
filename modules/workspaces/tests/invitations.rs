//! Asking people in, and who can take what was sent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{
    accept, app, call, code, enable, group, joined, link, owner, remove, roles, set_role, sign_up,
    text,
};
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, racing};

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_emailed_invitation_is_for_its_address(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let eve = owner(&app, "eve").await;
    let path = format!("/workspaces/{}/invitations", ana.workspace);
    let body = json!({ "email": "bob@example.com", "role": "member" });
    let asked = call(&app, Method::POST, &path, &ana.member.auth, Some(body)).await;
    assert_eq!(asked.status, StatusCode::CREATED, "{}", asked.body);
    assert_eq!(asked.body["link"], json!(null), "only the mailbox has it");
    app.kernel.run_pending().await.unwrap();
    let mail = app.emails().await;
    let mail = mail.iter().find(|m| m.to == "bob@example.com").unwrap();
    assert!(mail.subject.contains("ana"), "{}", mail.subject);
    let sent = code(&mail.body);

    let check = json!({ "code": sent });
    let check = call(
        &app,
        Method::POST,
        "/workspaces/invitations/check",
        &Auth::None,
        Some(check),
    )
    .await;
    assert_eq!(check.body["valid"], json!(true), "{}", check.body);
    assert_eq!(text(&check.body, "email"), "bob@example.com");

    let other = accept(&app, &eve.member, &sent).await;
    assert_eq!(
        (other.status, other.code()),
        (StatusCode::FORBIDDEN, Some("invitation_other_address"))
    );
    let other = sign_up(&app, "mallory", &sent).await;
    assert_eq!(other.code(), Some("invitation_other_address"));

    // Signing up with it confirms the address, as it was read there.
    let bob = sign_up(&app, "bob", &sent).await;
    assert_eq!(bob.status, StatusCode::CREATED, "{}", bob.body);
    let verified: bool = sqlx::query_scalar(
        "SELECT email_verified_at IS NOT NULL FROM accounts WHERE email = 'bob@example.com'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(verified);
    assert_eq!(
        roles(&app, &ana.member, &ana.workspace).await,
        [
            ("ana".to_owned(), "owner".to_owned()),
            ("bob".to_owned(), "member".to_owned())
        ]
    );
    let list = call(&app, Method::GET, &path, &ana.member.auth, None).await;
    assert_eq!(list.body["items"][0]["status"], json!("accepted"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_works_once(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = owner(&app, "ana").await;
    let (bob, eve) = (owner(&app, "bob").await, owner(&app, "eve").await);
    let code = link(&app, &ana, "member", &[]).await;
    let (one, two) = tokio::join!(
        accept(&app, &bob.member, &code),
        accept(&app, &eve.member, &code)
    );
    let mut statuses = [one.status, two.status];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::FORBIDDEN],
        "{} {}",
        one.body,
        two.body
    );
    let late = sign_up(&app, "late", &code).await;
    assert_eq!(
        (late.status, late.code()),
        (StatusCode::FORBIDDEN, Some("invitation_ended"))
    );
    let accounts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM accounts WHERE email = 'late@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(accounts, 0);
    let made_up = accept(&app, &bob.member, "ws_nothing").await;
    assert_eq!(made_up.code(), Some("invitation_ended"));
    let not_ours = accept(&app, &bob.member, "nothing").await;
    assert_eq!(not_ours.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invitation_ends_with_who_sent_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let w = ana.workspace.clone();
    let bob = owner(&app, "bob").await;
    let ended = async |code: &str| {
        let reply = accept(&app, &bob.member, code).await;
        (reply.status, reply.code().map(str::to_owned))
    };
    let refused = (StatusCode::FORBIDDEN, Some("invitation_ended".to_owned()));

    // Revoked, run out, or sent by who may no longer.
    let revoked = link(&app, &ana, "member", &[]).await;
    let path = format!("/workspaces/{w}/invitations");
    let list = call(&app, Method::GET, &path, &ana.member.auth, None).await;
    let first = format!("{path}/{}", text(&list.body["items"][0], "id"));
    for status in [StatusCode::NO_CONTENT, StatusCode::NOT_FOUND] {
        let reply = call(&app, Method::DELETE, &first, &ana.member.auth, None).await;
        assert_eq!(reply.status, status);
    }
    assert_eq!(ended(&revoked).await, refused);
    let expired = link(&app, &ana, "member", &[]).await;
    sqlx::query("UPDATE workspace_invitations SET expires_at = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(ended(&expired).await, refused);

    let admin = joined(&app, &ana, "admin", "admin", &[]).await;
    let by_admin = common::Owner {
        member: admin,
        workspace: w.clone(),
    };
    let sent = link(&app, &by_admin, "member", &[]).await;
    set_role(&app, &ana.member, &w, &by_admin.member, "member")
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(ended(&sent).await, refused, "a member asks nobody in");
    set_role(&app, &ana.member, &w, &by_admin.member, "admin")
        .await
        .assert_status(StatusCode::NO_CONTENT);
    remove(&app, &ana.member, &w, &by_admin.member)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(ended(&sent).await, refused, "gone with its sender");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_email_replaces_the_one_before(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let path = format!("/workspaces/{}/invitations", ana.workspace);
    for role in ["member", "admin"] {
        let body = json!({ "email": "bob@example.com", "role": role });
        call(&app, Method::POST, &path, &ana.member.auth, Some(body))
            .await
            .assert_status(StatusCode::CREATED);
    }
    app.kernel.run_pending().await.unwrap();
    let mail = app.emails().await;
    let codes: Vec<_> = mail
        .iter()
        .filter(|m| m.to == "bob@example.com")
        .map(|m| code(&m.body))
        .collect();
    assert_eq!(codes.len(), 2);
    let list = call(&app, Method::GET, &path, &ana.member.auth, None).await;
    let statuses: Vec<_> = list.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (text(i, "role"), text(i, "status")))
        .collect();
    assert_eq!(
        statuses,
        [
            ("admin".to_owned(), "pending".to_owned()),
            ("member".to_owned(), "revoked".to_owned())
        ]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn groups_come_with_it_while_the_sender_may(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let room = json!({ "display_name": "Room", "visibility": "secret", "join_policy": "invite" });
    let room = group(&app, &ana.member, room).await;
    let admin = joined(&app, &ana, "admin", "admin", &[]).await;
    let path = format!("/workspaces/{}/invitations", ana.workspace);
    // A group is its own: running the workspace doesn't open it.
    let body = json!({ "role": "member", "group_ids": [room] });
    let asked = call(&app, Method::POST, &path, &admin.auth, Some(body)).await;
    assert_eq!(asked.status, StatusCode::NOT_FOUND, "{}", asked.body);
    let bare = json!({ "role": "guest" });
    let bare = call(&app, Method::POST, &path, &ana.member.auth, Some(bare)).await;
    assert_eq!(bare.status, StatusCode::UNPROCESSABLE_ENTITY);

    let bob = joined(&app, &ana, "bob", "member", &[&room]).await;
    let seen = call(
        &app,
        Method::GET,
        &format!("/groups/{room}"),
        &bob.auth,
        None,
    )
    .await;
    assert_eq!(seen.status, StatusCode::OK, "{}", seen.body);
    let count: i32 = sqlx::query_scalar("SELECT member_count FROM groups WHERE id = $1")
        .bind(room.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn invitations_go_on_when_making_is_off(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    enable(&app, false).await;
    joined(&app, &ana, "bob", "member", &[]).await;
    assert_eq!(roles(&app, &ana.member, &ana.workspace).await.len(), 2);
    let eve = app.member("eve").await;
    let mine = call(&app, Method::GET, "/workspaces", &eve.auth, None).await;
    assert_eq!(mine.body, json!([]), "the site's own");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_address_leaves_invitations(pool: PgPool) {
    let app = app(&pool).await;
    let ana = owner(&app, "ana").await;
    let bob = owner(&app, "bob").await;
    let path = format!("/workspaces/{}/invitations", ana.workspace);
    let body = json!({ "email": "bob@example.com", "role": "member" });
    call(&app, Method::POST, &path, &ana.member.auth, Some(body))
        .await
        .assert_status(StatusCode::CREATED);
    let body = json!({ "current_password": "a long passphrase" });
    let gone = call(
        &app,
        Method::POST,
        "/me/delete",
        &bob.member.auth,
        Some(body),
    )
    .await;
    assert!(gone.status.is_success(), "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    let named: i64 =
        sqlx::query_scalar("SELECT count(*) FROM workspace_invitations WHERE email IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(named, 0);
}
