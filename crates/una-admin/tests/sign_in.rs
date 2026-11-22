//! The admin's view of the sign-in providers `una.toml` configures.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_identity::ExternalProviders;
use una_identity::external::{ProviderSwitches, SignInSettings};
use una_testkit::{Auth, TestApp};

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admins_see_each_provider_and_how_it_went_but_no_secret(pool: PgPool) {
    let app = TestApp::with_config(&pool, vec![Arc::new(una_admin::AdminModule)], |config| {
        config.sections.insert(
            "sign_in".into(),
            json!({
                "allow_private_networks": true,
                "providers": {
                    "google": { "kind": "google", "client_id": "web-client", "client_secret": "google-secret-value" },
                    // Nothing listens there.
                    "down": { "kind": "oidc", "name": "Down", "issuer": "http://127.0.0.1:1", "client_id": "c", "client_secret": "down-secret-value" },
                },
            }),
        );
    })
    .await;
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    let member = app.member("bob").await;
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    let path = "/api/v1/admin/sign-in/providers";
    assert_eq!(
        app.get(path, &Auth::None).await.status,
        StatusCode::UNAUTHORIZED
    );
    let denied = app.get(path, &member.auth).await;
    assert_eq!(
        (denied.status, denied.code()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );

    let listed = app.get(path, &boss.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(
        listed.body,
        json!([
            { "id": "down", "kind": "oidc", "name": "Down", "enabled": true, "metadata_fetched": false, "keys_fetched": false, "last_error": null },
            { "id": "google", "kind": "google", "name": "Google", "enabled": true, "metadata_fetched": false, "keys_fetched": false, "last_error": null },
        ])
    );

    // A provider that can't be reached says so; one switched off says that.
    state
        .ext::<ExternalProviders>()
        .metadata("down")
        .await
        .unwrap_err();
    state
        .settings()
        .update(
            state.db(),
            SignInSettings {
                providers: [(
                    "google".to_owned(),
                    ProviderSwitches {
                        enabled: false,
                        ..ProviderSwitches::default()
                    },
                )]
                .into(),
                ..SignInSettings::default()
            },
        )
        .await
        .unwrap();
    let listed = app.get(path, &boss.auth).await;
    assert_eq!(listed.body[0]["last_error"], "network");
    assert_eq!(listed.body[1]["enabled"], false);
    let text = listed.body.to_string();
    assert!(
        !text.contains("secret-value") && !text.contains("web-client"),
        "{text}"
    );
}

/// Once a provider is offered and the admin's own account is linked to
/// it, Studio may turn passwords off; switching that provider off as well
/// is refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn passwords_may_go_once_a_provider_is_offered(pool: PgPool) {
    let app = TestApp::with_config(&pool, vec![Arc::new(una_admin::AdminModule)], |config| {
        config.sections.insert(
            "sign_in".into(),
            json!({ "providers": {
                "google": { "kind": "google", "client_id": "web-client", "client_secret": "google-secret-value" },
            } }),
        );
    })
    .await;
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let path = "/api/v1/admin/settings/sign_in";
    let refused = app
        .put(
            path,
            &boss.auth,
            json!({ "password": false, "providers": { "google": { "enabled": false } } }),
        )
        .await;
    assert_eq!(
        (refused.status, refused.body["errors"][0]["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("no_other_way_in")),
        "{}",
        refused.body
    );
    // Offered, but the admin isn't linked to it: they (and every account
    // with only a password) might not get back in.
    let unlinked = app
        .put(path, &boss.auth, json!({ "password": false }))
        .await;
    assert_eq!(
        (unlinked.status, unlinked.body["errors"][0]["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("no_other_way_in")),
        "{}",
        unlinked.body
    );
    sqlx::query(
        "INSERT INTO external_identities (id, account_id, provider, subject) VALUES (1, $1, 'google', 'boss-at-google')",
    )
    .bind(boss.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    let off = app
        .put(path, &boss.auth, json!({ "password": false }))
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    assert!(!state.settings().get::<SignInSettings>().password);
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(discovery.body["sign_in"]["password"], false);
    assert_eq!(discovery.body["sign_in"]["providers"][0]["id"], "google");
}

/// Without a provider offered, Studio can't turn passwords off: nobody
/// could sign in at all. `una admin password-sign-in` still can, and
/// turns them back on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn passwords_stay_on_while_there_is_no_other_way_in(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(una_admin::AdminModule)]).await;
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let path = "/api/v1/admin/settings/sign_in";
    let refused = app
        .put(path, &boss.auth, json!({ "password": false }))
        .await;
    assert_eq!(
        (refused.status, refused.body["errors"][0]["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("no_other_way_in")),
        "{}",
        refused.body
    );
    assert!(state.settings().get::<SignInSettings>().password);
    let kept = app
        .put(
            path,
            &boss.auth,
            json!({ "password": true, "providers": { "google": { "allow_signup": false } } }),
        )
        .await;
    assert_eq!(kept.status, StatusCode::OK, "{}", kept.body);
    assert!(!state.settings().get::<SignInSettings>().providers["google"].allow_signup);
}

/// The staff see which providers an account is linked to (never whom the
/// provider names) and remove a link for its owner, the last way in too:
/// confirmed, audited about the account, with every session of it ended
/// and its address told once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_remove_an_accounts_link(pool: PgPool) {
    let app = TestApp::with_config(&pool, vec![Arc::new(una_admin::AdminModule)], |config| {
        config.sections.insert(
            "sign_in".into(),
            json!({ "providers": {
                "google": { "kind": "google", "client_id": "web-client", "client_secret": "google-secret-value" },
            } }),
        );
    })
    .await;
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    // Ana signs in only through Google, and through a provider the site
    // no longer configures.
    for (id, provider) in [(1, "google"), (2, "gone")] {
        sqlx::query(
            "INSERT INTO external_identities (id, account_id, provider, subject, email, email_verified)
             VALUES ($1, $2, $3, 'subject-at-the-provider', 'ana.private@gmail.example', true)",
        )
        .bind(id)
        .bind(ana.account_id.get())
        .bind(provider)
        .execute(&pool)
        .await
        .unwrap();
    }
    sqlx::query("UPDATE accounts SET password_hash = NULL WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let links = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT provider FROM external_identities WHERE account_id = $1 ORDER BY provider",
        )
        .bind(ana.account_id.get())
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let removals = || async {
        sqlx::query_as::<_, (Option<i64>, String, serde_json::Value, Option<i64>)>(
            "SELECT account_id, target, details, subject_account_id FROM admin_audit
             WHERE action = 'external_identity.remove' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let told = || async {
        app.emails()
            .await
            .into_iter()
            .filter(|e| e.to == "ana@example.com" && e.subject.starts_with("A way to sign in"))
            .map(|e| e.body)
            .collect::<Vec<_>>()
    };

    let list = format!(
        "/api/v1/admin/accounts/{}/external-identities",
        ana.account_id
    );
    let google = format!("{list}/google");
    for path in [&list, &google] {
        let method = if path == &list {
            axum::http::Method::GET
        } else {
            axum::http::Method::DELETE
        };
        let guest = app.call(method.clone(), path, &Auth::None, None).await;
        assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "{path}");
        // Another member, and the account's owner herself: not the staff.
        for auth in [&bob.auth, &ana.auth] {
            let denied = app.call(method.clone(), path, auth, None).await;
            assert_eq!(
                (denied.status, denied.code()),
                (StatusCode::FORBIDDEN, Some("permission_denied")),
                "{path}: {}",
                denied.body
            );
        }
    }

    let listed = app.get(&list, &boss.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(listed.body[0]["provider"], "gone", "{}", listed.body);
    assert_eq!(listed.body[0]["offered"], false);
    assert_eq!(listed.body[1]["provider"], "google");
    assert_eq!(listed.body[1]["name"], "Google");
    assert_eq!(listed.body[1]["offered"], true);
    // Google verified an address that isn't the account's.
    assert_eq!(listed.body[1]["vouches"], false);
    // Neither whom the provider names, nor the address it gave, nor when
    // she linked it or last signed in through it.
    assert_eq!(
        listed.body[1],
        json!({ "provider": "google", "name": "Google", "kind": "google", "offered": true, "vouches": false })
    );
    let text = listed.body.to_string();
    assert!(
        !text.contains("subject-at-the-provider")
            && !text.contains("ana.private")
            && !text.contains("_at"),
        "{text}"
    );
    let nobody = app
        .get("/api/v1/admin/accounts/1/external-identities", &boss.auth)
        .await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND, "{}", nobody.body);

    // A change: the admin confirms it's them first.
    let unconfirmed = app.delete(&google, &boss.auth).await;
    assert_eq!(
        (unconfirmed.status, unconfirmed.code()),
        (StatusCode::FORBIDDEN, Some("confirmation_required")),
        "{}",
        unconfirmed.body
    );
    assert_eq!(links().await, ["gone", "google"]);
    assert!(removals().await.is_empty());
    app.confirm(&boss).await;
    for missing in [
        format!("{list}/okta"),
        format!(
            "/api/v1/admin/accounts/{}/external-identities/google",
            bob.account_id
        ),
        "/api/v1/admin/accounts/1/external-identities/google".to_owned(),
    ] {
        let reply = app.delete(&missing, &boss.auth).await;
        assert_eq!(
            reply.status,
            StatusCode::NOT_FOUND,
            "{missing}: {}",
            reply.body
        );
    }
    assert!(removals().await.is_empty());
    assert!(told().await.is_empty());

    // The last way in goes too, and the record says so.
    let removed = app.delete(&google, &boss.auth).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    assert_eq!(links().await, ["gone"]);
    assert_eq!(
        removals().await,
        [(
            Some(boss.account_id.get()),
            ana.account_id.to_string(),
            json!({ "provider": "google", "last_way_in": true }),
            Some(ana.account_id.get()),
        )]
    );
    // Her sessions end; the admin's don't.
    let ended = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(ended.status, StatusCode::UNAUTHORIZED, "{}", ended.body);
    assert_eq!(
        app.get("/api/v1/me", &boss.auth).await.status,
        StatusCode::OK
    );
    let mails = told().await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert!(
        mails[0].contains("Google") && mails[0].contains("administrators"),
        "{}",
        mails[0]
    );

    // Gone: a second removal finds nothing, records nothing, mails nothing.
    let again = app.delete(&google, &boss.auth).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND, "{}", again.body);
    // A link that was no way in: nothing else was either.
    let removed = app.delete(&format!("{list}/gone"), &boss.auth).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let recorded = removals().await;
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert_eq!(recorded[1].2["provider"], "gone");
    assert_eq!(told().await.len(), 2);
}
