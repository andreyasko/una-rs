//! An identity provider standing in on this machine for the tests of
//! sign-in through one (the tests set `sign_in.allow_private_networks`):
//! a discovery document, keys, a token endpoint that holds the code to
//! its PKCE challenge, and userinfo. The test plays the person at the
//! provider: it reads the authorization URL `start` answers and approves
//! a code for it.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::get;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use una_core::Clock;
use una_identity::external::{ProviderSwitches, SignInSettings};
use una_kernel::jose::SigningKey;
use una_kernel::outbound::Url;
use una_testkit::{Auth, Reply, TestApp};

pub const CLIENT: &str = "web-client";
pub const SECRET: &str = "s3cret";

/// What the stand-in provider gives for a code it approved.
pub struct Grant {
    pub challenge: String,
    pub redirect_uri: String,
    /// The id token's claims; `iat` and `exp` are set when it's asked for.
    pub claims: Value,
    /// Signs with another key under the published key's id.
    pub forged: bool,
    /// Answers this token as it is.
    pub raw: Option<String>,
}

/// The stand-in provider.
pub struct Idp {
    pub base: String,
    /// What its document names as the issuer; `{base}` is its own URL.
    pub names: String,
    pub key: SigningKey,
    pub impostor: SigningKey,
    pub jwk: Value,
    pub grants: Mutex<HashMap<String, Grant>>,
    /// The time its tokens are issued at: the app's clock.
    pub now: AtomicI64,
    pub codes: AtomicUsize,
    pub token_calls: AtomicUsize,
    /// The userinfo endpoint's answer.
    pub userinfo: Mutex<Value>,
    /// An account whose sessions end while the provider answers a code:
    /// what a reset or a sign-out does between a callback's arrival and
    /// its end.
    pub ends_sessions_of: Mutex<Option<(PgPool, i64)>>,
}

pub fn es256(seed: u8) -> (SigningKey, Value) {
    let key = SigningKey::es256_raw(&[seed; 32]).unwrap();
    let point = key.es256_public().unwrap();
    let jwk = json!({
        "kty": "EC", "crv": "P-256", "kid": "k1", "use": "sig", "alg": "ES256",
        "x": URL_SAFE_NO_PAD.encode(&point[1..33]), "y": URL_SAFE_NO_PAD.encode(&point[33..]),
    });
    (key, jwk)
}

impl Idp {
    pub fn issuer(&self) -> String {
        self.names.replace("{base}", &self.base)
    }

    /// The person approves the sign-in `started`: a code for a token of
    /// the default claims, changed by `extra` (a `null` removes one).
    pub fn approve(&self, started: &Started, extra: Value) -> String {
        self.approve_with(started, extra, false, None)
    }

    pub fn approve_with(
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

    pub fn token_calls(&self) -> usize {
        self.token_calls.load(Ordering::SeqCst)
    }

    pub fn now(&self) -> i64 {
        self.now.load(Ordering::SeqCst)
    }

    /// Issues tokens at the app's time.
    pub fn at(&self, app: &TestApp) {
        self.now
            .store(app.clock.now().timestamp(), Ordering::SeqCst);
    }
}

pub async fn document(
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
pub async fn token(
    State(idp): State<Arc<Idp>>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, axum::Json<Value>) {
    idp.token_calls.fetch_add(1, Ordering::SeqCst);
    let ends = idp.ends_sessions_of.lock().unwrap().take();
    if let Some((pool, account)) = ends {
        sqlx::query("UPDATE sessions SET revoked_at = now() WHERE account_id = $1")
            .bind(account)
            .execute(&pool)
            .await
            .unwrap();
    }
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

pub async fn userinfo(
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
pub async fn serve(names: &str) -> Arc<Idp> {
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
        ends_sessions_of: Mutex::default(),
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
pub async fn app_with(pool: &PgPool, providers: Value) -> TestApp {
    TestApp::with_config(pool, Vec::new(), |config| {
        config.sections.insert(
            "sign_in".into(),
            json!({ "allow_private_networks": true, "providers": providers }),
        );
    })
    .await
}

pub async fn app(pool: &PgPool) -> (TestApp, Arc<Idp>) {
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
pub struct Started {
    pub flow: String,
    pub state: String,
    pub nonce: String,
    pub challenge: String,
    pub redirect_uri: String,
    pub query: HashMap<String, String>,
}

pub async fn start_as(app: &TestApp, provider: &str, auth: &Auth, body: Value) -> Reply {
    app.post(
        &format!("/api/v1/auth/external/{provider}/start"),
        auth,
        body,
    )
    .await
}

pub async fn start(app: &TestApp, provider: &str, auth: &Auth, body: Value) -> Started {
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

pub async fn callback(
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
pub async fn sign_in(app: &TestApp, idp: &Idp, extra: Value) -> Reply {
    let started = start(app, "idp", &Auth::None, json!({ "client": "native" })).await;
    let code = idp.approve(&started, extra);
    callback(app, "idp", &Auth::None, &code, &started).await
}

pub fn bearer(reply: &Reply) -> Auth {
    assert_eq!(reply.body["status"], "signed_in", "{}", reply.body);
    Auth::Bearer(reply.body["session"]["token"].as_str().unwrap().to_owned())
}

pub async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

pub fn totp(secret_b32: &str, unix: i64) -> String {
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

/// Marks the session `auth` signs in with as confirmed just now, however
/// its account would confirm (a password, a provider, a mail): what
/// turning two-factor on asks first.
pub async fn confirmed(app: &TestApp, auth: &Auth) {
    let sessions = app.get("/api/v1/me/sessions", auth).await;
    let current = sessions
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["current"] == true)
        .unwrap();
    let id: i64 = current["id"].as_str().unwrap().parse().unwrap();
    sqlx::query("UPDATE sessions SET confirmed_at = now() WHERE id = $1")
        .bind(id)
        .execute(app.state().db().rw())
        .await
        .unwrap();
}

/// Turns two-factor on for the account, as a session that confirmed it's
/// the owner does; answers its secret.
pub async fn two_factor_on(app: &TestApp, auth: &Auth) -> String {
    confirmed(app, auth).await;
    let setup = app.post("/api/v1/me/2fa/totp", auth, json!({})).await;
    assert_eq!(setup.status, StatusCode::OK, "{}", setup.body);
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

pub async fn update<T: una_kernel::SettingsGroup>(app: &TestApp, value: T) {
    let state = app.state();
    state.settings().update(state.db(), value).await.unwrap();
}

pub fn switches(id: &str, switches: ProviderSwitches) -> SignInSettings {
    SignInSettings {
        providers: [(id.to_owned(), switches)].into(),
        ..SignInSettings::default()
    }
}
