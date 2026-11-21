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
