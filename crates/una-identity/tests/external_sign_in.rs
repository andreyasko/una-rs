//! Signing in and up through a provider, as a browser and an app do it:
//! an identity provider stands in on this machine (the tests set
//! `sign_in.allow_private_networks`) with a discovery document, keys, a
//! token endpoint that holds the code to its PKCE challenge, and userinfo.
//! The test plays the person at the provider: it reads the authorization
//! URL `start` answers and approves a code for it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use futures::future::BoxFuture;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use una_core::{Clock, Id};
use una_identity::external::{ProviderSwitches, SignInSettings};
use una_identity::{IdentitySettings, SignupAttempt, SignupCheck, SignupChecks};
use una_kernel::AppState;
use una_kernel::jose::SigningKey;
use una_kernel::outbound::Url;
use una_testkit::{Auth, Reply, TestApp};

const CLIENT: &str = "web-client";
const SECRET: &str = "s3cret";

/// What the stand-in provider gives for a code it approved.
struct Grant {
    challenge: String,
    redirect_uri: String,
    /// The id token's claims; `iat` and `exp` are set when it's asked for.
    claims: Value,
    /// Signs with another key under the published key's id.
    forged: bool,
    /// Answers this token as it is.
    raw: Option<String>,
}

/// The stand-in provider.
struct Idp {
    base: String,
    /// What its document names as the issuer; `{base}` is its own URL.
    names: String,
    key: SigningKey,
    impostor: SigningKey,
    jwk: Value,
    grants: Mutex<HashMap<String, Grant>>,
    /// The time its tokens are issued at: the app's clock.
    now: AtomicI64,
    codes: AtomicUsize,
    token_calls: AtomicUsize,
    /// The userinfo endpoint's answer.
    userinfo: Mutex<Value>,
}

fn es256(seed: u8) -> (SigningKey, Value) {
    let key = SigningKey::es256_raw(&[seed; 32]).unwrap();
    let point = key.es256_public().unwrap();
    let jwk = json!({
        "kty": "EC", "crv": "P-256", "kid": "k1", "use": "sig", "alg": "ES256",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]), "y": URL_SAFE_NO_PAD.encode(&point[33..]),
    });
    (key, jwk)
}

impl Idp {
    fn issuer(&self) -> String {
        self.names.replace("{base}", &self.base)
    }

    /// The person approves the sign-in `started`: a code for a token of
    /// the default claims, changed by `extra` (a `null` removes one).
    fn approve(&self, started: &Started, extra: Value) -> String {
        self.approve_with(started, extra, false, None)
    }

    fn approve_with(
        &self,
        started: &Started,
        extra: Value,
        forged: bool,
        raw: Option<String>,
    ) -> String {
        // The person signs in there now, as `auth_time` says.
        let mut claims = json!({
            "iss": self.issuer(), "sub": "person-1", "aud": CLIENT, "nonce": started.nonce,
            "email": "ana@example.com", "email_verified": true, "name": "Ana Lee",
            "auth_time": self.now(),
        });
        for (key, value) in extra.as_object().unwrap() {
            if value.is_null() {
                claims.as_object_mut().unwrap().remove(key);
            } else {
                claims[key] = value.clone();
            }
        }
        let code = format!("code-{}", self.codes.fetch_add(1, Ordering::SeqCst));
        self.grants.lock().unwrap().insert(
            code.clone(),
            Grant {
                challenge: started.challenge.clone(),
                redirect_uri: started.redirect_uri.clone(),
                claims,
                forged,
                raw,
            },
        );
        code
    }

    fn token_calls(&self) -> usize {
        self.token_calls.load(Ordering::SeqCst)
    }

    fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    /// Issues tokens at the app's time.
    fn at(&self, app: &TestApp) {
        self.now
            .store(app.clock.now().timestamp(), Ordering::SeqCst);
    }
}

async fn document(
    State(idp): State<Arc<Idp>>,
    Path(path): Path<String>,
) -> (StatusCode, axum::Json<Value>) {
    let base = &idp.base;
    if path.ends_with(".well-known/openid-configuration") {
        return (
            StatusCode::OK,
            axum::Json(json!({
                "issuer": idp.issuer(),
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "jwks_uri": format!("{base}/jwks"),
                "userinfo_endpoint": format!("{base}/userinfo"),
                "id_token_signing_alg_values_supported": ["ES256"],
                "code_challenge_methods_supported": ["S256"],
            })),
        );
    }
    if path == "jwks" {
        return (
            StatusCode::OK,
            axum::Json(json!({ "keys": [idp.jwk.clone()] })),
        );
    }
    (StatusCode::NOT_FOUND, axum::Json(json!({})))
}

/// The token endpoint: the code once, for its redirect, with the verifier
/// of its challenge, from the client with its secret.
async fn token(
    State(idp): State<Arc<Idp>>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, axum::Json<Value>) {
    idp.token_calls.fetch_add(1, Ordering::SeqCst);
    let refused = || {
        (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "error": "invalid_grant" })),
        )
    };
    let form: HashMap<String, String> = form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let basic = format!("Basic {}", STANDARD.encode(format!("{CLIENT}:{SECRET}")));
    if headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        != Some(basic.as_str())
        || form.get("grant_type").map(String::as_str) != Some("authorization_code")
    {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({ "error": "invalid_client" })),
        );
    }
    let Some(grant) = form
        .get("code")
        .and_then(|code| idp.grants.lock().unwrap().remove(code))
    else {
        return refused();
    };
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    if URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) != grant.challenge
        || form.get("redirect_uri") != Some(&grant.redirect_uri)
    {
        return refused();
    }
    let id_token = grant.raw.unwrap_or_else(|| {
        let mut claims = grant.claims;
        if claims.get("iat").is_none() {
            claims["iat"] = json!(idp.now());
        }
        if claims.get("exp").is_none() {
            claims["exp"] = json!(idp.now() + 300);
        }
        let key = if grant.forged {
            &idp.impostor
        } else {
            &idp.key
        };
        key.token(Some("k1"), &claims).unwrap()
    });
    (
        StatusCode::OK,
        axum::Json(
            json!({ "id_token": id_token, "access_token": "access-1", "token_type": "Bearer" }),
        ),
    )
}

async fn userinfo(
    State(idp): State<Arc<Idp>>,
    headers: HeaderMap,
) -> (StatusCode, axum::Json<Value>) {
    if headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        != Some("Bearer access-1")
    {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!({})));
    }
    (
        StatusCode::OK,
        axum::Json(idp.userinfo.lock().unwrap().clone()),
    )
}

/// Serves a provider whose document names `names` as its issuer.
async fn serve(names: &str) -> Arc<Idp> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (key, jwk) = es256(7);
    let (impostor, _) = es256(8);
    let idp = Arc::new(Idp {
        base,
        names: names.to_owned(),
        key,
        impostor,
        jwk,
        grants: Mutex::default(),
        now: AtomicI64::new(0),
        codes: AtomicUsize::new(0),
        token_calls: AtomicUsize::new(0),
        userinfo: Mutex::new(json!({})),
    });
    let app = Router::new()
        .route("/token", axum::routing::post(token))
        .route("/userinfo", get(userinfo))
        .route("/{*path}", get(document))
        .with_state(idp.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    idp
}

/// An app with the provider `idp` (OpenID Connect) configured, and
/// `others` besides.
async fn app_with(pool: &PgPool, providers: Value) -> TestApp {
    TestApp::with_config(pool, Vec::new(), |config| {
        config.sections.insert(
            "sign_in".into(),
            json!({ "allow_private_networks": true, "providers": providers }),
        );
    })
    .await
}

async fn app(pool: &PgPool) -> (TestApp, Arc<Idp>) {
    let idp = serve("{base}").await;
    let app = app_with(
        pool,
        json!({
            "idp": { "kind": "oidc", "name": "Stand-in", "issuer": idp.base, "client_id": CLIENT, "client_secret": SECRET },
        }),
    )
    .await;
    idp.at(&app);
    (app, idp)
}

/// A started sign-in, as the client and the provider see it.
#[derive(Debug, Clone)]
struct Started {
    flow: String,
    state: String,
    nonce: String,
    challenge: String,
    redirect_uri: String,
    query: HashMap<String, String>,
}

async fn start_as(app: &TestApp, provider: &str, auth: &Auth, body: Value) -> Reply {
    app.post(
        &format!("/api/v1/auth/external/{provider}/start"),
        auth,
        body,
    )
    .await
}

async fn start(app: &TestApp, provider: &str, auth: &Auth, body: Value) -> Started {
    let reply = start_as(app, provider, auth, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let url = Url::parse(reply.body["authorize_url"].as_str().unwrap()).unwrap();
    let query: HashMap<String, String> = url.query_pairs().into_owned().collect();
    Started {
        flow: reply.body["flow"].as_str().unwrap().to_owned(),
        state: query["state"].clone(),
        nonce: query["nonce"].clone(),
        challenge: query["code_challenge"].clone(),
        redirect_uri: query["redirect_uri"].clone(),
        query,
    }
}

async fn callback(
    app: &TestApp,
    provider: &str,
    auth: &Auth,
    code: &str,
    started: &Started,
) -> Reply {
    app.post(
        &format!("/api/v1/auth/external/{provider}/callback"),
        auth,
        json!({ "code": code, "state": started.state, "flow": started.flow }),
    )
    .await
}

/// A whole sign-in through `idp` by an app, the provider's claims changed
/// by `extra`.
async fn sign_in(app: &TestApp, idp: &Idp, extra: Value) -> Reply {
    let started = start(app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, extra);
    callback(app, "idp", &Auth::None, &code, &started).await
}

fn bearer(reply: &Reply) -> Auth {
    assert_eq!(reply.body["status"], "signed_in", "{}", reply.body);
    Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned())
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

fn totp(secret_b32: &str, unix: i64) -> String {
    let secret = data_encoding::BASE32_NOPAD
        .decode(secret_b32.as_bytes())
        .unwrap();
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(&secret).unwrap();
    mac.update(&(unix / 30).to_be_bytes());
    let d = mac.finalize().into_bytes();
    let o = (d[19] & 0x0f) as usize;
    let n = u32::from_be_bytes([d[o] & 0x7f, d[o + 1], d[o + 2], d[o + 3]]) % 1_000_000;
    format!("{n:06}")
}

/// Turns two-factor on for the account; answers its secret.
async fn two_factor_on(app: &TestApp, auth: &Auth) -> String {
    let setup = app.post("/api/v1/me/2fa/totp", auth, json!({})).await;
    let secret = setup.body["secret"].as_str().unwrap().to_owned();
    let now = app.clock.now().timestamp();
    let confirmed = app
        .post(
            "/api/v1/me/2fa/totp/confirm",
            auth,
            json!({ "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    app.clock.advance(chrono::Duration::seconds(30));
    secret
}

async fn update<T: una_kernel::SettingsGroup>(app: &TestApp, value: T) {
    let state = app.state();
    state.settings().update(state.db(), value).await.unwrap();
}

fn switches(id: &str, switches: ProviderSwitches) -> SignInSettings {
    SignInSettings {
        providers: [(id.to_owned(), switches)].into(),
        ..SignInSettings::default()
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_person_signs_up_without_a_password_and_comes_back(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    // The code flow, with the state, the nonce and an S256 challenge, back
    // to the web app's callback page.
    let q = &started.query;
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], CLIENT);
    assert_eq!(q["scope"], "openid email profile");
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(
        started.redirect_uri,
        "https://app.example/auth/callback/idp"
    );
    assert!(!q.contains_key("prompt"));
    assert_ne!(started.state, started.nonce);

    let code = idp.approve(&started, json!({}));
    let reply = callback(&app, "idp", &Auth::None, &code, &started).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["new_account"], true);
    let ana = bearer(&reply);
    let me = app.get("/api/v1/me", &ana).await;
    assert_eq!(me.body["account"]["has_password"], false, "{}", me.body);
    assert_eq!(me.body["account"]["email"], "ana@example.com");
    assert_eq!(me.body["account"]["email_verified"], true);
    assert_eq!(me.body["profiles"][0]["display_name"], "Ana Lee");
    let account: Id = serde_json::from_value(me.body["account"]["id"].clone()).unwrap();
    let link = sqlx::query!(
        r#"SELECT account_id, provider, subject, tenant, email::text AS "email!", email_verified, last_used_at
           FROM external_identities"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        (
            link.account_id,
            link.provider.as_str(),
            link.subject.as_str(),
            link.tenant,
            link.email_verified
        ),
        (account.get(), "idp", "person-1", None, true)
    );
    // Delivered twice, announced once; no verification mail for an address
    // the provider verified.
    assert!(app.emails().await.is_empty());
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM outbox WHERE event_type = 'identity.account_registered'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM outbox WHERE event_type = 'identity.profile_created'"
        )
        .await,
        1
    );
    // No password to sign in with.
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "ana@example.com", "password": "", "client": "native" }),
        )
        .await;
    assert_eq!(login.code(), Some("invalid_credentials"));

    // In the browser the second time: the link signs her in, with the
    // session's cookies.
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let started = start(&app, "idp", &Auth::None, json!({})).await;
    let code = idp.approve(&started, json!({ "email_verified": false }));
    let (reply, headers) = app
        .call_with(
            Method::POST,
            "/api/v1/auth/external/idp/callback",
            &Auth::None,
            Some(json!({ "code": code, "state": started.state, "flow": started.flow })),
            &[],
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["status"], "signed_in");
    assert_eq!(reply.body["new_account"], false);
    assert!(reply.body["session"]["csrf_token"].is_string());
    assert!(reply.body["session"]["token"].is_null());
    assert!(headers.get(header::SET_COOKIE).is_some());
    let again = sqlx::query!("SELECT last_used_at, email_verified FROM external_identities")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(again.last_used_at > link.last_used_at);
    assert!(!again.email_verified, "what the provider says now");
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 1);
    assert_eq!(idp.token_calls(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_callback_another_browser_was_sent_to_signs_nobody_in(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    // The attacker starts a sign-in, approves it as themselves, and sends
    // the victim to the callback page with their code and state.
    let attacker = start(&app, "idp", &Auth::None, json!({})).await;
    let code = idp.approve(
        &attacker,
        json!({ "sub": "attacker", "email": "mallory@example.com" }),
    );
    // The victim's browser holds its own flow, or none.
    let victim = start(&app, "idp", &Auth::None, json!({})).await;
    for flow in [victim.flow.as_str(), ""] {
        let planted = Started {
            flow: flow.to_owned(),
            ..attacker.clone()
        };
        let reply = callback(&app, "idp", &Auth::None, &code, &planted).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNAUTHORIZED, Some("external_state_invalid")),
            "{}",
            reply.body
        );
    }
    // The planted state was spent, so not even its own browser finishes it.
    let reply = callback(&app, "idp", &Auth::None, &code, &attacker).await;
    assert_eq!(reply.code(), Some("external_state_invalid"));
    assert_eq!(idp.token_calls(), 0, "no code is exchanged");
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 0);
    assert_eq!(count(&pool, "SELECT count(*) FROM sessions").await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_state_is_taken_once_in_time_for_its_provider(pool: PgPool) {
    let other = serve("{base}").await;
    let idp = serve("{base}").await;
    let app = app_with(
        &pool,
        json!({
            "idp": { "kind": "oidc", "issuer": idp.base, "client_id": CLIENT, "client_secret": SECRET },
            "other": { "kind": "oidc", "issuer": other.base, "client_id": CLIENT, "client_secret": SECRET },
        }),
    )
    .await;
    idp.at(&app);
    let refused = |reply: &Reply| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNAUTHORIZED, Some("external_state_invalid")),
            "{}",
            reply.body
        );
    };
    // A state nobody started.
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, json!({}));
    let unknown = Started {
        state: "not-a-state".into(),
        ..started.clone()
    };
    refused(&callback(&app, "idp", &Auth::None, &code, &unknown).await);
    // A flow of another provider.
    refused(&callback(&app, "other", &Auth::None, &code, &started).await);
    // ... which spent it.
    refused(&callback(&app, "idp", &Auth::None, &code, &started).await);

    // Once, and never again after it succeeds.
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, json!({}));
    bearer(&callback(&app, "idp", &Auth::None, &code, &started).await);
    let code = idp.approve(&started, json!({}));
    refused(&callback(&app, "idp", &Auth::None, &code, &started).await);

    // Ten minutes, no more.
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, json!({}));
    sqlx::query(
        "UPDATE external_flows SET expires_at = now() - interval '1 second' WHERE used_at IS NULL",
    )
    .execute(&pool)
    .await
    .unwrap();
    refused(&callback(&app, "idp", &Auth::None, &code, &started).await);
    assert_eq!(count(&pool, "SELECT count(*) FROM sessions").await, 1);
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 1);

    // The daily job forgets flows a day past their time.
    let flows = count(&pool, "SELECT count(*) FROM external_flows").await;
    sqlx::query(
        "UPDATE external_flows SET expires_at = now() - interval '2 days'
         WHERE id = (SELECT min(id) FROM external_flows)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload) VALUES (1, 'identity.prune_sessions', 'null')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_flows").await,
        flows - 1
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_token_the_provider_didnt_vouch_for_signs_nobody_in(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let refused = |reply: Reply, case: &str| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNAUTHORIZED, Some("external_token_invalid")),
            "{case}: {}",
            reply.body
        );
    };
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let now = idp.now();
    for (case, extra, forged, raw) in [
        ("a bad signature", json!({}), true, None),
        (
            "alg none",
            json!({}),
            false,
            Some(format!(
                "{header}.{}.",
                URL_SAFE_NO_PAD.encode(
                    json!({ "iss": idp.issuer(), "sub": "person-1", "aud": CLIENT, "iat": now, "exp": now + 300 })
                        .to_string()
                )
            )),
        ),
        ("another issuer", json!({ "iss": "https://elsewhere.example" }), false, None),
        ("another audience", json!({ "aud": "someone-else" }), false, None),
        (
            "another party",
            json!({ "aud": [CLIENT, "x"], "azp": "x" }),
            false,
            None,
        ),
        ("expired", json!({ "exp": now - 3600, "iat": now - 4000 }), false, None),
        ("another nonce", json!({ "nonce": "not-the-flows" }), false, None),
        ("no nonce", json!({ "nonce": null }), false, None),
        ("no subject", json!({ "sub": null }), false, None),
    ] {
        let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
        let code = idp.approve_with(&started, extra, forged, raw);
        refused(callback(&app, "idp", &Auth::None, &code, &started).await, case);
    }
    // A code the provider refuses: not one it gave for this challenge.
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let other = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&other, json!({}));
    refused(
        callback(&app, "idp", &Auth::None, &code, &started).await,
        "another verifier",
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 0);
    assert_eq!(count(&pool, "SELECT count(*) FROM sessions").await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unverified_email_is_confirmed_by_mail(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let reply = sign_in(
        &app,
        &idp,
        json!({ "email_verified": "false", "email": "bo@example.com", "sub": "bo" }),
    )
    .await;
    let bo = bearer(&reply);
    let me = app.get("/api/v1/me", &bo).await;
    assert_eq!(me.body["account"]["email_verified"], false);
    assert!(
        me.body["roles"]
            .as_array()
            .unwrap()
            .contains(&json!("unconfirmed")),
        "{}",
        me.body
    );
    let emails = app.emails().await;
    let to_bo: Vec<_> = emails.iter().filter(|e| e.to == "bo@example.com").collect();
    assert_eq!(to_bo.len(), 1, "one verification mail: {emails:?}");
    // Apple's way of saying it: the text "true".
    let reply = sign_in(
        &app,
        &idp,
        json!({ "email_verified": "true", "email": "cy@example.com", "sub": "cy" }),
    )
    .await;
    let me = app.get("/api/v1/me", &bearer(&reply)).await;
    assert_eq!(me.body["account"]["email_verified"], true);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_email_someone_has_is_linked_only_when_both_verified_it(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = app.member("ana").await;
    let link_required = |reply: &Reply| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::CONFLICT, Some("external_link_required")),
            "{}",
            reply.body
        );
    };
    // Linking by email is off for this kind by default: verified or not,
    // the person is told to sign in and link.
    link_required(&sign_in(&app, &idp, json!({})).await);
    link_required(&sign_in(&app, &idp, json!({ "email_verified": false })).await);
    // Another case of the address is the same address.
    link_required(&sign_in(&app, &idp, json!({ "email": "ANA@example.com" })).await);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );

    update(
        &app,
        switches(
            "idp",
            ProviderSwitches {
                link_by_verified_email: Some(true),
                ..ProviderSwitches::default()
            },
        ),
    )
    .await;
    // On, an address the provider didn't verify still doesn't link.
    link_required(&sign_in(&app, &idp, json!({ "email_verified": false })).await);
    // Nor one whose account didn't verify it: someone may have signed up
    // with another's address.
    let unverified = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({ "email": "eve@example.com", "password": "a long passphrase", "display_name": "Eve", "client": "native" }),
        )
        .await;
    assert_eq!(unverified.status, StatusCode::CREATED);
    link_required(
        &sign_in(
            &app,
            &idp,
            json!({ "email": "eve@example.com", "sub": "eve" }),
        )
        .await,
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM sessions").await,
        2,
        "the members' own"
    );

    // Both verified, but the account has a password: whoever set it may
    // not hold the address, so it isn't joined.
    link_required(&sign_in(&app, &idp, json!({})).await);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );

    // Both verified and no password: signed in to her account, now linked.
    without_password(&app, &pool, ana.account_id).await;
    let reply = sign_in(&app, &idp, json!({})).await;
    assert_eq!(reply.body["new_account"], false, "{}", reply.body);
    let me = app.get("/api/v1/me", &bearer(&reply)).await;
    assert_eq!(me.body["account"]["id"], json!(ana.account_id.to_string()));
    assert_eq!(me.body["account"]["has_password"], false);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        1
    );
}

struct Refuse;

impl SignupCheck for Refuse {
    fn check<'a>(
        &'a self,
        _state: &'a AppState,
        attempt: &'a SignupAttempt,
    ) -> BoxFuture<'a, una_core::Result<()>> {
        Box::pin(async move {
            match attempt.invite.as_deref() {
                Some("welcome") => Ok(()),
                _ => Err(una_core::Error::forbidden("invite_required")),
            }
        })
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sign_up_is_refused_where_the_site_or_provider_takes_nobody(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let refused = |reply: &Reply, code: &str| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some(code)),
            "{}",
            reply.body
        );
    };
    update(
        &app,
        IdentitySettings {
            allow_registration: false,
            ..IdentitySettings::default()
        },
    )
    .await;
    refused(&sign_in(&app, &idp, json!({})).await, "registration_closed");
    update(&app, IdentitySettings::default()).await;
    update(
        &app,
        switches(
            "idp",
            ProviderSwitches {
                allow_signup: false,
                ..ProviderSwitches::default()
            },
        ),
    )
    .await;
    refused(&sign_in(&app, &idp, json!({})).await, "external_signup_off");
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 0);

    // A provider switched off: not started, and a sign-in started before
    // doesn't finish.
    update(&app, SignInSettings::default()).await;
    let started = start(&app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let off = switches(
        "idp",
        ProviderSwitches {
            enabled: false,
            ..ProviderSwitches::default()
        },
    );
    update(&app, off.clone()).await;
    refused(
        &start_as(&app, "idp", &Auth::None, json!({})).await,
        "provider_disabled",
    );
    let code = idp.approve(&started, json!({}));
    refused(
        &callback(&app, "idp", &Auth::None, &code, &started).await,
        "provider_disabled",
    );
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(discovery.body["sign_in"]["providers"], json!([]));
    let unknown = start_as(&app, "nobody", &Auth::None, json!({})).await;
    assert_eq!(
        (unknown.status, unknown.code()),
        (StatusCode::NOT_FOUND, Some("provider_unknown"))
    );
    update(&app, SignInSettings::default()).await;

    // The site's own checks on sign-ups (an invitation), with the code the
    // sign-in started with.
    app.state().ext::<SignupChecks>().install(Arc::new(Refuse));
    refused(&sign_in(&app, &idp, json!({})).await, "invite_required");
    let started = start(
        &app,
        "idp",
        &Auth::None,
        json!({ "client": "native", "invite": "welcome" }),
    )
    .await;
    let code = idp.approve(&started, json!({}));
    let ana = bearer(&callback(&app, "idp", &Auth::None, &code, &started).await);

    // Passwords off: providers still sign people up and in.
    update(
        &app,
        SignInSettings {
            password: false,
            ..SignInSettings::default()
        },
    )
    .await;
    let reply = sign_in(&app, &idp, json!({})).await;
    assert_eq!(reply.body["new_account"], false, "{}", reply.body);

    // A suspended account's link signs nobody in.
    sqlx::query("UPDATE accounts SET status = 'suspended'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    refused(&sign_in(&app, &idp, json!({})).await, "account_suspended");
    drop(ana);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_factor_is_asked_after_the_provider(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = bearer(&sign_in(&app, &idp, json!({})).await);
    let secret = two_factor_on(&app, &ana).await;
    // Passwords off doesn't refuse the second step of a provider's sign-in.
    update(
        &app,
        SignInSettings {
            password: false,
            ..SignInSettings::default()
        },
    )
    .await;
    let sessions = count(&pool, "SELECT count(*) FROM sessions").await;
    let reply = sign_in(&app, &idp, json!({})).await;
    assert_eq!(
        reply.body["status"], "two_factor_required",
        "{}",
        reply.body
    );
    let challenge = reply.body["challenge"].as_str().unwrap().to_owned();
    let wrong = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": "000000" }),
        )
        .await;
    assert_eq!(wrong.code(), Some("invalid_code"), "{}", wrong.body);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM sessions").await,
        sessions
    );
    let now = app.clock.now().timestamp();
    let right = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(right.status, StatusCode::OK, "{}", right.body);
    assert_eq!(right.body["status"], "signed_in");
    assert!(
        right.body["session"]["token"].is_string(),
        "an app's session"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_without_a_password_confirms_with_its_provider(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = bearer(&sign_in(&app, &idp, json!({})).await);
    let needs = |reply: Reply| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, Some("confirmation_required")),
            "{}",
            reply.body
        );
    };
    needs(app.post("/api/v1/me/confirm", &ana, json!({})).await);
    needs(
        app.post(
            "/api/v1/me/email",
            &ana,
            json!({ "email": "ana2@example.com" }),
        )
        .await,
    );
    needs(
        app.post(
            "/api/v1/me/password",
            &ana,
            json!({ "new_password": "a first long passphrase" }),
        )
        .await,
    );
    needs(app.post("/api/v1/me/delete", &ana, json!({})).await);

    // A guest can't confirm anyone.
    let guest = start_as(&app, "idp", &Auth::None, json!({ "purpose": "confirm" })).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    // Someone else at the provider: not her.
    let bo = bearer(
        &sign_in(
            &app,
            &idp,
            json!({ "sub": "bo", "email": "bo@example.com" }),
        )
        .await,
    );
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    assert_eq!(started.query["prompt"], "login");
    assert_eq!(started.query["max_age"], "0");
    let code = idp.approve(&started, json!({ "sub": "bo", "email": "bo@example.com" }));
    let mismatch = callback(&app, "idp", &ana, &code, &started).await;
    assert_eq!(
        (mismatch.status, mismatch.code()),
        (StatusCode::CONFLICT, Some("external_identity_mismatch")),
        "{}",
        mismatch.body
    );
    // A confirmation another session finishes: not this one's.
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, json!({}));
    let elsewhere = callback(&app, "idp", &bo, &code, &started).await;
    assert_eq!(
        elsewhere.code(),
        Some("external_state_invalid"),
        "{}",
        elsewhere.body
    );
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, json!({}));
    let guest = callback(&app, "idp", &Auth::None, &code, &started).await;
    assert_eq!(guest.code(), Some("external_state_invalid"));
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM sessions WHERE confirmed_at IS NOT NULL"
        )
        .await,
        0
    );

    // The provider answering from a session it already had (an old
    // `auth_time`, or none) confirms nothing: the client could drop
    // `prompt` and `max_age`, and some providers ignore them.
    for (case, extra) in [
        ("an old sign-in", json!({ "auth_time": idp.now() - 3600 })),
        ("no auth_time", json!({ "auth_time": null })),
    ] {
        let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
        let code = idp.approve(&started, extra);
        let stale = callback(&app, "idp", &ana, &code, &started).await;
        assert_eq!(
            (stale.status, stale.code()),
            (StatusCode::UNAUTHORIZED, Some("external_token_invalid")),
            "{case}: {}",
            stale.body
        );
    }
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM sessions WHERE confirmed_at IS NOT NULL"
        )
        .await,
        0
    );

    // Her own sign-in at the provider confirms the session that asked.
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, json!({}));
    let confirmed = callback(&app, "idp", &ana, &code, &started).await;
    assert_eq!(confirmed.body["status"], "confirmed", "{}", confirmed.body);
    let until = confirmed.body["until"].clone();
    assert!(until.is_string());
    let again = app.post("/api/v1/me/confirm", &ana, json!({})).await;
    assert_eq!(
        (again.status, &again.body["until"]),
        (StatusCode::OK, &until)
    );
    let changed = app
        .post(
            "/api/v1/me/email",
            &ana,
            json!({ "email": "ana2@example.com" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.body);
    let first = app
        .post(
            "/api/v1/me/password",
            &ana,
            json!({ "new_password": "a first long passphrase" }),
        )
        .await;
    assert_eq!(first.status, StatusCode::NO_CONTENT, "{}", first.body);
    let me = app.get("/api/v1/me", &ana).await;
    assert_eq!(me.body["account"]["has_password"], true);
    // With a password, the password is asked again.
    let wrong = app.post("/api/v1/me/delete", &ana, json!({})).await;
    assert_eq!(wrong.code(), Some("invalid_credentials"));

    // With two-factor on, the confirmation asks its code first.
    let _ = two_factor_on(&app, &bo).await;
    let missing = start_as(&app, "idp", &bo, json!({ "purpose": "confirm" })).await;
    assert_eq!(
        (missing.status, missing.body["errors"][0]["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("code_required")),
        "{}",
        missing.body
    );
    let wrong = start_as(
        &app,
        "idp",
        &bo,
        json!({ "purpose": "confirm", "code": "000000" }),
    )
    .await;
    assert_eq!(wrong.code(), Some("invalid_code"));
    // A provider an account isn't linked to can't confirm it.
    let cy = app.member("cyril").await;
    let unlinked = start_as(&app, "idp", &cy.auth, json!({ "purpose": "confirm" })).await;
    assert_eq!(
        (unlinked.status, unlinked.code()),
        (StatusCode::CONFLICT, Some("external_identity_mismatch"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_account_is_no_longer_its_providers(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let reply = sign_in(&app, &idp, json!({})).await;
    let ana = bearer(&reply);
    let first = app.get("/api/v1/me", &ana).await.body["account"]["id"].clone();
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, json!({}));
    assert_eq!(
        callback(&app, "idp", &ana, &code, &started).await.body["status"],
        "confirmed"
    );
    let deleted = app.post("/api/v1/me/delete", &ana, json!({})).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    // The same person at the provider is someone new here.
    let reply = sign_in(&app, &idp, json!({})).await;
    assert_eq!(reply.body["new_account"], true, "{}", reply.body);
    let me = app.get("/api/v1/me", &bearer(&reply)).await;
    assert_ne!(me.body["account"]["id"], first);

    // However an account is marked deleted (the importer, SQL), its links go.
    sqlx::query("UPDATE accounts SET status = 'deleted' WHERE status = 'active'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_provider_that_gives_too_little_finishes_on_a_form(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    // No name and no email in the token; userinfo has none either.
    *idp.userinfo.lock().unwrap() = json!({ "sub": "person-1" });
    let reply = sign_in(
        &app,
        &idp,
        json!({ "name": null, "email": null, "email_verified": null }),
    )
    .await;
    assert_eq!(reply.body["status"], "signup_required", "{}", reply.body);
    assert_eq!(reply.body["email_required"], true);
    assert_eq!(
        reply.body["suggested"],
        json!({ "display_name": null, "email": null })
    );
    let token = reply.body["token"].as_str().unwrap().to_owned();
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 0);

    let complete = |body: Value| app.post("/api/v1/auth/external/complete", &Auth::None, body);
    // A form that doesn't pass keeps the token.
    let invalid =
        complete(json!({ "token": token, "display_name": "", "email": "dee@example.com" })).await;
    assert_eq!(
        invalid.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        invalid.body
    );
    let done = complete(json!({ "token": token, "display_name": "Dee", "handle": "dee", "email": "dee@example.com" })).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    assert_eq!(done.body["new_account"], true);
    let dee = bearer(&done);
    let me = app.get("/api/v1/me", &dee).await;
    assert_eq!(me.body["account"]["email"], "dee@example.com");
    assert_eq!(
        me.body["account"]["email_verified"], false,
        "an address the provider didn't give"
    );
    assert_eq!(me.body["account"]["has_password"], false);
    assert_eq!(me.body["profiles"][0]["handle"], "dee");
    let emails = app.emails().await;
    assert_eq!(
        emails.iter().filter(|e| e.to == "dee@example.com").count(),
        1
    );
    // Once.
    let again =
        complete(json!({ "token": token, "display_name": "Dee", "email": "dee2@example.com" }))
            .await;
    assert_eq!(
        (again.status, again.code()),
        (StatusCode::UNAUTHORIZED, Some("signup_token_invalid"))
    );
    // And the link signs Dee in next time.
    let reply = sign_in(
        &app,
        &idp,
        json!({ "name": null, "email": null, "email_verified": null }),
    )
    .await;
    assert_eq!(reply.body["new_account"], false, "{}", reply.body);

    // The email from userinfo, when the token has none; its subject must
    // be the token's.
    *idp.userinfo.lock().unwrap() =
        json!({ "sub": "person-2", "email": "eli@example.com", "email_verified": true });
    let reply = sign_in(
        &app,
        &idp,
        json!({ "sub": "person-2", "email": null, "email_verified": null }),
    )
    .await;
    let me = app.get("/api/v1/me", &bearer(&reply)).await;
    assert_eq!(me.body["account"]["email"], "eli@example.com");
    assert_eq!(me.body["account"]["email_verified"], true);
    *idp.userinfo.lock().unwrap() = json!({ "sub": "someone-else", "email": "fay@example.com" });
    let reply = sign_in(&app, &idp, json!({ "sub": "person-3", "email": null })).await;
    assert_eq!(
        reply.code(),
        Some("external_token_invalid"),
        "{}",
        reply.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_microsoft_person_is_their_tenants(pool: PgPool) {
    let idp = serve("{base}/{tenantid}/v2.0").await;
    let app = app_with(
        &pool,
        json!({
            "work": { "kind": "microsoft", "issuer": format!("{}/{{tenant}}/v2.0", idp.base), "client_id": CLIENT, "client_secret": SECRET, "allowed_tenants": ["tenant-a", "tenant-b"] },
        }),
    )
    .await;
    idp.at(&app);
    let issuer = |tid: &str| format!("{}/{tid}/v2.0", idp.base);
    let sign_in = |tid: &'static str, iss_tid: &'static str, email: &'static str| {
        let app = &app;
        let idp = idp.clone();
        async move {
            let started = start(app, "work", &Auth::None, json!({ "client": "native" })).await;
            let code = idp.approve(
                &started,
                json!({ "iss": issuer(iss_tid), "tid": tid, "oid": "object-1", "sub": "pairwise-1", "email": email }),
            );
            callback(app, "work", &Auth::None, &code, &started).await
        }
    };
    let reply = sign_in("tenant-a", "tenant-a", "ana@contoso.example").await;
    assert_eq!(reply.body["new_account"], true, "{}", reply.body);
    let link = sqlx::query!("SELECT subject, tenant FROM external_identities")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        (link.subject.as_str(), link.tenant.as_deref()),
        ("object-1", Some("tenant-a"))
    );
    // Microsoft's email isn't taken as verified.
    let me = app.get("/api/v1/me", &bearer(&reply)).await;
    assert_eq!(me.body["account"]["email_verified"], false);
    // The same object id in another tenant is another person.
    let reply = sign_in("tenant-b", "tenant-b", "bo@fabrikam.example").await;
    assert_eq!(reply.body["new_account"], true, "{}", reply.body);
    let reply = sign_in("tenant-a", "tenant-a", "ana@contoso.example").await;
    assert_eq!(reply.body["new_account"], false, "{}", reply.body);
    // A tenant not allowed, or a token naming another tenant's issuer.
    for (tid, iss_tid) in [("tenant-c", "tenant-c"), ("tenant-a", "tenant-b")] {
        let reply = sign_in(tid, iss_tid, "cy@example.com").await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNAUTHORIZED, Some("external_token_invalid")),
            "{tid}: {}",
            reply.body
        );
    }
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_return_page_is_on_a_trusted_origin(pool: PgPool) {
    let (app, _idp) = app(&pool).await;
    let untrusted = start_as(
        &app,
        "idp",
        &Auth::None,
        json!({ "return_to": "https://evil.example/auth" }),
    )
    .await;
    assert_eq!(
        (
            untrusted.status,
            untrusted.body["errors"][0]["code"].as_str()
        ),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("untrusted_origin")),
        "{}",
        untrusted.body
    );
    let started = start(
        &app,
        "idp",
        &Auth::None,
        json!({ "return_to": "http://localhost:8080/somewhere?next=/x" }),
    )
    .await;
    assert_eq!(
        started.redirect_uri,
        "http://localhost:8080/auth/callback/idp"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn discovery_lists_the_providers_offered(pool: PgPool) {
    let (app, _idp) = app(&pool).await;
    let discovery = app.get("/api/v1/system/discovery", &Auth::None).await;
    assert_eq!(
        discovery.body["sign_in"]["providers"],
        json!([{ "id": "idp", "kind": "oidc", "name": "Stand-in", "ios_client_id": null, "android_client_id": null }])
    );
}

/// The token in an emailed link.
fn link_token(body: &str) -> String {
    let start = body.find("token=").unwrap() + "token=".len();
    body[start..].split_whitespace().next().unwrap().to_owned()
}

/// The last mail to `to`.
async fn last_mail_to(app: &TestApp, to: &str) -> String {
    app.emails()
        .await
        .into_iter()
        .rev()
        .find(|e| e.to == to)
        .unwrap_or_else(|| panic!("no mail to {to}"))
        .body
}

/// A whole sign-in through `provider`, served by `idp`.
async fn sign_in_through(app: &TestApp, idp: &Idp, provider: &str, extra: Value) -> Reply {
    let started = start(app, provider, &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, extra);
    callback(app, provider, &Auth::None, &code, &started).await
}

/// The stand-in as two providers: `idp`, whose word on an email is taken
/// and which links by it, and `loose`, whose isn't (as Microsoft's isn't).
async fn trusted_and_loose(pool: &PgPool) -> (TestApp, Arc<Idp>, Arc<Idp>) {
    let idp = serve("{base}").await;
    let loose = serve("{base}").await;
    let app = app_with(
        pool,
        json!({
            "idp": { "kind": "oidc", "issuer": idp.base, "client_id": CLIENT, "client_secret": SECRET },
            "loose": { "kind": "oidc", "issuer": loose.base, "client_id": CLIENT, "client_secret": SECRET, "trust_email": false },
        }),
    )
    .await;
    idp.at(&app);
    loose.at(&app);
    update(
        &app,
        switches(
            "idp",
            ProviderSwitches {
                link_by_verified_email: Some(true),
                ..ProviderSwitches::default()
            },
        ),
    )
    .await;
    (app, idp, loose)
}

fn link_required(reply: &Reply) {
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::CONFLICT, Some("external_link_required")),
        "{}",
        reply.body
    );
}

/// Takes an account's password away, as if it had signed up through a
/// provider: only an account without one is linked by email.
async fn without_password(app: &TestApp, pool: &PgPool, account: Id) {
    sqlx::query("UPDATE accounts SET password_hash = NULL WHERE id = $1")
        .bind(account.get())
        .execute(pool)
        .await
        .unwrap();
    app.sync().await;
}

/// Someone signs up through a provider that doesn't verify addresses with
/// another person's: the account they get is never joined to that
/// person's, and the person who proves the mailbox takes it from them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_address_signed_up_with_elsewhere_is_taken_back_by_its_mailbox(pool: PgPool) {
    let (app, idp, loose) = trusted_and_loose(&pool).await;
    // Mallory, at a provider whose word on an email isn't taken, says she
    // is vic@example.com.
    let mallory = sign_in_through(
        &app,
        &loose,
        "loose",
        json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" }),
    )
    .await;
    let mallory = bearer(&mallory);
    let me = app.get("/api/v1/me", &mallory).await;
    assert_eq!(me.body["account"]["email_verified"], false);
    let account = me.body["account"]["id"].clone();

    // Vic confirms the address from the mail she got, not signed in.
    let token = link_token(&last_mail_to(&app, "vic@example.com").await);
    let verified = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": token }),
        )
        .await;
    assert_eq!(verified.status, StatusCode::NO_CONTENT, "{}", verified.body);
    // Her own provider verified it and links by it, but the account is one
    // Mallory reaches by a link that never proved the address: not joined.
    link_required(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        1
    );

    // Vic resets the password: the account is hers, and Mallory's link
    // goes with every session.
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "vic@example.com" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let token = link_token(&last_mail_to(&app, "vic@example.com").await);
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "vic's own passphrase" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.body);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        app.get("/api/v1/me", &mallory).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Mallory's way in no longer reaches it.
    let again = sign_in_through(
        &app,
        &loose,
        "loose",
        json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" }),
    )
    .await;
    link_required(&again);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM sessions WHERE revoked_at IS NULL"
        )
        .await,
        0
    );

    // The account has Vic's password now, which signs her in to it; her
    // own provider still isn't joined to an account with a password (that
    // is linking from a signed-in session, O4's).
    link_required(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    let vic = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "vic@example.com", "password": "vic's own passphrase", "client": "native" }),
        )
        .await;
    let me = app.get("/api/v1/me", &bearer(&vic)).await;
    assert_eq!(me.body["account"]["id"], account);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
}

/// Someone signs up with a password and another person's address, and the
/// owner opens the verification mail: the address is verified, but whoever
/// set the password may not hold it. The owner's sign-in through a provider
/// that verified the address and links by it isn't joined to that account,
/// which would give it to them both: she is told to sign in with the
/// password or reset it, nothing is linked and no session starts. A reset
/// then signs the squatter out and replaces her password.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_with_a_password_is_never_joined_by_email(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose(&pool).await;
    let squatter = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({ "email": "vic@example.com", "password": "mallory's passphrase", "display_name": "Vic", "client": "native" }),
        )
        .await;
    assert_eq!(squatter.status, StatusCode::CREATED, "{}", squatter.body);
    let mallory = Auth::Bearer(
        squatter.body["session"]["token"]
            .as_str()
            .unwrap()
            .to_owned(),
    );

    // Vic confirms the address from the mail she got, not signed in.
    let token = link_token(&last_mail_to(&app, "vic@example.com").await);
    let verified = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": token }),
        )
        .await;
    assert_eq!(verified.status, StatusCode::NO_CONTENT, "{}", verified.body);
    let sessions = count(&pool, "SELECT count(*) FROM sessions").await;
    link_required(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM sessions").await,
        sessions
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM auth_tokens WHERE purpose = 'mfa_challenge'"
        )
        .await,
        0
    );

    // Her way in: a reset, which signs Mallory out and replaces her
    // password.
    reset(&app, "vic@example.com", "vic's own passphrase").await;
    assert_eq!(
        app.get("/api/v1/me", &mallory).await.status,
        StatusCode::UNAUTHORIZED
    );
    let old = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "vic@example.com", "password": "mallory's passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED, "{}", old.body);
    assert_eq!(
        password_sign_in(&app, "vic@example.com", "vic's own passphrase").await,
        "signed_in"
    );
}

/// Linking by email needs the provider's word to be taken (`trust_email`),
/// not only its saying it verified the address; the account active; and
/// the address the account's exactly, not only in citext's Unicode
/// folding.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_email_links_only_from_a_trusted_provider_to_an_active_account(pool: PgPool) {
    let (app, idp, loose) = trusted_and_loose(&pool).await;
    let ana = app.member("ana").await;
    without_password(&app, &pool, ana.account_id).await;
    update(
        &app,
        SignInSettings {
            providers: [
                (
                    "idp".to_owned(),
                    ProviderSwitches {
                        link_by_verified_email: Some(true),
                        ..ProviderSwitches::default()
                    },
                ),
                (
                    "loose".to_owned(),
                    ProviderSwitches {
                        link_by_verified_email: Some(true),
                        ..ProviderSwitches::default()
                    },
                ),
            ]
            .into(),
            ..SignInSettings::default()
        },
    )
    .await;
    // Verified, it says, and linking is on: still not its word to take.
    link_required(
        &sign_in_through(
            &app,
            &loose,
            "loose",
            json!({ "email": "ana@example.com", "email_verified": true }),
        )
        .await,
    );
    // U+212A KELVIN SIGN folds to `k` in citext: another mailbox.
    let kate = app.member("kate").await;
    without_password(&app, &pool, kate.account_id).await;
    link_required(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "kelvin", "email": "\u{212A}ate@example.com" }),
        )
        .await,
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );

    // A suspended account isn't signed in to, nor linked.
    let sessions = count(&pool, "SELECT count(*) FROM sessions").await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let suspended = sign_in_through(&app, &idp, "idp", json!({})).await;
    assert_eq!(
        (suspended.status, suspended.code()),
        (StatusCode::FORBIDDEN, Some("account_suspended")),
        "{}",
        suspended.body
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM sessions").await,
        sessions
    );
    drop(kate);
}

/// An account with two-factor on is linked by email only once its code is
/// given; a provider switched off before that ends the sign-in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_by_email_waits_for_the_second_factor(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose(&pool).await;
    let ana = app.member("ana").await;
    let secret = two_factor_on(&app, &ana.auth).await;
    without_password(&app, &pool, ana.account_id).await;
    idp.at(&app);
    let reply = sign_in_through(&app, &idp, "idp", json!({})).await;
    assert_eq!(
        reply.body["status"], "two_factor_required",
        "{}",
        reply.body
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0,
        "no link without the code"
    );
    let challenge = reply.body["challenge"].as_str().unwrap().to_owned();
    let now = app.clock.now().timestamp();
    let right = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(right.status, StatusCode::OK, "{}", right.body);
    let link = sqlx::query_scalar!("SELECT account_id FROM external_identities")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(link, ana.account_id.get());

    // Switched off between the provider and the code: no session.
    app.clock.advance(chrono::Duration::seconds(30));
    idp.at(&app);
    let reply = sign_in_through(&app, &idp, "idp", json!({})).await;
    let challenge = reply.body["challenge"].as_str().unwrap().to_owned();
    update(
        &app,
        switches(
            "idp",
            ProviderSwitches {
                enabled: false,
                ..ProviderSwitches::default()
            },
        ),
    )
    .await;
    let sessions = count(&pool, "SELECT count(*) FROM sessions").await;
    let now = app.clock.now().timestamp();
    let off = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(
        (off.status, off.code()),
        (StatusCode::FORBIDDEN, Some("provider_disabled")),
        "{}",
        off.body
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM sessions").await,
        sessions
    );
}

/// Sign-ups through a provider count as `/auth/register`'s do.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sign_ups_through_a_provider_are_counted_as_registrations(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    for n in 0..10 {
        let reply = sign_in(
            &app,
            &idp,
            json!({ "sub": format!("p{n}"), "email": format!("p{n}@example.com") }),
        )
        .await;
        assert_eq!(reply.body["new_account"], true, "{n}: {}", reply.body);
    }
    let reply = sign_in(
        &app,
        &idp,
        json!({ "sub": "p10", "email": "p10@example.com" }),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        reply.body
    );
    // A person already here still signs in.
    let back = sign_in(
        &app,
        &idp,
        json!({ "sub": "p0", "email": "p0@example.com" }),
    )
    .await;
    assert_eq!(back.body["new_account"], false, "{}", back.body);
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 10);
}

/// An `oid` names someone only within its tenant: with one tenant
/// configured, a token without `tid` names nobody. Userinfo must name the
/// token's person.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_microsoft_token_names_its_tenant(pool: PgPool) {
    let tid = "6d0c1f8e-1d2b-4c3a-9e8f-0a1b2c3d4e5f";
    let idp = serve(&format!("{{base}}/{tid}/v2.0")).await;
    let app = app_with(
        &pool,
        json!({
            "work": { "kind": "microsoft", "tenant": tid, "issuer": format!("{}/{{tenant}}/v2.0", idp.base), "client_id": CLIENT, "client_secret": SECRET },
        }),
    )
    .await;
    idp.at(&app);
    let iss = format!("{}/{tid}/v2.0", idp.base);
    let refused = |reply: Reply, case: &str| {
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNAUTHORIZED, Some("external_token_invalid")),
            "{case}: {}",
            reply.body
        );
    };
    refused(
        sign_in_through(&app, &idp, "work", json!({ "iss": iss, "oid": "object-1" })).await,
        "no tid",
    );
    refused(
        sign_in_through(
            &app,
            &idp,
            "work",
            json!({ "iss": iss, "oid": "object-1", "tid": "t".repeat(65) }),
        )
        .await,
        "a tid too long",
    );
    *idp.userinfo.lock().unwrap() = json!({ "email": "dan@contoso.example" });
    refused(
        sign_in_through(
            &app,
            &idp,
            "work",
            json!({ "iss": iss, "oid": "object-1", "tid": tid, "email": null }),
        )
        .await,
        "userinfo naming nobody",
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM accounts").await, 0);
    let reply = sign_in_through(
        &app,
        &idp,
        "work",
        json!({ "iss": iss, "oid": "object-1", "tid": tid }),
    )
    .await;
    assert_eq!(reply.body["new_account"], true, "{}", reply.body);
}

/// Where passwords are off, the mail `forgotPassword` sends recovers the
/// account: someone who signed up with another's address through a
/// provider that never proved it loses it to the mailbox's holder, who
/// then signs in through a provider that verified the address.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn with_passwords_off_the_mailbox_takes_an_address_back(pool: PgPool) {
    let (app, idp, loose) = trusted_and_loose(&pool).await;
    update(
        &app,
        SignInSettings {
            password: false,
            ..switches(
                "idp",
                ProviderSwitches {
                    link_by_verified_email: Some(true),
                    ..ProviderSwitches::default()
                },
            )
        },
    )
    .await;
    let mallory = sign_in_through(
        &app,
        &loose,
        "loose",
        json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" }),
    )
    .await;
    let mallory = bearer(&mallory);
    let account = app.get("/api/v1/me", &mallory).await.body["account"]["id"].clone();
    // She confirms through her provider and gives the account a password,
    // for when passwords are on again.
    let started = start(&app, "loose", &mallory, json!({ "purpose": "confirm" })).await;
    let code = loose.approve(
        &started,
        json!({ "sub": "mallory", "email": "vic@example.com" }),
    );
    let confirmed = callback(&app, "loose", &mallory, &code, &started).await;
    assert_eq!(confirmed.body["status"], "confirmed", "{}", confirmed.body);
    let set = app
        .post(
            "/api/v1/me/password",
            &mallory,
            json!({ "new_password": "mallory's long passphrase" }),
        )
        .await;
    assert_eq!(set.status, StatusCode::NO_CONTENT, "{}", set.body);

    // Vic's own provider verified the address, but the account isn't hers
    // to be joined to yet.
    let vic_at_idp = json!({ "sub": "vic", "email": "vic@example.com" });
    link_required(&sign_in_through(&app, &idp, "idp", vic_at_idp.clone()).await);

    // She has a link mailed to the address: it recovers the account, with
    // no password asked or set.
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "vic@example.com" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let mail = last_mail_to(&app, "vic@example.com").await;
    assert!(mail.contains("/recover-account?token="), "{mail}");
    let token = link_token(&mail);
    let with_password = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "vic's own passphrase" }),
        )
        .await;
    assert_eq!(
        (with_password.status, with_password.code()),
        (StatusCode::FORBIDDEN, Some("password_sign_in_off")),
        "{}",
        with_password.body
    );
    let recovered = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "client": "native" }),
        )
        .await;
    assert_eq!(recovered.status, StatusCode::OK, "{}", recovered.body);
    // The recovery signs her in.
    let recovered = bearer(&recovered);
    assert_eq!(
        app.get("/api/v1/me", &recovered).await.body["account"]["id"],
        account
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM accounts WHERE password_hash IS NOT NULL"
        )
        .await,
        0
    );
    assert_eq!(
        app.get("/api/v1/me", &mallory).await.status,
        StatusCode::UNAUTHORIZED
    );
    // The link was spent.
    let again = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token }),
        )
        .await;
    assert_eq!(again.code(), Some("invalid_token"));

    // Mallory's provider no longer reaches it; Vic's joins her, the address
    // confirmed by the link.
    link_required(
        &sign_in_through(
            &app,
            &loose,
            "loose",
            json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" }),
        )
        .await,
    );
    let vic = bearer(&sign_in_through(&app, &idp, "idp", vic_at_idp).await);
    let me = app.get("/api/v1/me", &vic).await;
    assert_eq!(me.body["account"]["id"], account);
    assert_eq!(me.body["account"]["email_verified"], true);
    assert_eq!(me.body["account"]["has_password"], false);
}

/// A reset where passwords are on still needs the new password.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reset_with_passwords_on_needs_the_password(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    let email = app.get("/api/v1/me", &ana.auth).await.body["account"]["email"]
        .as_str()
        .unwrap()
        .to_owned();
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": email }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED);
    let mail = last_mail_to(&app, &email).await;
    assert!(mail.contains("/reset-password?token="), "{mail}");
    let token = link_token(&mail);
    let missing = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token }),
        )
        .await;
    assert_eq!(
        (missing.status, missing.body["errors"][0]["field"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("password")),
        "{}",
        missing.body
    );
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "ana's newer passphrase" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.body);
}

/// An account without a password whose provider can't confirm it (no
/// `auth_time`) confirms with a link mailed to its verified address,
/// posted by the session that asked.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_without_a_password_confirms_by_mail(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = bearer(&sign_in(&app, &idp, json!({})).await);
    // Her provider says nothing of when she signed in.
    let started = start(&app, "idp", &ana, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, json!({ "auth_time": null }));
    let stale = callback(&app, "idp", &ana, &code, &started).await;
    assert_eq!(stale.code(), Some("external_token_invalid"));

    // A guest asks nothing.
    assert_eq!(
        app.post("/api/v1/me/confirm/email", &Auth::None, json!({}))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    // An account with a password confirms with it.
    let cy = app.member("cyril").await;
    let reply = app
        .post("/api/v1/me/confirm/email", &cy.auth, json!({}))
        .await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::CONFLICT, Some("confirm_with_password")),
        "{}",
        reply.body
    );
    // An address not confirmed confirms nobody.
    let bo = bearer(
        &sign_in(
            &app,
            &idp,
            json!({ "sub": "bo", "email": "bo@example.com", "email_verified": false }),
        )
        .await,
    );
    let reply = app.post("/api/v1/me/confirm/email", &bo, json!({})).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::FORBIDDEN, Some("email_unverified")),
        "{}",
        reply.body
    );

    let ask = app.post("/api/v1/me/confirm/email", &ana, json!({})).await;
    assert_eq!(ask.status, StatusCode::ACCEPTED, "{}", ask.body);
    let mail = last_mail_to(&app, "ana@example.com").await;
    assert!(mail.contains("/confirm?token="), "{mail}");
    let token = link_token(&mail);
    // Another account's session, or another of hers, can't use it.
    let ana_elsewhere = bearer(&sign_in(&app, &idp, json!({})).await);
    for (who, auth) in [("bo", &bo), ("another session", &ana_elsewhere)] {
        let reply = app
            .post("/api/v1/me/confirm", auth, json!({ "email_token": token }))
            .await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::UNAUTHORIZED, Some("invalid_token")),
            "{who}: {}",
            reply.body
        );
    }
    let confirmed = app
        .post("/api/v1/me/confirm", &ana, json!({ "email_token": token }))
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    assert!(confirmed.body["until"].is_string());
    let again = app
        .post("/api/v1/me/confirm", &ana, json!({ "email_token": token }))
        .await;
    assert_eq!(again.code(), Some("invalid_token"));
    // The window stands for the password where one is asked.
    let deleted = app.post("/api/v1/me/delete", &ana, json!({})).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);

    // A link expires.
    let dee = bearer(
        &sign_in(
            &app,
            &idp,
            json!({ "sub": "dee", "email": "dee@example.com" }),
        )
        .await,
    );
    let ask = app.post("/api/v1/me/confirm/email", &dee, json!({})).await;
    assert_eq!(ask.status, StatusCode::ACCEPTED, "{}", ask.body);
    let token = link_token(&last_mail_to(&app, "dee@example.com").await);
    sqlx::query("UPDATE auth_tokens SET expires_at = now() - interval '1 second' WHERE purpose = 'email_confirm'")
        .execute(&pool)
        .await
        .unwrap();
    let expired = app
        .post("/api/v1/me/confirm", &dee, json!({ "email_token": token }))
        .await;
    assert_eq!(expired.code(), Some("invalid_token"), "{}", expired.body);

    // With two-factor on, the code is asked with the link.
    let secret = two_factor_on(&app, &dee).await;
    let ask = app.post("/api/v1/me/confirm/email", &dee, json!({})).await;
    assert_eq!(ask.status, StatusCode::ACCEPTED, "{}", ask.body);
    let token = link_token(&last_mail_to(&app, "dee@example.com").await);
    let missing = app
        .post("/api/v1/me/confirm", &dee, json!({ "email_token": token }))
        .await;
    assert_eq!(
        (missing.status, missing.body["errors"][0]["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("code_required")),
        "{}",
        missing.body
    );
    let now = app.clock.now().timestamp();
    let confirmed = app
        .post(
            "/api/v1/me/confirm",
            &dee,
            json!({ "email_token": token, "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
}

/// The passwords-off site of `trusted_and_loose`.
async fn trusted_and_loose_without_passwords(pool: &PgPool) -> (TestApp, Arc<Idp>, Arc<Idp>) {
    let (app, idp, loose) = trusted_and_loose(pool).await;
    update(
        &app,
        SignInSettings {
            password: false,
            ..switches(
                "idp",
                ProviderSwitches {
                    link_by_verified_email: Some(true),
                    ..ProviderSwitches::default()
                },
            )
        },
    )
    .await;
    (app, idp, loose)
}

/// Recovers the account at `email` from the mailed link, as an app.
async fn recover(app: &TestApp, email: &str) -> Reply {
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": email }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let token = link_token(&last_mail_to(app, email).await);
    app.post(
        "/api/v1/auth/password/reset",
        &Auth::None,
        json!({ "token": token, "client": "native" }),
    )
    .await
}

/// Someone who signed up with another's address and turned two-factor on
/// keeps a second step open while the mailbox's holder recovers the
/// account: it doesn't sign her back in, and her authenticator goes, since
/// she never proved the address either.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_step_held_open_doesnt_outlive_a_recovery(pool: PgPool) {
    let (app, _idp, loose) = trusted_and_loose_without_passwords(&pool).await;
    let as_vic = json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" });
    let mallory = bearer(&sign_in_through(&app, &loose, "loose", as_vic.clone()).await);
    let secret = two_factor_on(&app, &mallory).await;
    let open = sign_in_through(&app, &loose, "loose", as_vic.clone()).await;
    assert_eq!(open.body["status"], "two_factor_required", "{}", open.body);
    let challenge = open.body["challenge"].as_str().unwrap().to_owned();

    let vic = recover(&app, "vic@example.com").await;
    assert_eq!(vic.status, StatusCode::OK, "{}", vic.body);
    // Signed in at once: the second factor was Mallory's.
    let vic = bearer(&vic);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM recovery_codes").await, 0);

    let now = app.clock.now().timestamp();
    let late = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(
        (late.status, late.code()),
        (StatusCode::UNAUTHORIZED, Some("invalid_token")),
        "{}",
        late.body
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM sessions WHERE revoked_at IS NULL"
        )
        .await,
        1
    );
    let me = app.get("/api/v1/me", &vic).await;
    assert_eq!(me.body["account"]["email_verified"], true);
    link_required(&sign_in_through(&app, &loose, "loose", as_vic).await);
}

/// A recovery of an account whose address was verified keeps its second
/// factor, and asks for it before signing in. Its only link is to a
/// provider the site no longer offers, so the mail recovers it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_recovery_asks_for_a_second_factor_the_owner_set(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose_without_passwords(&pool).await;
    let vic = bearer(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    let secret = two_factor_on(&app, &vic).await;
    idp_off(&app).await;
    let recovered = recover(&app, "vic@example.com").await;
    assert_eq!(
        (recovered.status, recovered.body["status"].as_str()),
        (StatusCode::OK, Some("two_factor_required")),
        "{}",
        recovered.body
    );
    assert_eq!(
        app.get("/api/v1/me", &vic).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Passwords being off doesn't refuse the recovery's second step.
    let now = app.clock.now().timestamp();
    let done = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": recovered.body["challenge"], "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
    let me = app.get("/api/v1/me", &bearer(&done)).await;
    assert_eq!(me.body["account"]["email"], "vic@example.com");
    // Her link vouches for the address: it stays.
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        1
    );
}

/// On a site whose only provider doesn't link by email (Microsoft's
/// defaults) and that has passwords off, the recovery still gets the
/// mailbox's holder back in, even when it drops their own link.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_recovery_signs_in_where_no_provider_links_by_email(pool: PgPool) {
    let loose = serve("{base}").await;
    let app = app_with(
        &pool,
        json!({
            "loose": { "kind": "oidc", "issuer": loose.base, "client_id": CLIENT, "client_secret": SECRET, "trust_email": false },
        }),
    )
    .await;
    loose.at(&app);
    update(
        &app,
        SignInSettings {
            password: false,
            ..SignInSettings::default()
        },
    )
    .await;
    let vic = bearer(
        &sign_in_through(
            &app,
            &loose,
            "loose",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    let account = app.get("/api/v1/me", &vic).await.body["account"]["id"].clone();
    let recovered = recover(&app, "vic@example.com").await;
    assert_eq!(recovered.status, StatusCode::OK, "{}", recovered.body);
    let recovered = bearer(&recovered);
    let me = app.get("/api/v1/me", &recovered).await;
    assert_eq!(me.body["account"]["id"], account);
    assert_eq!(me.body["account"]["email_verified"], true);
    assert_eq!(me.body["account"]["has_password"], false);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    // From the session she confirms by mail, for what needs it.
    let asked = app
        .post("/api/v1/me/confirm/email", &recovered, json!({}))
        .await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    assert_eq!(
        app.get("/api/v1/me", &vic).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// The passwords-off site of `trusted_and_loose` with `idp` switched off:
/// only `loose` is offered.
async fn idp_off(app: &TestApp) {
    update(
        app,
        SignInSettings {
            password: false,
            ..switches(
                "idp",
                ProviderSwitches {
                    enabled: false,
                    ..ProviderSwitches::default()
                },
            )
        },
    )
    .await;
}

/// The mails to `to` whose subject starts with `subject`.
async fn mails_to(app: &TestApp, to: &str, subject: &str) -> Vec<String> {
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.to == to && e.subject.starts_with(subject))
        .map(|e| e.body)
        .collect()
}

const TWO_FACTOR_OFF: &str = "Two-factor authentication was turned off";

/// Where passwords are off, a recovery mail to an account linked to a
/// provider still offered that vouches for its address names the
/// provider, with no link, and a reset link mailed before (while passwords
/// were on) starts no session: the provider's own checks stand.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_recovery_mail_sends_a_vouched_account_to_its_provider(pool: PgPool) {
    let idp = serve("{base}").await;
    let app = app_with(
        &pool,
        json!({
            "idp": { "kind": "oidc", "name": "Google", "issuer": idp.base, "client_id": CLIENT, "client_secret": SECRET },
        }),
    )
    .await;
    idp.at(&app);
    let vic = bearer(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    // A reset link, mailed while passwords were on.
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "vic@example.com" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let old = link_token(&last_mail_to(&app, "vic@example.com").await);
    update(
        &app,
        SignInSettings {
            password: false,
            ..SignInSettings::default()
        },
    )
    .await;

    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "vic@example.com" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let mails = mails_to(&app, "vic@example.com", "Sign in to").await;
    assert_eq!(mails.len(), 1, "{mails:?}");
    assert!(
        mails[0].contains("choose Google to sign in"),
        "{}",
        mails[0]
    );
    assert!(!mails[0].contains("token="), "{}", mails[0]);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM auth_tokens WHERE purpose = 'password_reset' AND used_at IS NULL"
        )
        .await,
        1
    );

    let refused = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": old, "client": "native" }),
        )
        .await;
    assert_eq!(
        (refused.status, refused.code()),
        (StatusCode::FORBIDDEN, Some("sign_in_with_provider")),
        "{}",
        refused.body
    );
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM sessions WHERE revoked_at IS NULL"
        )
        .await,
        1
    );
    assert_eq!(app.get("/api/v1/me", &vic).await.status, StatusCode::OK);
    // An address nobody has is answered the same.
    let nobody = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "nobody@example.com" }),
        )
        .await;
    assert_eq!(nobody.status, StatusCode::ACCEPTED, "{}", nobody.body);
}

/// Where passwords are off, an account whose only link is to a provider
/// the site no longer offers recovers by mail and is signed in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_recovery_signs_in_where_the_vouching_provider_is_no_longer_offered(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose_without_passwords(&pool).await;
    let vic = bearer(
        &sign_in_through(
            &app,
            &idp,
            "idp",
            json!({ "sub": "vic", "email": "vic@example.com" }),
        )
        .await,
    );
    let account = app.get("/api/v1/me", &vic).await.body["account"]["id"].clone();
    idp_off(&app).await;
    let recovered = recover(&app, "vic@example.com").await;
    assert_eq!(
        (recovered.status, recovered.body["status"].as_str()),
        (StatusCode::OK, Some("signed_in")),
        "{}",
        recovered.body
    );
    let me = app.get("/api/v1/me", &bearer(&recovered)).await;
    assert_eq!(me.body["account"]["id"], account);
}

/// Someone signs up with another's address through a provider that doesn't
/// vouch for it and turns two-factor on; the owner confirms the address
/// from the verification mail, then recovers: the squatter's link goes
/// with her second factor, so the owner gets in without her code, and
/// hears that two-factor went, once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_squatters_second_factor_goes_though_the_owner_verified_first(pool: PgPool) {
    let (app, _idp, loose) = trusted_and_loose_without_passwords(&pool).await;
    let as_vic = json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" });
    let mallory = bearer(&sign_in_through(&app, &loose, "loose", as_vic.clone()).await);
    two_factor_on(&app, &mallory).await;
    let verify = mails_to(&app, "vic@example.com", "Confirm your email").await;
    let token = link_token(&verify[0]);
    let verified = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": token }),
        )
        .await;
    assert_eq!(verified.status, StatusCode::NO_CONTENT, "{}", verified.body);

    let vic = recover(&app, "vic@example.com").await;
    assert_eq!(
        (vic.status, vic.body["status"].as_str()),
        (StatusCode::OK, Some("signed_in")),
        "{}",
        vic.body
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM recovery_codes").await, 0);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        mails_to(&app, "vic@example.com", TWO_FACTOR_OFF)
            .await
            .len(),
        1
    );
    let me = app.get("/api/v1/me", &bearer(&vic)).await;
    assert_eq!(me.body["account"]["two_factor"], false, "{}", me.body);
}

/// Where passwords are on, a reset of an account whose address was never
/// verified keeps its second factor: the mailbox alone doesn't take an
/// account that had two-factor on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reset_keeps_the_second_factor_of_an_unverified_address(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    let email = app.get("/api/v1/me", &ana.auth).await.body["account"]["email"]
        .as_str()
        .unwrap()
        .to_owned();
    let secret = two_factor_on(&app, &ana.auth).await;
    let codes = count(&pool, "SELECT count(*) FROM recovery_codes").await;
    assert!(codes > 0);
    sqlx::query("UPDATE accounts SET email_verified_at = NULL")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": email }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let token = link_token(&last_mail_to(&app, &email).await);
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "ana's newer passphrase" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.body);
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM totp_credentials WHERE enabled_at IS NOT NULL"
        )
        .await,
        1
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM recovery_codes").await,
        codes
    );
    assert!(mails_to(&app, &email, TWO_FACTOR_OFF).await.is_empty());
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": email, "password": "ana's newer passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(
        login.body["status"], "two_factor_required",
        "{}",
        login.body
    );
    let now = app.clock.now().timestamp();
    let done = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": login.body["challenge"], "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.body);
}

/// Where passwords are on, a reset that drops a link that never vouched
/// for the address drops the second factor with it, and says so once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reset_that_drops_a_squatter_drops_her_second_factor(pool: PgPool) {
    let (app, _idp, loose) = trusted_and_loose(&pool).await;
    let as_vic = json!({ "sub": "mallory", "email": "vic@example.com", "name": "Vic" });
    let mallory = bearer(&sign_in_through(&app, &loose, "loose", as_vic).await);
    two_factor_on(&app, &mallory).await;
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "vic@example.com" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let token = link_token(&last_mail_to(&app, "vic@example.com").await);
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "vic's own passphrase" }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.body);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM recovery_codes").await, 0);
    let notices = mails_to(&app, "vic@example.com", TWO_FACTOR_OFF).await;
    assert_eq!(notices.len(), 1, "{notices:?}");
    // The jobs run again send nothing more.
    assert_eq!(
        mails_to(&app, "vic@example.com", TWO_FACTOR_OFF)
            .await
            .len(),
        1
    );
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "vic@example.com", "password": "vic's own passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(login.body["status"], "signed_in", "{}", login.body);
}

/// A second step through a provider finishes only while the account is
/// active and still holds the link the sign-in came through.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_step_needs_the_link_and_an_active_account(pool: PgPool) {
    let (app, idp) = app(&pool).await;
    let ana = bearer(&sign_in(&app, &idp, json!({})).await);
    let secret = two_factor_on(&app, &ana).await;
    let reply = sign_in(&app, &idp, json!({})).await;
    assert_eq!(
        reply.body["status"], "two_factor_required",
        "{}",
        reply.body
    );
    let challenge = reply.body["challenge"].as_str().unwrap().to_owned();
    let now = app.clock.now().timestamp();
    let verify = || {
        app.post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now) }),
        )
    };

    sqlx::query("UPDATE accounts SET status = 'suspended'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let suspended = verify().await;
    assert_eq!(
        (suspended.status, suspended.code()),
        (StatusCode::FORBIDDEN, Some("account_suspended")),
        "{}",
        suspended.body
    );
    sqlx::query("UPDATE accounts SET status = 'active'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM external_identities")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let unlinked = verify().await;
    assert_eq!(
        (unlinked.status, unlinked.code()),
        (StatusCode::UNAUTHORIZED, Some("invalid_token")),
        "{}",
        unlinked.body
    );
}

/// Changing the password retires a second step someone holds open.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_password_retires_an_open_second_step(pool: PgPool) {
    let app = TestApp::new(&pool, Vec::new()).await;
    let ana = app.member("ana").await;
    let email = app.get("/api/v1/me", &ana.auth).await.body["account"]["email"]
        .as_str()
        .unwrap()
        .to_owned();
    let secret = two_factor_on(&app, &ana.auth).await;
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": email, "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(
        login.body["status"], "two_factor_required",
        "{}",
        login.body
    );
    let changed = app
        .post(
            "/api/v1/me/password",
            &ana.auth,
            json!({ "current_password": "a long passphrase", "new_password": "ana's newer passphrase" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.body);
    let now = app.clock.now().timestamp();
    let late = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": login.body["challenge"], "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(late.code(), Some("invalid_token"), "{}", late.body);
}

/// Signs `email` up through `idp`, turns two-factor on and answers the
/// account's secret.
async fn with_two_factor(app: &TestApp, idp: &Idp, provider: &str, claims: Value) -> String {
    let auth = bearer(&sign_in_through(app, idp, provider, claims).await);
    two_factor_on(app, &auth).await
}

/// Resets the password of `email` by its mailed link (passwords on).
async fn reset(app: &TestApp, email: &str, password: &str) {
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": email }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let token = link_token(&last_mail_to(app, email).await);
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": password }),
        )
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.body);
}

/// Signs in with a password and answers the status: `two_factor_required`
/// or `signed_in`.
async fn password_sign_in(app: &TestApp, email: &str, password: &str) -> String {
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": email, "password": password, "client": "native" }),
        )
        .await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.body);
    login.body["status"].as_str().unwrap().to_owned()
}

/// Ana signs up through a provider that vouches for her address, turns
/// two-factor on, and then changes her address (verified). A reset by
/// whoever holds the new mailbox drops her link, which no longer vouches,
/// and her second factor with it, saying so: the link proved the address
/// it was made with, but a squatter's does too (see
/// `a_squatter_at_a_trusted_provider_loses_her_second_factor_to_a_recovery`),
/// and nothing kept tells them apart (docs/sign-in-providers.md, "Not
/// done").
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reset_after_an_address_change_clears_the_second_factor(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose(&pool).await;
    with_two_factor(
        &app,
        &idp,
        "idp",
        json!({ "sub": "ana", "email": "ana@gmail.example" }),
    )
    .await;
    sqlx::query("UPDATE accounts SET email = 'ana@work.example', email_verified_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    reset(&app, "ana@work.example", "a passphrase of her own").await;
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM recovery_codes").await, 0);
    assert_eq!(
        mails_to(&app, "ana@work.example", TWO_FACTOR_OFF)
            .await
            .len(),
        1
    );
    assert_eq!(
        password_sign_in(&app, "ana@work.example", "a passphrase of her own").await,
        "signed_in"
    );
}

/// The same where passwords are off: the recovery signs the mailbox's
/// holder in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_recovery_after_an_address_change_clears_the_second_factor(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose_without_passwords(&pool).await;
    with_two_factor(
        &app,
        &idp,
        "idp",
        json!({ "sub": "ana", "email": "ana@gmail.example" }),
    )
    .await;
    sqlx::query("UPDATE accounts SET email = 'ana@work.example', email_verified_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    let recovered = recover(&app, "ana@work.example").await;
    assert_eq!(
        (recovered.status, recovered.body["status"].as_str()),
        (StatusCode::OK, Some("signed_in")),
        "{}",
        recovered.body
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
}

/// A link to a provider since removed from the configuration goes at a
/// reset, and the second factor with it: whoever is at it may have been a
/// squatter whose provider verified some other address.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reset_clears_the_second_factor_of_a_removed_providers_link(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose(&pool).await;
    with_two_factor(
        &app,
        &idp,
        "idp",
        json!({ "sub": "ana", "email": "ana@example.com" }),
    )
    .await;
    // As if `gone` had been taken out of una.toml.
    sqlx::query("UPDATE external_identities SET provider = 'gone'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    reset(&app, "ana@example.com", "a passphrase of her own").await;
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(
        password_sign_in(&app, "ana@example.com", "a passphrase of her own").await,
        "signed_in"
    );
}

/// Mallory signs up through the trusted provider with her own address,
/// confirms there, moves the account to vic@example.com (`/me/email`),
/// gives it a password when `password` is set, and turns two-factor on.
/// Answers her session.
async fn squat_from_a_trusted_provider(app: &TestApp, idp: &Idp, password: bool) -> Auth {
    let hers = json!({ "sub": "mallory", "email": "mallory@gmail.example" });
    let mallory = bearer(&sign_in_through(app, idp, "idp", hers.clone()).await);
    let started = start(app, "idp", &mallory, json!({ "purpose": "confirm" })).await;
    let code = idp.approve(&started, hers);
    let confirmed = callback(app, "idp", &mallory, &code, &started).await;
    assert_eq!(confirmed.body["status"], "confirmed", "{}", confirmed.body);
    let moved = app
        .post(
            "/api/v1/me/email",
            &mallory,
            json!({ "email": "vic@example.com" }),
        )
        .await;
    assert_eq!(moved.status, StatusCode::NO_CONTENT, "{}", moved.body);
    if password {
        let set = app
            .post(
                "/api/v1/me/password",
                &mallory,
                json!({ "new_password": "mallory's long passphrase" }),
            )
            .await;
        assert_eq!(set.status, StatusCode::NO_CONTENT, "{}", set.body);
    }
    two_factor_on(app, &mallory).await;
    mallory
}

/// Where passwords are off, Mallory moves an account she made through the
/// trusted provider onto Vic's address and turns two-factor on; Vic opens
/// the verification mail, then recovers. Mallory's link is one her
/// provider verified, for her own address, but it goes with her second
/// factor, so Vic gets in without her code.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_squatter_at_a_trusted_provider_loses_her_second_factor_to_a_recovery(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose_without_passwords(&pool).await;
    let mallory = squat_from_a_trusted_provider(&app, &idp, false).await;
    let verify = mails_to(&app, "vic@example.com", "Confirm your email").await;
    let verified = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": link_token(&verify[0]) }),
        )
        .await;
    assert_eq!(verified.status, StatusCode::NO_CONTENT, "{}", verified.body);
    let me = app.get("/api/v1/me", &mallory).await;
    assert_eq!(me.body["account"]["email_verified"], true, "{}", me.body);

    let vic = recover(&app, "vic@example.com").await;
    assert_eq!(
        (vic.status, vic.body["status"].as_str()),
        (StatusCode::OK, Some("signed_in")),
        "{}",
        vic.body
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(count(&pool, "SELECT count(*) FROM recovery_codes").await, 0);
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        0
    );
    assert_eq!(
        mails_to(&app, "vic@example.com", TWO_FACTOR_OFF)
            .await
            .len(),
        1
    );
    assert_eq!(
        app.get("/api/v1/me", &mallory).await.status,
        StatusCode::UNAUTHORIZED
    );
}

/// Where passwords are on, the same squatter also gives the account a
/// password; Vic resets it without ever opening the verification mail,
/// and signs in with her own password and no code.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_squatter_at_a_trusted_provider_with_a_password_loses_her_second_factor(pool: PgPool) {
    let (app, idp, _loose) = trusted_and_loose(&pool).await;
    squat_from_a_trusted_provider(&app, &idp, true).await;
    reset(&app, "vic@example.com", "vic's own passphrase").await;
    assert_eq!(
        count(&pool, "SELECT count(*) FROM totp_credentials").await,
        0
    );
    assert_eq!(
        password_sign_in(&app, "vic@example.com", "vic's own passphrase").await,
        "signed_in"
    );
    let mallorys = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "vic@example.com", "password": "mallory's long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(
        mallorys.code(),
        Some("invalid_credentials"),
        "{}",
        mallorys.body
    );
}

const TENANT: &str = "6d0c1f8e-1d2b-4c3a-9e8f-0a1b2c3d4e5f";

/// A site whose only provider is Microsoft (`work`, one tenant), with its
/// defaults.
async fn microsoft(pool: &PgPool) -> (TestApp, Arc<Idp>) {
    let idp = serve(&format!("{{base}}/{TENANT}/v2.0")).await;
    let app = app_with(
        pool,
        json!({
            "work": { "kind": "microsoft", "tenant": TENANT, "issuer": format!("{}/{{tenant}}/v2.0", idp.base), "client_id": CLIENT, "client_secret": SECRET },
        }),
    )
    .await;
    idp.at(&app);
    (app, idp)
}

/// Microsoft's claims for `oid` at `email`, `xms_edov` saying whether the
/// address's domain is the tenant's. Its `email_verified` (the stand-in's
/// default) counts for nothing.
fn entra(idp: &Idp, oid: &str, email: &str, edov: bool) -> Value {
    let mut claims = json!({
        "iss": format!("{}/{TENANT}/v2.0", idp.base), "oid": oid, "tid": TENANT,
        "email": email, "email_verified": true,
    });
    if edov {
        claims["xms_edov"] = json!(true);
    }
    claims
}

/// Where passwords are off and Microsoft is the only provider, an account
/// whose Microsoft link vouches for its address (`xms_edov`) is sent to
/// Microsoft by a recovery mail, which holds no link. One whose link
/// doesn't (no `xms_edov`) recovers by the mail alone, which signs it in
/// and clears its second factor: nothing tells its owner from a squatter
/// (docs/sign-in-providers.md, "Not done").
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_microsoft_link_vouches_by_xms_edov_where_passwords_are_off(pool: PgPool) {
    let (app, idp) = microsoft(&pool).await;
    update(
        &app,
        SignInSettings {
            password: false,
            ..SignInSettings::default()
        },
    )
    .await;
    let admin = entra(&idp, "object-1", "ana@contoso.example", true);
    with_two_factor(&app, &idp, "work", admin).await;
    let forgot = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "ana@contoso.example" }),
        )
        .await;
    assert_eq!(forgot.status, StatusCode::ACCEPTED, "{}", forgot.body);
    let mail = last_mail_to(&app, "ana@contoso.example").await;
    assert!(mail.contains("choose Microsoft to sign in"), "{mail}");
    assert!(!mail.contains("token="), "{mail}");

    let loose = entra(&idp, "object-2", "bo@fabrikam.example", false);
    with_two_factor(&app, &idp, "work", loose).await;
    let recovered = recover(&app, "bo@fabrikam.example").await;
    assert_eq!(
        (recovered.status, recovered.body["status"].as_str()),
        (StatusCode::OK, Some("signed_in")),
        "{}",
        recovered.body
    );
    // Ana's second factor stands; Bo's went with his link.
    assert_eq!(
        count(
            &pool,
            "SELECT count(*) FROM totp_credentials WHERE enabled_at IS NOT NULL"
        )
        .await,
        1
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        1
    );
}

/// Where passwords are on, a reset keeps the second factor of an account
/// whose Microsoft link vouches for its address (`xms_edov`), and clears
/// it for one whose link doesn't.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reset_keeps_the_second_factor_of_a_vouched_microsoft_account(pool: PgPool) {
    let (app, idp) = microsoft(&pool).await;
    let ana = entra(&idp, "object-1", "ana@contoso.example", true);
    with_two_factor(&app, &idp, "work", ana).await;
    reset(&app, "ana@contoso.example", "ana's own passphrase").await;
    assert_eq!(
        password_sign_in(&app, "ana@contoso.example", "ana's own passphrase").await,
        "two_factor_required"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        1
    );

    let bo = entra(&idp, "object-2", "bo@fabrikam.example", false);
    with_two_factor(&app, &idp, "work", bo).await;
    reset(&app, "bo@fabrikam.example", "bo's own passphrase").await;
    assert_eq!(
        password_sign_in(&app, "bo@fabrikam.example", "bo's own passphrase").await,
        "signed_in"
    );
    assert_eq!(
        count(&pool, "SELECT count(*) FROM external_identities").await,
        1
    );
}
