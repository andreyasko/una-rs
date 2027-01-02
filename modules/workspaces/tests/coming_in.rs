//! Coming into a workspace from an invitation's link with a code sent by
//! email, and back again: no password anywhere.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use axum::http::{Method, StatusCode};
use common::{Owner, accept, act_as, app, call, code, group, link, owner, roles, text};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_identity::external::SignInSettings;
use una_invites::InvitesSettings;
use una_testkit::{Auth, Member, Reply, TestApp};

async fn site(pool: &PgPool) -> TestApp {
    let app = app(pool).await;
    let settings = SignInSettings {
        email_code: true,
        ..Default::default()
    };
    update(&app, settings).await;
    app
}

async fn update<T: una_kernel::SettingsGroup>(app: &TestApp, value: T) {
    let state = app.state();
    state.settings().update(state.db(), value).await.unwrap();
    app.sync().await;
}

async fn ask(app: &TestApp, email: &str, invite: Option<&str>) -> Reply {
    let body = json!({ "email": email, "invite": invite });
    call(
        app,
        Method::POST,
        "/auth/email-code",
        &Auth::None,
        Some(body),
    )
    .await
}

async fn mailed(app: &TestApp, email: &str) -> Option<String> {
    let mails = app.emails().await;
    let mail = mails
        .iter()
        .rfind(|m| m.to == email && m.subject.contains("code to sign in"))?;
    let code = mail.body.lines().find(|l| l.len() == 9 && &l[4..5] == "-");
    Some(code.unwrap().to_owned())
}

/// Asks for a code and enters it.
async fn come_in(app: &TestApp, email: &str, invite: Option<&str>) -> Reply {
    let asked = ask(app, email, invite).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    let code = mailed(app, email).await.unwrap();
    let body = json!({ "flow": asked.body["flow"], "code": code, "client": "native",
        "display_name": "Gus", "invite": invite });
    call(
        app,
        Method::POST,
        "/auth/email-code/verify",
        &Auth::None,
        Some(body),
    )
    .await
}

fn session(reply: &Reply) -> Auth {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    Auth::Bearer(text(&reply.body["session"], "token"))
}

/// The workspace and the groups `who` is in.
async fn place(app: &TestApp, who: &Auth) -> (String, Vec<String>) {
    let mine = call(app, Method::GET, "/workspaces", who, None).await;
    let groups = call(app, Method::GET, "/me/groups", who, None).await;
    let names = groups.body.as_array().unwrap();
    (
        text(&mine.body[0], "id"),
        names.iter().map(|g| text(g, "id")).collect(),
    )
}

async fn check(app: &TestApp, code: &str) -> Value {
    let body = Some(json!({ "code": code }));
    let path = "/workspaces/invitations/check";
    call(app, Method::POST, path, &Auth::None, body).await.body
}

struct Room {
    ana: Owner,
    id: String,
}

async fn room(app: &TestApp) -> Room {
    let ana = owner(app, "ana").await;
    let body = json!({ "display_name": "Launch", "visibility": "secret", "join_policy": "invite" });
    let id = group(app, &ana.member, body).await;
    Room { ana, id }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_comes_in_by_a_link_and_back_by_a_code(pool: PgPool) {
    let app = site(&pool).await;
    let room = room(&app).await;
    let invite = link(&app, &room.ana, "guest", &[&room.id]).await;
    let to = check(&app, &invite).await;
    assert_eq!(to["groups"], json!([{ "id": room.id, "name": "Launch" }]));

    let gus = come_in(&app, "gus@example.com", Some(&invite)).await;
    assert_eq!(gus.body["new_account"], true, "{}", gus.body);
    let here = (room.ana.workspace.clone(), vec![room.id.clone()]);
    assert_eq!(place(&app, &session(&gus)).await, here);
    assert_eq!(
        roles(&app, &room.ana.member, &room.ana.workspace).await,
        [
            ("Gus".to_owned(), "guest".to_owned()),
            ("ana".to_owned(), "owner".to_owned())
        ]
    );

    // The link is used, and its page names nothing any more; the way back is
    // the address alone.
    let used = check(&app, &invite).await;
    assert_eq!(
        (&used["valid"], &used["groups"]),
        (&json!(false), &json!([]))
    );
    let back = come_in(&app, "gus@example.com", None).await;
    assert_eq!(back.body["new_account"], false);
    assert_eq!(place(&app, &session(&back)).await, here);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_emailed_invitation_sends_its_code_to_its_address_alone(pool: PgPool) {
    let app = site(&pool).await;
    let room = room(&app).await;
    let path = format!("/workspaces/{}/invitations", room.ana.workspace);
    let body = json!({ "email": "gus@example.com", "role": "guest", "group_ids": [room.id] });
    call(&app, Method::POST, &path, &room.ana.member.auth, Some(body)).await;
    let mails = app.emails().await;
    let invite = code(
        &mails
            .iter()
            .find(|m| m.to == "gus@example.com")
            .unwrap()
            .body,
    );

    // Whoever it was forwarded to can't come in with their own address, and
    // has no code for that of its owner.
    let other = ask(&app, "eve@example.com", Some(&invite)).await;
    assert_eq!(
        (other.status, other.code()),
        (StatusCode::FORBIDDEN, Some("invitation_other_address"))
    );
    let gus = come_in(&app, "gus@example.com", Some(&invite)).await;
    assert_eq!(
        place(&app, &session(&gus)).await.1,
        std::slice::from_ref(&room.id)
    );

    let ended = ask(&app, "gus@example.com", Some(&invite)).await;
    assert_eq!(ended.code(), Some("invitation_ended"));
    let made_up = ask(&app, "gus@example.com", Some("ws_nothing")).await;
    assert_eq!(made_up.code(), Some("invitation_ended"));
}

/// Taken back, or taken by someone else, while the code was on its way.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invitation_that_ends_before_the_code_makes_no_account(pool: PgPool) {
    let app = site(&pool).await;
    let room = room(&app).await;
    let invite = link(&app, &room.ana, "guest", &[&room.id]).await;
    let asked = ask(&app, "gus@example.com", Some(&invite)).await;
    let code = mailed(&app, "gus@example.com").await.unwrap();
    sqlx::query("UPDATE workspace_invitations SET revoked_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    let body = json!({ "flow": asked.body["flow"], "code": code,
        "display_name": "Gus", "invite": invite });
    let late = call(
        &app,
        Method::POST,
        "/auth/email-code/verify",
        &Auth::None,
        Some(body),
    )
    .await;
    assert_eq!(
        (late.status, late.code()),
        (StatusCode::FORBIDDEN, Some("invitation_ended"))
    );
    let accounts: i64 =
        sqlx::query_scalar("SELECT count(*) FROM accounts WHERE email = 'gus@example.com'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(accounts, 0);
}

/// Somebody who has an account signs in to it, then takes the invitation.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_with_an_account_signs_in_and_then_joins(pool: PgPool) {
    let app = site(&pool).await;
    let room = room(&app).await;
    let bob = owner(&app, "bob").await;
    let invite = link(&app, &room.ana, "guest", &[&room.id]).await;
    let back = come_in(&app, "bob@example.com", Some(&invite)).await;
    assert_eq!(back.body["new_account"], false);
    let signed_in = Member {
        auth: session(&back),
        ..bob.member
    };
    assert_eq!(check(&app, &invite).await["valid"], true, "not taken yet");
    let joined = accept(&app, &signed_in, &invite).await;
    assert_eq!(joined.status, StatusCode::OK, "{}", joined.body);
    let profile = text(&joined.body, "profile_id");
    assert!(act_as(&app, &signed_in, &profile).await.is_success());
    app.sync().await;
    let groups = call(&app, Method::GET, "/me/groups", &signed_in.auth, None).await;
    assert_eq!(text(&groups.body[0], "id"), room.id);
}

/// A site by invitation only takes who was asked into a workspace, and
/// nobody else; the one who isn't is sent nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_who_is_asked_comes_into_an_invited_site(pool: PgPool) {
    let app = site(&pool).await;
    let room = room(&app).await;
    update(
        &app,
        InvitesSettings {
            invite_only: true,
            ..Default::default()
        },
    )
    .await;
    let invite = link(&app, &room.ana, "guest", &[&room.id]).await;
    let uninvited = ask(&app, "eve@example.com", None).await;
    assert_eq!(uninvited.status, StatusCode::ACCEPTED);
    assert!(mailed(&app, "eve@example.com").await.is_none());
    let gus = come_in(&app, "gus@example.com", Some(&invite)).await;
    assert_eq!(gus.body["new_account"], true, "{}", gus.body);
}
