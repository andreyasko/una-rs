//! The account's own profiles: the people a profile hid from its People,
//! and deleting a profile (docs/web-member-settings.md, gaps 8 and 10).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Id;
use una_identity::events::ProfileDeleted;
use una_testkit::{Auth, Member, TestApp, racing};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![]).await
}

fn handles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["profile"]["handle"].as_str().unwrap().to_owned())
        .collect()
}

/// An organization of `member`'s account, with a handle.
async fn organization(app: &TestApp, member: &Member, handle: &str) -> Id {
    let reply = app
        .post(
            "/api/v1/profiles",
            &member.auth,
            json!({ "kind": "organization", "display_name": "Boats", "handle": handle }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

async fn act_as(app: &TestApp, member: &Member, profile: Id) -> StatusCode {
    app.put(
        "/api/v1/me/active-profile",
        &member.auth,
        json!({ "profile_id": profile }),
    )
    .await
    .status
}

/// A quota counts the profiles made: one refused, for its name or for a
/// handle that's taken, gives its use back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_refused_costs_no_use_of_the_quota(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.member("bob").await;
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "member",
            "identity.profiles.create",
            Some(una_acl::Grant {
                allowed: true,
                quota: Some(una_kernel::Quota {
                    count: 1,
                    period_secs: 0,
                }),
            }),
        )
        .await
        .unwrap();
    let create = async |name: &str, handle: &str| {
        app.post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": name, "handle": handle }),
        )
        .await
    };
    create(" ", "boats")
        .await
        .assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    create("Boats", "bob")
        .await
        .assert_problem(StatusCode::CONFLICT, "handle_taken");
    create("Boats", "boats")
        .await
        .assert_status(StatusCode::CREATED);
    create("Ships", "ships")
        .await
        .assert_problem(StatusCode::FORBIDDEN, "quota_used_up");
}

/// `GET /me/dismissed` pages the people the acting profile hid, newest
/// first, with when; bringing one back takes them off, and nobody else,
/// nor a guest, sees the list.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn dismissed_people_are_listed(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut others = Vec::new();
    for name in ["bob", "cyd", "dan"] {
        let other = app.member(name).await;
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/dismiss", other.profile_id),
                &ana.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
        others.push(other);
    }
    let first = app.get("/api/v1/me/dismissed?limit=2", &ana.auth).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    assert_eq!(handles(&first.body), ["dan", "cyd"]);
    assert!(first.body["items"][0]["since"].is_string());
    let cursor = first.body["next_cursor"].as_str().unwrap();
    let rest = app
        .get(
            &format!("/api/v1/me/dismissed?limit=2&cursor={cursor}"),
            &ana.auth,
        )
        .await;
    assert_eq!(handles(&rest.body), ["bob"]);
    assert!(rest.body["next_cursor"].is_null());

    let back = app
        .delete(
            &format!("/api/v1/profiles/{}/dismiss", others[2].profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(back.status, StatusCode::NO_CONTENT);
    let all = app.get("/api/v1/me/dismissed", &ana.auth).await;
    assert_eq!(handles(&all.body), ["cyd", "bob"]);

    assert_eq!(
        app.get("/api/v1/me/dismissed", &others[0].auth).await.body["items"],
        json!([])
    );
    assert_eq!(
        app.get("/api/v1/me/dismissed", &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Deleting a profile asks for a guest to sign in, for a confirmation in
/// the last ten minutes, and for a profile of the viewer's own account;
/// the account's last profile isn't deleted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_a_profile_is_refused(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let org = organization(&app, &ana, "boats").await;
    let delete = |id: Id| format!("/api/v1/profiles/{id}");

    let guest = app.delete(&delete(org), &Auth::None).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    let unconfirmed = app.delete(&delete(org), &ana.auth).await;
    unconfirmed.assert_problem(StatusCode::FORBIDDEN, "confirmation_required");

    // Another account's profile isn't there for bob, confirmed or not.
    app.confirm(&bob).await;
    for id in [org, ana.profile_id] {
        let theirs = app.delete(&delete(id), &bob.auth).await;
        assert_eq!(theirs.status, StatusCode::NOT_FOUND, "{}", theirs.body);
    }
    // Bob's own only profile: delete the account instead.
    let last = app.delete(&delete(bob.profile_id), &bob.auth).await;
    last.assert_problem(StatusCode::CONFLICT, "last_profile");
    let unknown = app.delete(&delete(Id::from_raw(42)), &bob.auth).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    // Nothing changed.
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["profiles"].as_array().unwrap().len(), 2);
}

/// A profile that holds the site's last permanent `admin` grant stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_admin_keeps_their_profile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let org = organization(&app, &ana, "boats").await;
    app.grant_profile(org, "admin").await;
    app.confirm(&ana).await;
    let refused = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    refused.assert_problem(StatusCode::CONFLICT, "last_admin");

    // With another admin it goes, and its grant with it.
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    let deleted = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    let grants: i64 =
        sqlx::query_scalar("SELECT count(*) FROM profile_roles WHERE profile_id = $1")
            .bind(org.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(grants, 0);
}

/// A deleted profile is gone at once: from `/me`, from its page for
/// everyone (its owner too), from being acted as; a session acting as it
/// acts as the account's person. Its handle stays taken, its fields go,
/// it no longer counts toward the account's profiles, the deletion is in
/// the audit log and other modules hear of it once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_profile_is_gone(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let org = organization(&app, &ana, "boats").await;
    assert!(act_as(&app, &ana, org).await.is_success());
    app.confirm(&ana).await;

    let deleted = app
        .delete(
            &format!("/api/v1/profiles/{org}?delete_content=true"),
            &ana.auth,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    let again = app
        .delete(&format!("/api/v1/profiles/{org}"), &ana.auth)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);

    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["active_profile_id"], json!(ana.profile_id));
    let profiles: Vec<&Value> = me.body["profiles"].as_array().unwrap().iter().collect();
    assert_eq!(profiles.len(), 1, "{profiles:?}");
    for viewer in [&ana.auth, &bob.auth, &Auth::None] {
        let page = app.get(&format!("/api/v1/profiles/{org}"), viewer).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{}", page.body);
    }
    let edit = app
        .patch(
            &format!("/api/v1/profiles/{org}"),
            &ana.auth,
            json!({ "display_name": "Back" }),
        )
        .await;
    assert_eq!(edit.status, StatusCode::NOT_FOUND);
    assert_eq!(act_as(&app, &ana, org).await, StatusCode::NOT_FOUND);

    // Its handle stays taken, as a deleted account's does.
    let taken = app
        .post(
            "/api/v1/profiles",
            &bob.auth,
            json!({ "kind": "organization", "display_name": "Boats", "handle": "boats" }),
        )
        .await;
    assert_eq!(taken.code(), Some("handle_taken"), "{}", taken.body);

    // It no longer counts: the account may make as many as before.
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_identity::IdentitySettings {
                max_profiles_per_account: 2,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    organization(&app, &ana, "sails").await;

    let audit: (String, Value) =
        sqlx::query_as("SELECT action, details FROM admin_audit WHERE subject_profile_id = $1")
            .bind(org.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audit.0, "profile.delete");
    assert_eq!(audit.1["delete_content"], json!(true));
    let told = app.published::<ProfileDeleted>().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].profile_id, org);
    assert!(told[0].delete_content);
}

/// Deleting the account tells other modules of each of its profiles, with
/// whether what they wrote goes too, and of a profile deleted before when
/// it does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_the_account_tells_of_its_profiles(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let gone = organization(&app, &ana, "boats").await;
    let kept = organization(&app, &ana, "sails").await;
    app.confirm(&ana).await;
    let deleted = app
        .delete(&format!("/api/v1/profiles/{gone}"), &ana.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    let reply = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase", "delete_content": true }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    let told = app.published::<ProfileDeleted>().await;
    let profiles: Vec<(Id, bool)> = told
        .iter()
        .map(|t| (t.profile_id, t.delete_content))
        .collect();
    assert_eq!(profiles[0], (gone, false), "{told:?}");
    let mut with_account = profiles[1..].to_vec();
    with_account.sort();
    let mut expected = vec![(ana.profile_id, true), (kept, true), (gone, true)];
    expected.sort();
    assert_eq!(with_account, expected);
    // The profile deleted before stays deleted, not merely suspended.
    let status: String = sqlx::query_scalar("SELECT status::text FROM profiles WHERE id = $1")
        .bind(gone.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "deleted");
}

/// A request under way as its account is deleted writes nothing the
/// erasure would miss: no new profile, and no words on the one it had.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_write_that_waited_for_the_deletion_is_refused(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let ana = app.member("ana").await;
    let page = format!("/api/v1/profiles/{}", ana.profile_id);
    let writes = async || {
        tokio::join!(
            app.post(
                "/api/v1/profiles",
                &ana.auth,
                json!({ "kind": "organization", "display_name": "Boats", "handle": "boats" }),
            ),
            app.patch(&page, &ana.auth, json!({ "about": "All about me" })),
        )
    };
    // As the deletion does: the account, then its profiles, in one go.
    let mut deletion = pool.begin().await.unwrap();
    for sql in [
        "UPDATE accounts SET status = 'deleted' WHERE id = $1",
        "UPDATE profiles SET status = 'suspended' WHERE account_id = $1",
    ] {
        sqlx::query(sql)
            .bind(ana.account_id.get())
            .execute(&mut *deletion)
            .await
            .unwrap();
    }
    let ((made, edited), ()) = tokio::join!(writes(), async {
        // Both wait for the deletion's locks.
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                 WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(&pool)
            .await
            .unwrap();
            if waiting >= 2 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        deletion.commit().await.unwrap();
    });
    assert_eq!(made.status, StatusCode::NOT_FOUND, "{}", made.body);
    assert_eq!(edited.status, StatusCode::NOT_FOUND, "{}", edited.body);
    let left: Vec<String> = sqlx::query_scalar("SELECT about FROM profiles WHERE account_id = $1")
        .bind(ana.account_id.get())
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, [""]);
}
