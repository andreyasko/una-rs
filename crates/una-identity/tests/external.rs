//! Sign-in providers as the server meets them: an issuer stands in on this
//! machine (allowed because the tests set `sign_in.allow_private_networks`)
//! with its own discovery document and keys, and counts what it is asked.
//! Discovery says how people sign in, and a site may turn passwords off.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_db::Db;
use una_identity::IdentitySettings;
use una_identity::external::{ExternalError, ExternalProviders, SignInSettings};
use una_kernel::jose::{JoseError, SigningKey};
use una_kernel::{Config, IdSource, Kernel, KernelOptions, Registry};
use una_testkit::{Auth, TestApp};

/// The stand-in issuer.
#[derive(Default)]
struct Issuer {
    base: Mutex<String>,
    /// What its document names as the issuer; `{base}` is its own URL.
    names: Mutex<String>,
    keys: Mutex<Vec<Value>>,
    metadata_calls: AtomicUsize,
    keys_calls: AtomicUsize,
    /// While set, the keys are answered with a 500.
    keys_fail: std::sync::atomic::AtomicBool,
}

impl Issuer {
    fn metadata_calls(&self) -> usize {
        self.metadata_calls.load(Ordering::SeqCst)
    }

    fn keys_calls(&self) -> usize {
        self.keys_calls.load(Ordering::SeqCst)
    }

    fn publish(&self, key: &Signer) {
        self.keys.lock().unwrap().push(key.jwk.clone());
    }

    /// Publishes `key` saying it signs for `issuer` (`{base}` its URL), as
    /// Microsoft's keys do.
    fn publish_for(&self, key: &Signer, issuer: &str) {
        let base = self.base.lock().unwrap().clone();
        let mut jwk = key.jwk.clone();
        jwk["issuer"] = json!(issuer.replace("{base}", &base));
        self.keys.lock().unwrap().push(jwk);
    }

    fn fail_keys(&self, fail: bool) {
        self.keys_fail.store(fail, Ordering::SeqCst);
    }
}

async fn answer(
    State(issuer): State<Arc<Issuer>>,
    Path(path): Path<String>,
) -> (StatusCode, axum::Json<Value>) {
    let base = issuer.base.lock().unwrap().clone();
    if path.ends_with(".well-known/openid-configuration") {
        issuer.metadata_calls.fetch_add(1, Ordering::SeqCst);
        let names = issuer.names.lock().unwrap().replace("{base}", &base);
        return (
            StatusCode::OK,
            axum::Json(json!({
                "issuer": names,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "jwks_uri": format!("{base}/jwks"),
                "userinfo_endpoint": format!("{base}/userinfo"),
                "id_token_signing_alg_values_supported": ["RS256", "ES256"],
                "code_challenge_methods_supported": ["S256"],
            })),
        );
    }
    if path == "jwks" {
        issuer.keys_calls.fetch_add(1, Ordering::SeqCst);
        // A moment's wait, so callers at once overlap.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if issuer.keys_fail.load(Ordering::SeqCst) {
            return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({})));
        }
        let keys = issuer.keys.lock().unwrap().clone();
        return (StatusCode::OK, axum::Json(json!({ "keys": keys })));
    }
    (StatusCode::NOT_FOUND, axum::Json(json!({})))
}

/// Serves an issuer whose document names `names`; answers it and its URL.
async fn serve(names: &str) -> (Arc<Issuer>, String) {
    let issuer = Arc::new(Issuer::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    *issuer.base.lock().unwrap() = base.clone();
    *issuer.names.lock().unwrap() = names.to_owned();
    let app = Router::new()
        .route("/{*path}", get(answer))
        .with_state(issuer.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (issuer, base)
}

/// An ES256 key and its JWK.
struct Signer {
    kid: String,
    key: SigningKey,
    jwk: Value,
}

fn signer(kid: &str, seed: u8) -> Signer {
    let key = SigningKey::es256_raw(&[seed; 32]).unwrap();
    let point = key.es256_public().unwrap();
    let jwk = json!({
        "kty": "EC", "crv": "P-256", "kid": kid, "use": "sig", "alg": "ES256",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]), "y": URL_SAFE_NO_PAD.encode(&point[33..]),
    });
    Signer {
        kid: kid.to_owned(),
        key,
        jwk,
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Signer {
    fn token(&self, claims: Value) -> String {
        self.key.token(Some(&self.kid), &claims).unwrap()
    }
}

fn id_token(issuer: &str, extra: Value) -> Value {
    let mut claims = json!({
        "iss": issuer, "sub": "person-1", "aud": "web-client", "nonce": "nonce-1",
        "iat": now(), "exp": now() + 300, "email": "ana@example.com", "email_verified": true,
    });
    for (key, value) in extra.as_object().unwrap() {
        claims[key] = value.clone();
    }
    claims
}

async fn app(pool: &PgPool, providers: Value) -> TestApp {
    TestApp::with_config(pool, Vec::new(), |config| {
        config.sections.insert(
            "sign_in".into(),
            json!({ "allow_private_networks": true, "providers": providers }),
        );
    })
    .await
}

fn registry(app: &TestApp) -> Arc<ExternalProviders> {
    app.state().ext::<ExternalProviders>()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_discovery_document_is_fetched_once_and_must_name_its_issuer(pool: PgPool) {
    let (issuer, base) = serve("{base}").await;
    let (liar, liar_base) = serve("https://accounts.google.com").await;
    let app = app(
        &pool,
        json!({
            "idp": { "kind": "oidc", "issuer": base, "client_id": "web-client", "client_secret": "s3cret" },
            "liar": { "kind": "oidc", "issuer": liar_base, "client_id": "web-client", "client_secret": "s3cret" },
        }),
    )
    .await;
    let providers = registry(&app);
    // Nothing is fetched when the server starts.
    assert_eq!(issuer.metadata_calls(), 0);

    let metadata = providers.metadata("idp").await.unwrap();
    assert_eq!(metadata.issuer, base);
    assert_eq!(metadata.token_endpoint, format!("{base}/token"));
    providers.metadata("idp").await.unwrap();
    assert_eq!(issuer.metadata_calls(), 1, "kept, not fetched again");

    let refused = providers.metadata("liar").await.unwrap_err();
    assert!(matches!(refused, ExternalError::WrongIssuer), "{refused:?}");
    // A failure is answered again for a moment, not fetched for each sign-in.
    providers.metadata("liar").await.unwrap_err();
    assert_eq!(liar.metadata_calls(), 1);
    let status = providers.status();
    let liar_status = status.iter().find(|s| s.id == "liar").unwrap();
    assert_eq!(liar_status.last_error, Some("wrong_issuer"));
    assert!(!liar_status.metadata_fetched);
    assert!(
        status
            .iter()
            .find(|s| s.id == "idp")
            .unwrap()
            .metadata_fetched
    );

    assert!(matches!(
        providers.metadata("nobody").await,
        Err(ExternalError::UnknownProvider)
    ));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unknown_key_is_fetched_again_once_a_minute(pool: PgPool) {
    let (issuer, base) = serve("{base}").await;
    let app = app(
        &pool,
        json!({ "idp": { "kind": "oidc", "issuer": base, "client_id": "web-client", "client_secret": "s3cret", "ios_client_id": "ios-client" } }),
    )
    .await;
    let providers = registry(&app);
    let first = signer("k1", 7);
    issuer.publish(&first);

    let claims = providers
        .verify_id_token(
            "idp",
            &first.token(id_token(&base, json!({}))),
            Some("nonce-1"),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(claims.sub.as_deref(), Some("person-1"));
    assert_eq!(claims.all["email"], "ana@example.com");
    assert_eq!(issuer.keys_calls(), 1);
    // Held: the next token is checked with no call.
    providers
        .verify_id_token(
            "idp",
            &first.token(id_token(&base, json!({}))),
            Some("nonce-1"),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(issuer.keys_calls(), 1);

    // The issuer rotates: a token of its new key fetches the keys again.
    let second = signer("k2", 9);
    issuer.publish(&second);
    providers
        .verify_id_token(
            "idp",
            &second.token(id_token(&base, json!({}))),
            Some("nonce-1"),
            now(),
        )
        .await
        .unwrap();
    assert_eq!(issuer.keys_calls(), 2);

    // A key it never had, within the minute: refused, with no call.
    let stranger = signer("k3", 11);
    let refused = providers
        .verify_id_token(
            "idp",
            &stranger.token(id_token(&base, json!({}))),
            Some("nonce-1"),
            now(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, ExternalError::Token(JoseError::UnknownKey)),
        "{refused:?}"
    );
    assert_eq!(issuer.keys_calls(), 2);

    // The claims are held to the request and the site's clients.
    let token = |extra: Value| first.token(id_token(&base, extra));
    let check = |token: String, nonce: &'static str| {
        let providers = providers.clone();
        async move {
            providers
                .verify_id_token("idp", &token, Some(nonce), now())
                .await
        }
    };
    for (token, nonce, code) in [
        (token(json!({})), "another-nonce", "nonce_mismatch"),
        (
            token(json!({ "aud": "someone-else" })),
            "nonce-1",
            "wrong_audience",
        ),
        (
            token(json!({ "aud": ["web-client", "ios-client"], "azp": "x" })),
            "nonce-1",
            "wrong_azp",
        ),
        (
            token(json!({ "aud": ["web-client", "x"], "azp": "web-client" })),
            "nonce-1",
            "wrong_audience",
        ),
        (
            token(json!({ "iss": "https://elsewhere.example" })),
            "nonce-1",
            "wrong_issuer",
        ),
        (token(json!({ "exp": now() - 3600 })), "nonce-1", "expired"),
    ] {
        assert_eq!(check(token, nonce).await.unwrap_err().code(), code);
    }
    // The iOS app's token: aud the app's client.
    check(token(json!({ "aud": "ios-client" })), "nonce-1")
        .await
        .unwrap();
    assert_eq!(issuer.keys_calls(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_microsoft_token_names_its_tenant(pool: PgPool) {
    // Microsoft's shared directory names every tenant's issuer by template.
    let (issuer, base) = serve("{base}/{tenantid}/v2.0").await;
    let app = app(
        &pool,
        json!({
            "work": { "kind": "microsoft", "issuer": format!("{base}/{{tenant}}/v2.0"), "client_id": "web-client", "client_secret": "s3cret", "allowed_tenants": ["tenant-a"] },
            "any": { "kind": "microsoft", "issuer": format!("{base}/{{tenant}}/v2.0"), "client_id": "web-client", "client_secret": "s3cret" },
        }),
    )
    .await;
    let providers = registry(&app);
    let key = signer("k1", 5);
    issuer.publish(&key);
    let token = |tid: &str, iss_tid: &str| {
        key.token(id_token(
            &format!("{base}/{iss_tid}/v2.0"),
            json!({ "tid": tid, "oid": "object-1" }),
        ))
    };
    let verify = |id: &'static str, token: String| {
        let providers = providers.clone();
        async move {
            providers
                .verify_id_token(id, &token, Some("nonce-1"), now())
                .await
        }
    };
    let claims = verify("work", token("tenant-a", "tenant-a")).await.unwrap();
    assert_eq!(claims.all["oid"], "object-1");
    assert_eq!(registry(&app).get("work").unwrap().subject_claim, "oid");
    // Another tenant: refused where tenants are listed, taken where not.
    assert!(matches!(
        verify("work", token("tenant-b", "tenant-b")).await,
        Err(ExternalError::TenantNotAllowed)
    ));
    verify("any", token("tenant-b", "tenant-b")).await.unwrap();
    // An issuer of a tenant other than the token's.
    assert_eq!(
        verify("any", token("tenant-b", "tenant-a"))
            .await
            .unwrap_err()
            .code(),
        "wrong_issuer"
    );
    assert_eq!(issuer.metadata_calls(), 2, "one document per provider");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_provider_the_server_cant_use_stops_the_start(pool: PgPool) {
    let start = |sign_in: Value| {
        let pool = pool.clone();
        async move {
            let mut config = Config::for_tests();
            config.sections.insert("sign_in".into(), sign_in);
            Kernel::new(
                config,
                Registry::build(&una_testkit::core_modules()).unwrap(),
                Db::from_pool(pool),
                KernelOptions {
                    ids: IdSource::Fixed(0),
                    ..KernelOptions::default()
                },
            )
            .await
            .err()
            .map(|e| format!("{e:#}"))
        }
    };
    for (sign_in, says) in [
        (
            json!({ "providers": { "g": { "kind": "google", "client_id": "g" } } }),
            "client_secret",
        ),
        (
            json!({ "providers": { "f": { "kind": "facebook", "client_id": "f", "client_secret": "startup-secret-value" } } }),
            "facebook",
        ),
        (
            json!({ "providers": { "o": { "kind": "oidc", "issuer": "http://idp.example", "client_id": "o", "client_secret": "startup-secret-value" } } }),
            "https",
        ),
        // A secret of digits from the environment arrives as a number.
        (
            json!({ "providers": { "g": { "kind": "google", "client_id": "g", "client_secret": 918273645 } } }),
            "expected text",
        ),
    ] {
        let error = start(sign_in).await.expect("refused");
        assert!(error.contains(says), "{error}");
        assert!(!error.contains("startup-secret-value"), "{error}");
        assert!(!error.contains("918273645"), "{error}");
    }
    assert_eq!(
        start(json!({ "allow_private_networks": true, "providers": { "o": { "kind": "oidc", "issuer": "http://idp.example", "client_id": "o", "client_secret": "s" } } })).await,
        None
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_says_how_people_sign_in(pool: PgPool) {
    let app = app(
        &pool,
        json!({ "idp": { "kind": "oidc", "issuer": "http://127.0.0.1:1", "client_id": "web-client", "client_secret": "s3cret" } }),
    )
    .await;
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(discovery.status, StatusCode::OK);
    let idp = json!({ "id": "idp", "kind": "oidc", "name": "idp", "ios_client_id": null, "android_client_id": null });
    assert_eq!(
        discovery.body["sign_in"],
        json!({ "password": true, "registration": true, "providers": [idp] }),
    );

    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            IdentitySettings {
                allow_registration: false,
                ..IdentitySettings::default()
            },
        )
        .await
        .unwrap();
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(
        discovery.body["sign_in"],
        json!({ "password": true, "registration": false, "providers": [idp] })
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_may_turn_passwords_off(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    // Bea has a second factor: her password sign-in waits for its code.
    let bea = app.member("bea").await;
    sqlx::query(
        "INSERT INTO totp_credentials (account_id, secret_enc, enabled_at) VALUES ($1, 'x', now())",
    )
    .bind(bea.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    let started = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "bea@example.com", "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(
        started.body["status"], "two_factor_required",
        "{}",
        started.body
    );
    let challenge = started.body["challenge"].as_str().unwrap().to_owned();
    let state = app.state();
    state
        .settings()
        .update(
            state.db(),
            SignInSettings {
                password: false,
                ..SignInSettings::default()
            },
        )
        .await
        .unwrap();
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(
        discovery.body["sign_in"],
        json!({ "password": false, "registration": false, "providers": [] })
    );
    for (path, body) in [
        (
            "/api/v1/auth/login",
            json!({ "email": "ana@example.com", "password": "a long passphrase", "client": "native" }),
        ),
        (
            "/api/v1/auth/register",
            json!({ "email": "new@example.com", "password": "a long passphrase", "display_name": "New", "client": "native" }),
        ),
        // A reset that would set a password; without one it recovers the
        // account (`external_sign_in.rs`).
        (
            "/api/v1/auth/password/reset",
            json!({ "token": "x", "password": "another long passphrase" }),
        ),
        // A challenge issued while passwords were on.
        (
            "/api/v1/auth/2fa/verify",
            json!({ "challenge": challenge, "code": "000000" }),
        ),
    ] {
        let refused = app.post(path, &Auth::None, body).await;
        assert_eq!(
            (refused.status, refused.code()),
            (StatusCode::FORBIDDEN, Some("password_sign_in_off")),
            "{path}: {}",
            refused.body
        );
    }
    // Sessions already open go on.
    assert_eq!(
        app.get("/api/v1/me", &ana.auth).await.status,
        StatusCode::OK
    );
    // The mail that resets a password recovers the account instead.
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "ana@example.com" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let mail = app
        .emails()
        .await
        .into_iter()
        .rev()
        .find(|e| e.to == "ana@example.com")
        .unwrap();
    assert!(
        mail.body.contains("/recover-account?token="),
        "{}",
        mail.body
    );

    // On again, people sign in with their password.
    state
        .settings()
        .update(state.db(), SignInSettings::default())
        .await
        .unwrap();
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "nobody@example.com", "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(login.code(), Some("invalid_credentials"), "{}", login.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_microsoft_key_signs_only_for_its_own_tenant(pool: PgPool) {
    let (issuer, base) = serve("{base}/{tenantid}/v2.0").await;
    let app = app(
        &pool,
        json!({
            "any": { "kind": "microsoft", "issuer": format!("{base}/{{tenant}}/v2.0"), "client_id": "web-client", "client_secret": "s3cret" },
            "work": { "kind": "microsoft", "tenant": "organizations", "issuer": format!("{base}/{{tenant}}/v2.0"), "client_id": "web-client", "client_secret": "s3cret" },
        }),
    )
    .await;
    let providers = registry(&app);
    // A key of personal accounts, and one shared by every tenant.
    let personal = signer("personal", 21);
    issuer.publish_for(&personal, &format!("{{base}}/{CONSUMERS}/v2.0"));
    let shared = signer("shared", 23);
    issuer.publish_for(&shared, "{base}/{tenantid}/v2.0");
    let token = |key: &Signer, tid: &str| {
        key.token(id_token(
            &format!("{base}/{tid}/v2.0"),
            json!({ "tid": tid, "oid": "object-1" }),
        ))
    };
    let verify = |id: &'static str, token: String| {
        let providers = providers.clone();
        async move {
            providers
                .verify_id_token(id, &token, Some("nonce-1"), now())
                .await
        }
    };
    // The personal accounts' key, for its own tenant: taken.
    verify("any", token(&personal, CONSUMERS)).await.unwrap();
    // The same key vouching for a work tenant: refused.
    assert_eq!(
        verify("any", token(&personal, "victim-tenant"))
            .await
            .unwrap_err()
            .code(),
        "wrong_issuer"
    );
    // The shared key signs for whichever tenant the token names.
    verify("any", token(&shared, "victim-tenant"))
        .await
        .unwrap();
    // `organizations` takes work and school accounts only.
    verify("work", token(&shared, "victim-tenant"))
        .await
        .unwrap();
    assert!(matches!(
        verify("work", token(&personal, CONSUMERS)).await,
        Err(ExternalError::TenantNotAllowed)
    ));
}

const CONSUMERS: &str = "9188040d-6c67-4c5b-b112-36a304b66dad";

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_issuer_ending_in_a_slash_is_held_to_it(pool: PgPool) {
    // As Auth0 names itself.
    let (issuer, base) = serve("{base}/").await;
    let app = app(
        &pool,
        json!({ "auth0": { "kind": "oidc", "issuer": format!("{base}/"), "client_id": "web-client", "client_secret": "s3cret" } }),
    )
    .await;
    let providers = registry(&app);
    let key = signer("k1", 31);
    issuer.publish(&key);
    let metadata = providers.metadata("auth0").await.unwrap();
    assert_eq!(metadata.issuer, format!("{base}/"));
    let verify = |iss: String| {
        let providers = providers.clone();
        let token = key.token(id_token(&iss, json!({})));
        async move {
            providers
                .verify_id_token("auth0", &token, Some("nonce-1"), now())
                .await
        }
    };
    verify(format!("{base}/")).await.unwrap();
    assert_eq!(
        verify(base.clone()).await.unwrap_err().code(),
        "wrong_issuer"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_google_token_may_name_its_issuer_without_the_scheme(pool: PgPool) {
    let (issuer, base) = serve("{base}").await;
    let app = app(
        &pool,
        json!({
            "google": { "kind": "google", "issuer": base, "client_id": "web-client", "client_secret": "s3cret" },
            "idp": { "kind": "oidc", "issuer": base, "client_id": "web-client", "client_secret": "s3cret" },
        }),
    )
    .await;
    let providers = registry(&app);
    let key = signer("k1", 41);
    issuer.publish(&key);
    let token = |iss: &str| key.token(id_token(iss, json!({})));
    for iss in [base.as_str(), "accounts.google.com"] {
        providers
            .verify_id_token("google", &token(iss), Some("nonce-1"), now())
            .await
            .unwrap();
    }
    // Only Google's.
    assert_eq!(
        providers
            .verify_id_token("idp", &token("accounts.google.com"), Some("nonce-1"), now())
            .await
            .unwrap_err()
            .code(),
        "wrong_issuer"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sign_ins_at_once_make_one_call_and_a_failure_is_held(pool: PgPool) {
    let (issuer, base) = serve("{base}").await;
    let (down, down_base) = serve("{base}").await;
    let app = app(
        &pool,
        json!({
            "idp": { "kind": "oidc", "issuer": base, "client_id": "web-client", "client_secret": "s3cret" },
            "down": { "kind": "oidc", "issuer": down_base, "client_id": "web-client", "client_secret": "s3cret" },
        }),
    )
    .await;
    let providers = registry(&app);
    let key = signer("k1", 51);
    issuer.publish(&key);
    down.publish(&key);

    // Two sign-ins at once: one document, one fetch of the keys.
    let token = key.token(id_token(&base, json!({})));
    let (a, b) = tokio::join!(
        providers.verify_id_token("idp", &token, Some("nonce-1"), now()),
        providers.verify_id_token("idp", &token, Some("nonce-1"), now()),
    );
    a.unwrap();
    b.unwrap();
    assert_eq!((issuer.metadata_calls(), issuer.keys_calls()), (1, 1));

    // Keys that can't be fetched: the failure is answered again for a
    // moment, not fetched for each sign-in.
    down.fail_keys(true);
    let token = key.token(id_token(&down_base, json!({})));
    for _ in 0..2 {
        let refused = providers
            .verify_id_token("down", &token, Some("nonce-1"), now())
            .await
            .unwrap_err();
        assert_eq!(refused.code(), "status", "{refused:?}");
    }
    assert_eq!(down.keys_calls(), 1);

    // Keys held go on serving while a fetch for a new kid fails.
    issuer.fail_keys(true);
    let rotated = signer("k2", 53);
    let refused = providers
        .verify_id_token(
            "idp",
            &rotated.token(id_token(&base, json!({}))),
            Some("nonce-1"),
            now(),
        )
        .await
        .unwrap_err();
    assert!(
        matches!(refused, ExternalError::Token(JoseError::UnknownKey)),
        "{refused:?}"
    );
    assert_eq!(issuer.keys_calls(), 2);
    providers
        .verify_id_token(
            "idp",
            &key.token(id_token(&base, json!({}))),
            Some("nonce-1"),
            now(),
        )
        .await
        .unwrap();
    let status = providers.status();
    let idp = status.iter().find(|s| s.id == "idp").unwrap();
    assert!(idp.keys_fetched);
    assert_eq!(idp.last_error, Some("status"));
}
