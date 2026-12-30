//! Member roles held by profiles (docs/access-model.md, A4): a role given
//! to one of an account's profiles holds while it acts and on no other
//! profile of the account; one given to the account holds whichever profile
//! it acts as; an account acting as no profile holds `account`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_core::Id;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(pool, vec![Arc::new(una_admin::AdminModule)]).await;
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

/// A second profile of the member's account: an organization.
async fn organization(app: &TestApp, member: &Member, handle: &str) -> Id {
    let made = app
        .post(
            "/api/v1/profiles",
            &member.auth,
            json!({ "kind": "organization", "display_name": handle, "handle": handle }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    serde_json::from_value(made.body["id"].clone()).unwrap()
}

async fn act_as(app: &TestApp, member: &Member, profile: Id) {
    let switched = app
        .put(
            "/api/v1/me/active-profile",
            &member.auth,
            json!({ "profile_id": profile }),
        )
        .await;
    assert_eq!(switched.status, StatusCode::NO_CONTENT, "{}", switched.body);
}

async fn roles(app: &TestApp, member: &Member) -> Vec<String> {
    let me = app.get("/api/v1/me", &member.auth).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.body);
    serde_json::from_value(me.body["roles"].clone()).unwrap()
}

async fn permissions(app: &TestApp, member: &Member) -> Vec<String> {
    let me = app.get("/api/v1/me", &member.auth).await;
    serde_json::from_value(me.body["permissions"].clone()).unwrap()
}

/// A role given to a profile holds while that profile acts, and switching
/// to another profile of the account takes it away, as the session's
/// roles follow the active profile (from the cache, which triggers on
/// `profile_roles` and on the session keep right). The account's own roles
/// hold on every profile. `listAccounts` shows each where it is held.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_role_holds_while_it_acts(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bob = app.member("bob").await;
    let org = organization(&app, &bob, "bobs_bakery").await;
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);

    // Before: a member, with no moderation.
    assert_eq!(roles(&app, &bob).await, ["member"]);
    let granted = app
        .put(
            &format!("{bobs}/moderator"),
            &boss.auth,
            json!({ "profile": bob.profile_id }),
        )
        .await;
    assert_eq!(granted.status, StatusCode::NO_CONTENT, "{}", granted.body);
    // Bob's person moderates; the cached session learned of it.
    assert_eq!(roles(&app, &bob).await, ["moderator", "member"]);
    assert!(
        permissions(&app, &bob)
            .await
            .contains(&"identity.profiles.edit_any".to_owned())
    );
    // As his organization he doesn't: the role doesn't leak.
    act_as(&app, &bob, org).await;
    assert_eq!(roles(&app, &bob).await, ["member"]);
    assert!(
        !permissions(&app, &bob)
            .await
            .contains(&"identity.profiles.edit_any".to_owned())
    );
    // A role on the account holds as either profile.
    let premium = app
        .put(&format!("{bobs}/premium"), &boss.auth, json!({}))
        .await;
    assert_eq!(premium.status, StatusCode::NO_CONTENT, "{}", premium.body);
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);
    act_as(&app, &bob, bob.profile_id).await;
    assert_eq!(roles(&app, &bob).await, ["moderator", "premium", "member"]);

    // Listed where each is held.
    let found = app
        .get("/api/v1/admin/accounts?role=moderator", &boss.auth)
        .await
        .body;
    let items = found["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{found}");
    let account = &items[0];
    assert_eq!(account["id"], bob.account_id.to_string());
    assert_eq!(account["roles"][0]["role"], "premium");
    let profiles = account["profiles"].as_array().unwrap();
    let of = |id: Id| -> &Value {
        profiles
            .iter()
            .find(|p| p["id"] == id.to_string())
            .expect("the profile is listed")
    };
    assert_eq!(of(bob.profile_id)["kind"], "person");
    assert_eq!(of(bob.profile_id)["roles"][0]["role"], "moderator");
    assert_eq!(of(org)["kind"], "organization");
    assert_eq!(of(org)["roles"], json!([]));
    // Holders count the account once, whichever way it holds a role.
    let listed = app.get("/api/v1/admin/roles", &boss.auth).await.body;
    let holders = |key: &str| {
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == key)
            .unwrap()["holders"]
            .as_i64()
    };
    assert_eq!(holders("moderator"), Some(1));
    assert_eq!(holders("premium"), Some(1));
    assert_eq!(
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == "account")
            .unwrap()["assignable"],
        false
    );

    // Taken from the profile, the role goes; the account's stays.
    let taken = app
        .delete(
            &format!("{bobs}/moderator?profile={}", bob.profile_id),
            &boss.auth,
        )
        .await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);
    // Taking the account's own role leaves profiles' alone.
    app.put(
        &format!("{bobs}/moderator"),
        &boss.auth,
        json!({ "profile": org }),
    )
    .await;
    let own = app
        .delete(&format!("{bobs}/premium?account_only=true"), &boss.auth)
        .await;
    assert_eq!(own.status, StatusCode::NO_CONTENT, "{}", own.body);
    act_as(&app, &bob, org).await;
    assert_eq!(roles(&app, &bob).await, ["moderator", "member"]);

    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    let first = &audit["items"].as_array().unwrap().last().unwrap()["details"];
    assert_eq!(first["profile"], bob.profile_id.to_string());
}

/// Only role assigners give profiles roles, and only to a profile of the
/// account named: a guest is refused, a member too, another account's
/// profile or a group is no profile of it, and an assigner without
/// Studio's users part can't give staff roles.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_roles_are_given_by_assigners_to_the_accounts_profiles(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bob = app.member("bob").await;
    let cy = app.member("cyd").await;
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);
    let on_bob = json!({ "profile": bob.profile_id });

    assert_eq!(
        app.put(&format!("{bobs}/premium"), &Auth::None, on_bob.clone())
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.put(&format!("{bobs}/premium"), &cy.auth, on_bob.clone())
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        app.delete(
            &format!("{bobs}/premium?profile={}", bob.profile_id),
            &cy.auth
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    // Cy's profile isn't Bob's.
    let wrong = app
        .put(
            &format!("{bobs}/premium"),
            &boss.auth,
            json!({ "profile": cy.profile_id }),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND, "{}", wrong.body);
    let wrong = app
        .delete(
            &format!("{bobs}/premium?profile={}", cy.profile_id),
            &boss.auth,
        )
        .await;
    assert_eq!(wrong.status, StatusCode::NOT_FOUND, "{}", wrong.body);
    // A group of Bob's holds no member roles.
    let group = Id::from_raw(9_000_001);
    sqlx::query(
        "INSERT INTO profiles (id, account_id, kind, display_name) VALUES ($1, $2, 'group', 'G')",
    )
    .bind(group.get())
    .bind(bob.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    let refused = app
        .put(
            &format!("{bobs}/premium"),
            &boss.auth,
            json!({ "profile": group }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.body);
    // `account` follows from acting as no profile: not given.
    let derived = app
        .put(&format!("{bobs}/account"), &boss.auth, on_bob.clone())
        .await;
    assert_eq!(derived.code(), Some("invalid_input"), "{}", derived.body);

    // A moderator the site lets assign roles, through the moderator role
    // of the profile she acts as, gives premium to a profile, not
    // moderator: that needs Studio's users part.
    let dee = app.member("deb").await;
    app.grant_profile(dee.profile_id, "moderator").await;
    app.put(
        "/api/v1/admin/roles/moderator/permissions/admin.assign_roles",
        &boss.auth,
        json!({ "allowed": true }),
    )
    .await;
    app.confirm(&dee).await;
    let given = app
        .put(&format!("{bobs}/premium"), &dee.auth, on_bob.clone())
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    let staff = app
        .put(&format!("{bobs}/moderator"), &dee.auth, on_bob.clone())
        .await;
    assert_eq!(
        (staff.status, staff.code()),
        (StatusCode::FORBIDDEN, Some("staff_role"))
    );
    // Nobody takes their own admin role from one of their profiles either.
    let own = app
        .delete(
            &format!(
                "/api/v1/admin/accounts/{}/roles/admin?profile={}",
                boss.account_id, boss.profile_id
            ),
            &boss.auth,
        )
        .await;
    assert_eq!(
        (own.status, own.code()),
        (StatusCode::FORBIDDEN, Some("own_admin_role"))
    );
}

/// The last permanent admin is counted across profiles: Bob, admin
/// through one profile alone, keeps it once the boss gives up hers, and a
/// profile's role ending soon is reminded about once, naming the profile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_admin_and_reminders_go_by_profile(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bob = app.member("bob").await;
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);
    let given = app
        .put(
            &format!("{bobs}/admin"),
            &boss.auth,
            json!({ "profile": bob.profile_id }),
        )
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    // With Bob's profile a permanent admin, the boss's account role may go.
    una_acl::revoke_role(app.state().db(), boss.account_id, "admin")
        .await
        .unwrap();
    // Now Bob's profile is the last: no end date, and no taking it.
    let soon = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    let ending = app
        .put(
            &format!("{bobs}/admin"),
            &boss.auth,
            json!({ "profile": bob.profile_id, "expires_at": soon }),
        )
        .await;
    assert_eq!(ending.code(), Some("last_admin"), "{}", ending.body);
    let taken = app
        .delete(
            &format!("{bobs}/admin?profile={}", bob.profile_id),
            &boss.auth,
        )
        .await;
    assert_eq!(taken.code(), Some("last_admin"), "{}", taken.body);

    // A profile's premium ends within the notice days: Bob is told once,
    // of that profile.
    let soon = (chrono::Utc::now() + chrono::Duration::days(3)).to_rfc3339();
    app.put(
        &format!("{bobs}/premium"),
        &boss.auth,
        json!({ "profile": bob.profile_id, "expires_at": soon }),
    )
    .await;
    for _ in 0..2 {
        una_kernel::Job::run(una_admin::RemindExpiring, app.state().clone())
            .await
            .unwrap();
    }
    let reminders: Vec<_> = app
        .emails()
        .await
        .into_iter()
        .filter(|e| e.subject.contains("ends soon"))
        .collect();
    assert_eq!(reminders.len(), 1, "{reminders:?}");
    assert_eq!(reminders[0].to, "bob@example.com");
    assert!(
        reminders[0].subject.contains("your profile bob"),
        "{}",
        reminders[0].subject
    );
}

/// An account acting as no profile holds `account` (UNA's level 2) in
/// place of `member`, with its own roles: it may make a profile, and
/// nothing that needs one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_acting_as_no_profile_holds_account(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bob = app.member("bob").await;
    sqlx::query("UPDATE sessions SET active_profile_id = NULL WHERE account_id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(roles(&app, &bob).await, ["account"]);
    let held = permissions(&app, &bob).await;
    assert!(
        held.contains(&"identity.profiles.create".to_owned()),
        "{held:?}"
    );
    assert!(
        !held.contains(&"identity.profiles.edit_any".to_owned()),
        "{held:?}"
    );
    // The account's own roles hold here too; its profiles' don't.
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);
    app.put(&format!("{bobs}/premium"), &boss.auth, json!({}))
        .await;
    app.put(
        &format!("{bobs}/moderator"),
        &boss.auth,
        json!({ "profile": bob.profile_id }),
    )
    .await;
    assert_eq!(roles(&app, &bob).await, ["premium", "account"]);
}

/// A profile's roles changed by SQL, outside the API, reach the sessions
/// kept in memory: the triggers on `profile_roles` tell every server.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_role_changed_by_sql_reaches_the_session(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bob = app.member("bob").await;
    // Cached.
    assert_eq!(roles(&app, &bob).await, ["member"]);
    sqlx::query("INSERT INTO profile_roles (profile_id, role) VALUES ($1, 'premium')")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);
    // Ended by hand.
    sqlx::query(
        "UPDATE profile_roles SET expires_at = now() - interval '1 second' WHERE profile_id = $1",
    )
    .bind(bob.profile_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(roles(&app, &bob).await, ["member"]);
    sqlx::query("UPDATE profile_roles SET expires_at = NULL WHERE profile_id = $1")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);
    sqlx::query("DELETE FROM profile_roles WHERE profile_id = $1")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(roles(&app, &bob).await, ["member"]);
    // The row's account is the profile's, whatever an insert says.
    sqlx::query(
        "INSERT INTO profile_roles (profile_id, account_id, role) VALUES ($1, $2, 'premium')",
    )
    .bind(bob.profile_id.get())
    .bind(boss.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    let account: i64 =
        sqlx::query_scalar("SELECT account_id FROM profile_roles WHERE profile_id = $1")
            .bind(bob.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(account, bob.account_id.get());
}

/// Taking a role from an account without naming a profile takes it from
/// the account and from every profile of it, as it did before roles were
/// held by profiles: a moderator the upgrade left on each of his profiles
/// is demoted by the request a client of the last release makes.
/// `account_only` takes the account's own grant alone; naming a profile
/// too is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn revoking_without_a_profile_takes_the_role_everywhere(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bob = app.member("bob").await;
    let org = organization(&app, &bob, "bobs_bakery").await;
    let bobs = format!("/api/v1/admin/accounts/{}/roles", bob.account_id);
    // As the upgrade leaves a moderator, and premium given to the account
    // and one profile.
    sqlx::query(
        "INSERT INTO profile_roles (profile_id, role) VALUES
           ($1, 'moderator'), ($2, 'moderator'), ($1, 'premium')",
    )
    .bind(bob.profile_id.get())
    .bind(org.get())
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO account_roles (account_id, role) VALUES ($1, 'premium')")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(roles(&app, &bob).await, ["moderator", "premium", "member"]);

    let both = app
        .delete(
            &format!(
                "{bobs}/moderator?profile={}&account_only=true",
                bob.profile_id
            ),
            &boss.auth,
        )
        .await;
    assert_eq!(both.code(), Some("invalid_input"), "{}", both.body);
    let taken = app.delete(&format!("{bobs}/moderator"), &boss.auth).await;
    assert_eq!(taken.status, StatusCode::NO_CONTENT, "{}", taken.body);
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);
    act_as(&app, &bob, org).await;
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);

    // The account's own premium goes; his person's stays.
    let own = app
        .delete(&format!("{bobs}/premium?account_only=true"), &boss.auth)
        .await;
    assert_eq!(own.status, StatusCode::NO_CONTENT, "{}", own.body);
    assert_eq!(roles(&app, &bob).await, ["member"]);
    act_as(&app, &bob, bob.profile_id).await;
    assert_eq!(roles(&app, &bob).await, ["premium", "member"]);

    let audit = app.get("/api/v1/admin/audit", &boss.auth).await.body;
    let items = audit["items"].as_array().unwrap();
    let revokes: Vec<&Value> = items
        .iter()
        .filter(|i| i["action"] == "role.revoke")
        .map(|i| &i["details"])
        .collect();
    assert_eq!(revokes.len(), 2, "{audit}");
    assert_eq!(revokes[1]["account_only"], false);
    assert_eq!(revokes[0]["account_only"], true);
}

/// Quotas are counted per account, whichever profile acts: a person
/// can't multiply one by making profiles and switching between them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_quota_is_shared_by_an_accounts_profiles(pool: PgPool) {
    let (app, _boss) = app(&pool).await;
    let acl = app.state().ext::<una_acl::Acl>();
    acl.set_grant(
        app.state().db(),
        "member",
        "identity.profiles.create",
        Some(una_acl::Grant {
            allowed: true,
            quota: Some(una_kernel::Quota {
                count: 2,
                period_secs: 3600,
            }),
        }),
    )
    .await
    .unwrap();
    app.sync().await;
    let bob = app.member("bob").await;
    let first = organization(&app, &bob, "first_org").await;
    act_as(&app, &bob, first).await;
    let second = organization(&app, &bob, "second_org").await;
    act_as(&app, &bob, second).await;
    let third = app
        .post(
            "/api/v1/profiles",
            &bob.auth,
            json!({ "kind": "organization", "display_name": "third", "handle": "third_org" }),
        )
        .await;
    assert_eq!(
        third.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        third.body
    );
    // Another person's count is their own.
    let cy = app.member("cyd").await;
    organization(&app, &cy, "cyds_org").await;
}

/// The mails about a role, given and ending soon, that `member` got when
/// `change` happened to the account while they waited: to whom each went.
async fn told_after(
    app: &TestApp,
    pool: &PgPool,
    boss: &Member,
    member: &Member,
    before: &'static str,
    change: &'static str,
) -> Vec<String> {
    let run = async |sql: &'static str| {
        sqlx::query(sql)
            .bind(member.account_id.get())
            .execute(pool)
            .await
            .unwrap();
        app.sync().await;
    };
    run(before).await;
    let sent = app.emails().await.len();
    sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ('mail.send')")
        .execute(pool)
        .await
        .unwrap();
    let soon = (chrono::Utc::now() + chrono::Duration::days(2)).to_rfc3339();
    for holder in [
        json!({ "expires_at": soon }),
        json!({ "expires_at": soon, "profile": member.profile_id }),
    ] {
        app.put(
            &format!("/api/v1/admin/accounts/{}/roles/premium", member.account_id),
            &boss.auth,
            holder,
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    }
    una_kernel::Job::run(una_admin::RemindExpiring, app.state().clone())
        .await
        .unwrap();
    run(change).await;
    sqlx::query("DELETE FROM paused_job_kinds")
        .execute(pool)
        .await
        .unwrap();
    let emails = app.emails().await;
    emails[sent..].iter().map(|e| e.to.clone()).collect()
}

/// A mail about a role names the member's roles and profiles, so it goes to
/// the address the account has when it's sent, not to one given up while it
/// waited, and not at all once the account is deleted. An account whose
/// address isn't confirmed yet is told as well.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn mails_about_roles_follow_the_account(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let (bob, cyd, dan) = (
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
    );
    const AS_IT_IS: &str = "UPDATE accounts SET locale = locale WHERE id = $1";
    assert_eq!(
        told_after(
            &app,
            &pool,
            &boss,
            &bob,
            AS_IT_IS,
            "UPDATE accounts SET email = 'bob@new.example' WHERE id = $1",
        )
        .await,
        ["bob@new.example"; 4]
    );
    assert_eq!(
        told_after(
            &app,
            &pool,
            &boss,
            &cyd,
            AS_IT_IS,
            "UPDATE accounts SET status = 'deleted' WHERE id = $1",
        )
        .await,
        Vec::<String>::new()
    );
    assert_eq!(
        told_after(
            &app,
            &pool,
            &boss,
            &dan,
            "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
            AS_IT_IS,
        )
        .await,
        ["dan@example.com"; 4]
    );
}
