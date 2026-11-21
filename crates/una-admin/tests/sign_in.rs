//! The admin's view of the sign-in providers `una.toml` configures.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_admin::AdminSettings;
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
    app.grant(&boss, "admin").await;
    let member = app.member("bob").await;
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            AdminSettings {
                require_two_factor: false,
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
