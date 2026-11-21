//! The audit log as Studio reads it: filtered on the server by action,
//! actor, subject and time on keyset pages, and refused to everyone
//! without the part of Studio that opens it; written in the transaction
//! of the change it records; its retention and the elevation window are
//! owners' settings (docs/access-model.md, A6).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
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

fn actions(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap().to_owned())
        .collect()
}

async fn audit(app: &TestApp, auth: &Auth, query: &str) -> Value {
    let reply = app.get(&format!("/api/v1/admin/audit?{query}"), auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{query}: {}", reply.body);
    reply.body
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_log_is_filtered_on_the_server(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    // A time range reads ids, stamped by the server's clock, and decides by
    // `created_at`, the database's: as on a server, the two agree here.
    app.clock.set(chrono::Utc::now());
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for (who, role) in [(&ana, "premium"), (&bob, "premium")] {
        let reply = app
            .put(
                &format!("/api/v1/admin/accounts/{}/roles/{role}", who.account_id),
                &boss.auth,
                json!({}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    let revoked = app
        .delete(
            &format!("/api/v1/admin/accounts/{}/roles/premium", ana.account_id),
            &boss.auth,
        )
        .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let set = app
        .put(
            "/api/v1/admin/settings/roles",
            &boss.auth,
            json!({ "expiry_notice_days": 5 }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);

    let all = audit(&app, &boss.auth, "").await;
    assert_eq!(
        actions(&all),
        ["settings.update", "role.revoke", "role.grant", "role.grant"]
    );
    // A whole action, and a family by the part before its first dot.
    assert_eq!(
        actions(&audit(&app, &boss.auth, "action=role.grant").await),
        ["role.grant", "role.grant"]
    );
    assert_eq!(
        actions(&audit(&app, &boss.auth, "action=role").await),
        ["role.revoke", "role.grant", "role.grant"]
    );
    assert_eq!(
        actions(&audit(&app, &boss.auth, "action=rol").await),
        Vec::<String>::new()
    );
    // Who acted.
    assert_eq!(
        actions(&audit(&app, &boss.auth, &format!("actor={}", boss.account_id)).await).len(),
        4
    );
    assert!(
        actions(&audit(&app, &boss.auth, &format!("actor={}", ana.account_id)).await).is_empty()
    );
    // Whom it is about: everything recorded about ana's account.
    let about = audit(
        &app,
        &boss.auth,
        &format!("subject_account={}", ana.account_id),
    )
    .await;
    // The lookup is recorded first, about her as well (`audit.read`).
    assert_eq!(actions(&about), ["audit.read", "role.revoke", "role.grant"]);
    assert_eq!(about["items"][0]["account_id"], boss.account_id.to_string());
    assert_eq!(
        about["items"][0]["subject_account_id"],
        ana.account_id.to_string()
    );
    assert_eq!(
        actions(
            &audit(
                &app,
                &boss.auth,
                &format!("subject_account={}&action=role.grant", ana.account_id)
            )
            .await
        ),
        ["role.grant"]
    );
    // A time range, which keeps the keyset.
    let newest = all["items"][0]["created_at"].as_str().unwrap();
    let until = format!("until={}", urlencode(newest));
    assert_eq!(
        actions(&audit(&app, &boss.auth, &until).await),
        ["role.revoke", "role.grant", "role.grant"],
        "until is before that moment"
    );
    let since = format!("since={}", urlencode(newest));
    assert_eq!(
        actions(&audit(&app, &boss.auth, &since).await),
        ["audit.read", "audit.read", "settings.update"],
        "the two lookups above, then the newest change"
    );
    let future = audit(&app, &boss.auth, "since=2100-01-01T00:00:00Z").await;
    assert!(actions(&future).is_empty());

    // Pages keep the filters through the cursor.
    let first = audit(&app, &boss.auth, "action=role&limit=2").await;
    assert_eq!(actions(&first), ["role.revoke", "role.grant"]);
    let cursor = first["next_cursor"].as_str().unwrap();
    let second = audit(
        &app,
        &boss.auth,
        &format!("action=role&limit=2&cursor={cursor}"),
    )
    .await;
    assert_eq!(actions(&second), ["role.grant"]);
    assert!(second["next_cursor"].is_null());

    // What it refuses.
    for bad in [
        "action=Role",
        "action=role%25",
        "subject_account=1&subject_item=2",
        "since=2026-02-01T00:00:00Z&until=2026-01-01T00:00:00Z",
    ] {
        let reply = app
            .get(&format!("/api/v1/admin/audit?{bad}"), &boss.auth)
            .await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad}: {}",
            reply.body
        );
    }
}

fn urlencode(s: &str) -> String {
    s.replace(':', "%3A").replace('+', "%2B")
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_its_part_of_studio_reads_the_log(pool: PgPool) {
    let (app, _boss) = app(&pool).await;
    let guest = app.get("/api/v1/admin/audit", &Auth::None).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let member = app.member("ana").await;
    let reply = app
        .get(
            &format!("/api/v1/admin/audit?subject_account={}", member.account_id),
            &member.auth,
        )
        .await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    // Nor a moderator: member staff hold no part of Studio.
    let moe = app.member("moe").await;
    app.grant(&moe, "moderator").await;
    let reply = app.get("/api/v1/admin/audit", &moe.auth).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_whose_record_fails_doesnt_commit(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    // Break the log: every insert fails from here on.
    for statement in [
        "CREATE FUNCTION refuse_audit() RETURNS trigger LANGUAGE plpgsql AS
         $$ BEGIN RAISE EXCEPTION 'no audit'; END $$",
        "CREATE TRIGGER refuse_audit BEFORE INSERT ON admin_audit
         FOR EACH ROW EXECUTE FUNCTION refuse_audit()",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let reply = app
        .put(
            &format!("/api/v1/admin/accounts/{}/roles/premium", ana.account_id),
            &boss.auth,
            json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    let reply = app
        .put(
            "/api/v1/admin/settings/roles",
            &boss.auth,
            json!({ "expiry_notice_days": 9 }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::INTERNAL_SERVER_ERROR);
    let roles: i64 = sqlx::query_scalar("SELECT count(*) FROM account_roles WHERE account_id = $1")
        .bind(ana.account_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(roles, 0, "the grant rolled back with its record");
    let stored: Option<Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'roles'")
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert!(
        stored.as_ref().is_none_or(|v| v["expiry_notice_days"] != 9),
        "{stored:?}"
    );
    assert_eq!(
        app.state()
            .settings()
            .get::<una_admin::RoleSettings>()
            .expiry_notice_days,
        3
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn retention_and_elevations_are_the_owners_settings(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let operator = app.member("oper").await;
    app.grant_studio(&operator, "operator").await;
    app.confirm(&operator).await;
    let listed = app.get("/api/v1/admin/settings", &operator.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    let keys: Vec<&str> = listed
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["key"].as_str().unwrap())
        .collect();
    for owners in ["studio", "audit", "elevation"] {
        assert!(!keys.contains(&owners), "{owners} in {keys:?}");
        let reply = app
            .put(
                &format!("/api/v1/admin/settings/{owners}"),
                &operator.auth,
                json!({}),
            )
            .await;
        assert_eq!(
            reply.code(),
            Some("owners_only"),
            "{owners}: {}",
            reply.body
        );
    }

    let short = app
        .put(
            "/api/v1/admin/settings/audit",
            &boss.auth,
            json!({ "retention_days": 7 }),
        )
        .await;
    assert_eq!(
        short.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        short.body
    );
    let set = app
        .put(
            "/api/v1/admin/settings/audit",
            &boss.auth,
            json!({ "retention_days": 90 }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let days: i32 = sqlx::query_scalar("SELECT audit_retention_days()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        days, 400,
        "shortened, the retention keeps what 400 days promised until they pass"
    );
    let logged: Vec<i32> =
        sqlx::query_scalar("SELECT days FROM audit_retention_log ORDER BY set_at")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        logged,
        [400, 90],
        "the database records what the owners set"
    );
    let set = app
        .put(
            "/api/v1/admin/settings/elevation",
            &boss.auth,
            json!({ "minutes": 5, "reasons": ["Legal request", "Abuse report"] }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let changes = audit(&app, &boss.auth, "action=settings").await;
    let targets: Vec<&str> = changes["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["target"].as_str().unwrap())
        .collect();
    assert_eq!(targets, ["elevation", "audit"]);
}

/// A sensitive permission is the owners' to give, never to a role every
/// visitor or member holds, and it reaches a new role by a copy only as a
/// grant: by an owner, recorded as copied and mailed to the owners.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sensitive_grants_are_owners_and_a_copy_is_one(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let sensitive = "identity.profiles.view_restricted";
    let grant = |role: &str| format!("/api/v1/admin/roles/{role}/permissions/{sensitive}");
    let allowed = json!({ "allowed": true });

    for broad in ["guest", "account", "member"] {
        let reply = app.put(&grant(broad), &boss.auth, allowed.clone()).await;
        assert_eq!(
            reply.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{broad}: {}",
            reply.body
        );
        assert!(
            reply.body.to_string().contains("sensitive_role"),
            "{}",
            reply.body
        );
    }
    let operator = app.member("oper").await;
    app.grant_studio(&operator, "operator").await;
    app.confirm(&operator).await;
    let reply = app
        .put(&grant("moderator"), &operator.auth, allowed.clone())
        .await;
    assert_eq!(reply.code(), Some("owners_only"), "{}", reply.body);
    // Taking it away is anyone's with the part of Studio.
    let reply = app
        .put(
            &grant("moderator"),
            &operator.auth,
            json!({ "allowed": false }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);

    let reply = app.put(&grant("moderator"), &boss.auth, allowed).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    let mailed = |emails: &[una_mail::SentEmail]| {
        emails
            .iter()
            .filter(|e| e.to == "boss@example.com" && e.body.contains(sensitive))
            .count()
    };
    assert_eq!(mailed(&app.emails().await), 1);

    let copy = |key: &str| json!({ "key": key, "title": "Helper", "copy_from": "moderator" });
    let refused = app
        .post("/api/v1/admin/roles", &operator.auth, copy("helper"))
        .await;
    assert_eq!(refused.code(), Some("owners_only"), "{}", refused.body);
    let created = app
        .post("/api/v1/admin/roles", &boss.auth, copy("helper"))
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.body);
    assert_eq!(mailed(&app.emails().await), 2, "the copy is mailed too");
    let made = audit(&app, &boss.auth, "action=role.create").await;
    assert_eq!(made["items"].as_array().unwrap().len(), 1, "{made}");
    assert_eq!(
        made["items"][0]["details"]["sensitive_copied"],
        json!([sensitive])
    );
}

/// A role holding a sensitive permission is handed out by owners only,
/// as the permission is: someone who may assign roles gives it neither to
/// another account nor to their own, and an owner's grant is recorded
/// with what it reaches and mailed to every owner, naming the new holder.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_role_reaching_private_data_is_given_by_owners(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let sensitive = "identity.profiles.view_restricted";
    let made = app
        .post(
            "/api/v1/admin/roles",
            &boss.auth,
            json!({ "key": "investigator", "title": "Investigator" }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    for permission in [sensitive, "admin.assign_roles"] {
        let role = if permission == sensitive {
            "investigator"
        } else {
            "moderator"
        };
        let reply = app
            .put(
                &format!("/api/v1/admin/roles/{role}/permissions/{permission}"),
                &boss.auth,
                json!({ "allowed": true }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    }
    let (mia, bob) = (app.member("mia").await, app.member("bob").await);
    app.grant(&mia, "moderator").await;
    app.confirm(&mia).await;
    let give =
        |to: &Member, role: &str| format!("/api/v1/admin/accounts/{}/roles/{role}", to.account_id);
    for to in [&mia, &bob] {
        let refused = app
            .put(&give(to, "investigator"), &mia.auth, json!({}))
            .await;
        assert_eq!(refused.code(), Some("owners_only"), "{}", refused.body);
    }
    // Any other role she gives as before.
    let premium = app.put(&give(&bob, "premium"), &mia.auth, json!({})).await;
    assert_eq!(premium.status, StatusCode::NO_CONTENT, "{}", premium.body);

    let before = app.emails().await.len();
    let given = app
        .put(&give(&bob, "investigator"), &boss.auth, json!({}))
        .await;
    assert_eq!(given.status, StatusCode::NO_CONTENT, "{}", given.body);
    app.kernel.run_pending().await.unwrap();
    let emails = app.emails().await;
    let told: Vec<_> = emails[before..]
        .iter()
        .filter(|e| e.to == "boss@example.com")
        .collect();
    assert_eq!(told.len(), 1, "{emails:?}");
    assert!(
        told[0].body.contains("bob") && told[0].body.contains(sensitive),
        "{}",
        told[0].body
    );
    let grants = audit(&app, &boss.auth, "action=role.grant").await;
    let details: Vec<&Value> = grants["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["details"])
        .collect();
    assert_eq!(details.len(), 2, "{grants}");
    assert_eq!(details[0]["role"], "investigator");
    assert_eq!(details[0]["sensitive"], json!([sensitive]));
    assert_eq!(details[1]["sensitive"], json!([]));
}

/// Studio's accounts show others' addresses masked: the whole address is
/// read under an elevation of `identity.accounts.view_email`, and each
/// account on the page is recorded as read, about it. The viewer's own
/// address, and the one searched for, are shown and record nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn others_addresses_are_read_under_an_elevation(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let emails = |page: &Value| -> Vec<(String, bool)> {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| {
                (
                    a["email"].as_str().unwrap().to_owned(),
                    a["email_shown"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    let reads = || async {
        sqlx::query_scalar::<_, Option<i64>>(
            "SELECT subject_account_id FROM admin_audit WHERE action = 'elevation.read' ORDER BY subject_account_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let listed = app.get("/api/v1/admin/accounts", &boss.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(
        emails(&listed.body),
        [
            ("b***@e***.com".to_owned(), false),
            ("a***@e***.com".to_owned(), false),
            ("boss@example.com".to_owned(), true),
        ]
    );
    let found = app
        .get("/api/v1/admin/accounts?q=ana@example.com", &boss.auth)
        .await;
    assert_eq!(emails(&found.body), [("ana@example.com".to_owned(), true)]);
    assert!(reads().await.is_empty());
    // A card is reloaded by its id, masked as the list shows it.
    let reloaded = app
        .get(
            &format!("/api/v1/admin/accounts?id={}", bob.account_id),
            &boss.auth,
        )
        .await;
    assert_eq!(reloaded.status, StatusCode::OK, "{}", reloaded.body);
    assert_eq!(
        emails(&reloaded.body),
        [("b***@e***.com".to_owned(), false)]
    );

    app.elevate(&boss, "admin", "identity.accounts.view_email")
        .await;
    let listed = app.get("/api/v1/admin/accounts", &boss.auth).await;
    assert_eq!(
        emails(&listed.body),
        [
            ("bob@example.com".to_owned(), true),
            ("ana@example.com".to_owned(), true),
            ("boss@example.com".to_owned(), true),
        ]
    );
    let mut expected = vec![Some(ana.account_id.get()), Some(bob.account_id.get())];
    expected.sort();
    assert_eq!(
        reads().await,
        expected,
        "one read of each, not of the viewer"
    );
}

/// Finding whose an address is reads who the person behind it is: the
/// lookup is recorded about the account found, in the same request, and
/// their data access query shows it. An address that matches no one, the
/// viewer's own and a search by handle record nothing; a holder of
/// neither Studio permission is refused and nothing is recorded.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_lookup_by_address_is_recorded(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let lookups = || async {
        sqlx::query_as::<_, (Option<i64>, Option<i64>, Value)>(
            "SELECT account_id, subject_account_id, details FROM admin_audit WHERE action = 'account.lookup'",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    for q in ["nobody@example.com", "boss@example.com", "@ana"] {
        let reply = app
            .get(&format!("/api/v1/admin/accounts?q={q}"), &boss.auth)
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{q}: {}", reply.body);
    }
    assert!(lookups().await.is_empty(), "about nobody else");

    let eve = app.member("eve").await;
    let refused = app
        .get("/api/v1/admin/accounts?q=ana@example.com", &eve.auth)
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert!(lookups().await.is_empty());

    let found = app
        .get("/api/v1/admin/accounts?q=ANA@example.com", &boss.auth)
        .await;
    assert_eq!(found.status, StatusCode::OK, "{}", found.body);
    assert_eq!(found.body["items"][0]["handle"], "ana");
    let recorded = lookups().await;
    assert_eq!(recorded.len(), 1, "{recorded:?}");
    assert_eq!(recorded[0].0, Some(boss.account_id.get()));
    assert_eq!(recorded[0].1, Some(ana.account_id.get()));
    assert_eq!(recorded[0].2["by"], "email");

    let about = audit(
        &app,
        &boss.auth,
        &format!("subject_account={}", ana.account_id),
    )
    .await;
    assert_eq!(actions(&about), ["audit.read", "account.lookup"]);
}
