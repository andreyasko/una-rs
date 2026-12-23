#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Response;
use chrono::{TimeZone, Utc};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha1::Sha1;
use sqlx::PgPool;
use tower::ServiceExt;
use una_core::{Clock, ManualClock};
use una_db::Db;
use una_identity::{IdentityModule, IdentitySettings};
use una_kernel::{AppState, Config, Kernel, KernelOptions, Module, Registry};
use una_mail::{MailModule, Mailer, SentEmail};

struct App {
    router: Router,
    kernel: Kernel,
    clock: Arc<ManualClock>,
}

async fn app(pool: &PgPool) -> App {
    let mut config = Config::for_tests();
    config
        .sections
        .insert("mail".into(), json!({ "transport": "capture" }));
    config.http.app_url = Some("https://app.example".into());
    let modules: Vec<Arc<dyn Module>> = vec![
        Arc::new(una_api::SystemModule),
        Arc::new(una_acl::AclModule),
        Arc::new(MailModule),
        Arc::new(IdentityModule),
    ];
    let clock = Arc::new(ManualClock::new(
        Utc.with_ymd_and_hms(2026, 11, 3, 12, 0, 0).unwrap(),
    ));
    let options = KernelOptions {
        clock: Some(clock.clone() as Arc<dyn Clock>),
        metrics: None,
        redeliver: true,
        ids: una_kernel::IdSource::Fixed(0),
    };
    let mut kernel = Kernel::new(
        config,
        Registry::build(&modules).unwrap(),
        Db::from_pool(pool.clone()),
        options,
    )
    .await
    .unwrap();
    let router = una_api::app(&mut kernel);
    App {
        router,
        kernel,
        clock,
    }
}

impl App {
    fn state(&self) -> &AppState {
        self.kernel.state()
    }

    async fn emails(&self) -> Vec<SentEmail> {
        self.kernel.run_pending().await.unwrap();
        self.state().ext::<Mailer>().captured()
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, Value, Vec<String>) {
        let response: Response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|v| v.to_str().unwrap().to_owned())
            .collect();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, body, cookies)
    }

    async fn call(
        &self,
        method: Method,
        uri: &str,
        auth: &Auth,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        match auth {
            Auth::None => {}
            Auth::Bearer(token) => {
                request = request.header(header::AUTHORIZATION, format!("Bearer {token}"))
            }
            Auth::Cookie { session, csrf } => {
                request = request.header(header::COOKIE, format!("una_session={session}"));
                if let Some(csrf) = csrf {
                    request = request.header("x-csrf-token", csrf);
                }
            }
        }
        let request = match body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let (status, body, _) = self.send(request).await;
        (status, body)
    }

    async fn post(&self, uri: &str, auth: &Auth, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, uri, auth, Some(body)).await
    }

    async fn get(&self, uri: &str, auth: &Auth) -> (StatusCode, Value) {
        self.call(Method::GET, uri, auth, None).await
    }

    /// Registers a native client and returns its bearer token.
    async fn register(&self, email: &str, handle: &str) -> Auth {
        let (status, body) = self
            .post(
                "/api/v1/auth/register",
                &Auth::None,
                json!({ "email": email, "password": "a long passphrase", "display_name": "Ana", "handle": handle, "client": "native" }),
            )
            .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        Auth::Bearer(body["session"]["token"].as_str().unwrap().to_owned())
    }

    async fn verify_latest_email(&self) {
        let token = link_token(&self.emails().await.last().unwrap().body);
        let (status, _) = self
            .post(
                "/api/v1/auth/email/verify",
                &Auth::None,
                json!({ "token": token }),
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
}

enum Auth {
    None,
    Bearer(String),
    Cookie {
        session: String,
        csrf: Option<String>,
    },
}

fn cookie_value(cookies: &[String], name: &str) -> String {
    cookies
        .iter()
        .find_map(|c| c.strip_prefix(&format!("{name}=")))
        .map(|rest| rest.split(';').next().unwrap().to_owned())
        .unwrap()
}

fn link_token(body: &str) -> String {
    let start = body.find("token=").unwrap() + "token=".len();
    body[start..].split_whitespace().next().unwrap().to_owned()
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn web_registration_verification_and_csrf(pool: PgPool) {
    let app = app(&pool).await;
    let request = Request::post("/api/v1/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({ "email": "Ana@Example.com", "password": "a long passphrase", "display_name": " Ana Lee " }).to_string(),
        ))
        .unwrap();
    let (status, body, cookies) = app.send(request).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["profile"]["display_name"], "Ana Lee");
    assert!(
        body["session"]["token"].is_null(),
        "web sessions never expose the token"
    );
    assert!(
        cookies
            .iter()
            .any(|c| c.starts_with("una_session=") && c.contains("HttpOnly"))
    );
    let session = cookie_value(&cookies, "una_session");
    let csrf = body["session"]["csrf_token"].as_str().unwrap().to_owned();
    assert_eq!(cookie_value(&cookies, "una_csrf"), csrf);

    let reading = Auth::Cookie {
        session: session.clone(),
        csrf: None,
    };
    let (_, me) = app.get("/api/v1/me", &reading).await;
    assert_eq!(me["roles"], json!(["unconfirmed"]));
    assert_eq!(me["account"]["email_verified"], false);

    let emails = app.emails().await;
    assert_eq!(emails.len(), 1);
    assert_eq!(emails[0].subject, "Confirm your email for UNA");
    assert!(
        emails[0]
            .body
            .contains("https://app.example/verify-email?token=")
    );
    app.verify_latest_email().await;
    let (_, me) = app.get("/api/v1/me", &reading).await;
    assert_eq!(me["roles"], json!(["member"]));
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("identity.profiles.create"))
    );

    // Cookie sessions need the CSRF header on unsafe requests.
    let (status, body) = app.post("/api/v1/auth/logout", &reading, json!({})).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("csrf_failed"))
    );
    let writing = Auth::Cookie {
        session: session.clone(),
        csrf: Some(csrf),
    };
    assert_eq!(
        app.post("/api/v1/auth/logout", &writing, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get("/api/v1/me", &reading).await.0,
        StatusCode::UNAUTHORIZED
    );

    // A web session token doesn't work as a bearer token.
    assert_eq!(
        app.get("/api/v1/me", &Auth::Bearer(session)).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn foreign_origins_cannot_post(pool: PgPool) {
    let app = app(&pool).await;
    let request = |origin: &str| {
        Request::post("/api/v1/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ORIGIN, origin)
            .body(Body::from(
                json!({ "email": "x@example.com", "password": "nope nope nope" }).to_string(),
            ))
            .unwrap()
    };
    let (status, body, _) = app.send(request("https://evil.example")).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("origin_not_allowed"))
    );
    let (status, _, _) = app.send(request("https://app.example")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sign_in_errors_and_limits(pool: PgPool) {
    let app = app(&pool).await;
    app.register("ana@example.com", "ana").await;

    let (status, body) = app
        .post("/api/v1/auth/register", &Auth::None, json!({ "email": "ANA@example.com", "password": "another passphrase", "display_name": "Other" }))
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("email_taken"))
    );

    let (status, body) = app
        .post("/api/v1/auth/register", &Auth::None, json!({ "email": "bob@example.com", "password": "short", "display_name": "", "handle": "admin" }))
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<&str> = body["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields, ["password", "display_name", "handle"]);

    let login = |email: &str, password: &str| json!({ "email": email, "password": password, "client": "native" });
    for (email, password) in [
        ("ana@example.com", "wrong passphrase"),
        ("nobody@example.com", "a long passphrase"),
    ] {
        let (status, body) = app
            .post("/api/v1/auth/login", &Auth::None, login(email, password))
            .await;
        assert_eq!(
            (status, body["code"].as_str()),
            (StatusCode::UNAUTHORIZED, Some("invalid_credentials"))
        );
    }
    let (status, body) = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            login("ANA@EXAMPLE.COM", "a long passphrase"),
        )
        .await;
    assert_eq!(
        (status, body["status"].as_str()),
        (StatusCode::OK, Some("signed_in"))
    );
    let token = body["session"]["token"].as_str().unwrap();
    assert_eq!(
        app.get("/api/v1/me", &Auth::Bearer(token.into())).await.0,
        StatusCode::OK
    );
    assert_eq!(
        app.get("/api/v1/me", &Auth::Bearer("forged".into()))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );

    // Ten attempts per email per 15 minutes; two were used above.
    let mut last = StatusCode::OK;
    for _ in 0..9 {
        last = app
            .post(
                "/api/v1/auth/login",
                &Auth::None,
                login("ana@example.com", "wrong passphrase"),
            )
            .await
            .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);

    sqlx::query("UPDATE accounts SET status = 'suspended'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM rate_limits")
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            login("ana@example.com", "a long passphrase"),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("account_suspended"))
    );
    let (_, me) = app.get("/api/v1/me", &Auth::Bearer(token.into())).await;
    assert_eq!(me["roles"], json!(["suspended"]));
    assert_eq!(me["permissions"], json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn password_reset_signs_out_everywhere(pool: PgPool) {
    let app = app(&pool).await;
    let old_session = app.register("ana@example.com", "ana").await;
    app.emails().await;

    assert_eq!(
        app.post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "nobody@example.com" })
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        app.emails().await.len(),
        1,
        "no email for unknown addresses"
    );
    assert_eq!(
        app.post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "ana@example.com" })
        )
        .await
        .0,
        StatusCode::ACCEPTED
    );
    let email = app.emails().await.pop().unwrap();
    assert_eq!(email.subject, "Reset your UNA password");
    let token = link_token(&email.body);

    let weak = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "short" }),
        )
        .await;
    assert_eq!(weak.0, StatusCode::UNPROCESSABLE_ENTITY);
    let reset = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "a brand new passphrase" }),
        )
        .await;
    assert_eq!(reset.0, StatusCode::NO_CONTENT);
    let reused = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "yet another passphrase" }),
        )
        .await;
    assert_eq!(reused.0, StatusCode::UNAUTHORIZED);

    assert_eq!(
        app.get("/api/v1/me", &old_session).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, _) = app
        .post("/api/v1/auth/login", &Auth::None, json!({ "email": "ana@example.com", "password": "a brand new passphrase", "client": "native" }))
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn two_factor_sign_in(pool: PgPool) {
    let app = app(&pool).await;
    let auth = app.register("ana@example.com", "ana").await;
    // Turning it on asks who is there first.
    let (status, body) = app.post("/api/v1/me/2fa/totp", &auth, json!({})).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("confirmation_required"))
    );
    let (status, _) = app
        .post(
            "/api/v1/me/confirm",
            &auth,
            json!({ "password": "a long passphrase" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, setup) = app.post("/api/v1/me/2fa/totp", &auth, json!({})).await;
    assert_eq!(status, StatusCode::OK);
    let secret = setup["secret"].as_str().unwrap().to_owned();
    assert!(
        setup["otpauth_uri"]
            .as_str()
            .unwrap()
            .starts_with("otpauth://totp/UNA:ana%40example.com?")
    );

    let now = app.clock.now().timestamp();
    let (status, _) = app
        .post(
            "/api/v1/me/2fa/totp/confirm",
            &auth,
            json!({ "code": "000000" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, codes) = app
        .post(
            "/api/v1/me/2fa/totp/confirm",
            &auth,
            json!({ "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let recovery = codes["codes"][0].as_str().unwrap().to_owned();
    assert_eq!(codes["codes"].as_array().unwrap().len(), 10);

    let login = || {
        app.post("/api/v1/auth/login", &Auth::None, json!({ "email": "ana@example.com", "password": "a long passphrase", "client": "native" }))
    };
    let (status, body) = login().await;
    assert_eq!(
        (status, body["status"].as_str()),
        (StatusCode::OK, Some("two_factor_required"))
    );
    let challenge = body["challenge"].as_str().unwrap().to_owned();

    // The code used to confirm can't be replayed in the same time step.
    let replay = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now) }),
        )
        .await;
    assert_eq!(replay.1["code"], "invalid_code");
    app.clock.advance(chrono::Duration::seconds(30));
    let (status, body) = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now + 30) }),
        )
        .await;
    assert_eq!(
        (status, body["status"].as_str()),
        (StatusCode::OK, Some("signed_in")),
        "{body}"
    );
    let reused = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now + 30) }),
        )
        .await;
    assert_eq!(reused.1["code"], "invalid_token");

    // A recovery code works once.
    let challenge = login().await.1["challenge"].as_str().unwrap().to_owned();
    let ok = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": recovery.to_uppercase() }),
        )
        .await;
    assert_eq!(ok.0, StatusCode::OK);
    let challenge = login().await.1["challenge"].as_str().unwrap().to_owned();
    let again = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": recovery }),
        )
        .await;
    assert_eq!(again.0, StatusCode::UNAUTHORIZED);

    // Five wrong codes burn the challenge.
    for _ in 0..4 {
        app.post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": "123456" }),
        )
        .await;
    }
    let burned = app
        .post(
            "/api/v1/auth/2fa/verify",
            &Auth::None,
            json!({ "challenge": challenge, "code": totp(&secret, now + 30) }),
        )
        .await;
    assert_eq!(burned.1["code"], "invalid_token");

    // Fresh challenges don't buy more guesses: codes are counted per account too.
    let challenge = login().await.1["challenge"].as_str().unwrap().to_owned();
    let mut last = StatusCode::OK;
    for _ in 0..3 {
        last = app
            .post(
                "/api/v1/auth/2fa/verify",
                &Auth::None,
                json!({ "challenge": challenge, "code": "123456" }),
            )
            .await
            .0;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);

    // Turning it off takes the password and a code, not the password alone.
    let no_code = app
        .post(
            "/api/v1/me/2fa/totp/disable",
            &auth,
            json!({ "password": "a long passphrase", "code": "123456" }),
        )
        .await;
    assert_eq!(no_code.1["code"], "invalid_code");
    let recovery = codes["codes"][1].as_str().unwrap().to_owned();
    let disabled = app
        .post(
            "/api/v1/me/2fa/totp/disable",
            &auth,
            json!({ "password": "a long passphrase", "code": recovery }),
        )
        .await;
    assert_eq!(disabled.0, StatusCode::NO_CONTENT);
    assert_eq!(login().await.1["status"], "signed_in");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_session_cannot_guess_its_password_without_limit(pool: PgPool) {
    let app = app(&pool).await;
    let auth = app.register("ana@example.com", "ana").await;
    let guess = || {
        app.post(
            "/api/v1/me/password",
            &auth,
            json!({ "current_password": "not the passphrase", "new_password": "another long passphrase" }),
        )
    };
    for _ in 0..10 {
        assert_eq!(guess().await.1["code"], "invalid_credentials");
    }
    assert_eq!(guess().await.0, StatusCode::TOO_MANY_REQUESTS);
    // The other doors that ask for the password share the count.
    let delete = app
        .post(
            "/api/v1/me/delete",
            &auth,
            json!({ "current_password": "a long passphrase" }),
        )
        .await;
    assert_eq!(delete.0, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn imported_una_passwords_are_upgraded(pool: PgPool) {
    use md5::{Digest as _, Md5};
    let app = app(&pool).await;
    let md5: String = Md5::digest(b"old una password")
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let sha1: String = Sha1::digest(format!("{md5}s4lty").as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    sqlx::query("INSERT INTO accounts (id, email, password_hash, email_verified_at) VALUES (77, 'legacy@example.com', $1, now())")
        .bind(format!("una-legacy$s4lty${sha1}"))
        .execute(&pool)
        .await
        .unwrap();

    let login = json!({ "email": "legacy@example.com", "password": "old una password", "client": "native" });
    assert_eq!(
        app.post("/api/v1/auth/login", &Auth::None, login.clone())
            .await
            .0,
        StatusCode::OK
    );
    let stored: String = sqlx::query_scalar("SELECT password_hash FROM accounts WHERE id = 77")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(stored.starts_with("$argon2id$"));
    assert_eq!(
        app.post("/api/v1/auth/login", &Auth::None, login).await.0,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profiles_ownership_limits_and_switching(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.register("ana@example.com", "ana").await;
    app.verify_latest_email().await;
    let bob = app.register("bob@example.com", "bob").await;
    app.verify_latest_email().await;

    let (status, org) = app.post("/api/v1/profiles", &ana, json!({ "kind": "organization", "display_name": "Ana's Studio", "handle": "ana_studio" })).await;
    assert_eq!(status, StatusCode::CREATED, "{org}");
    let org_id = org["id"].as_str().unwrap().to_owned();
    assert!(
        org.get("account_id").is_none(),
        "profiles never reveal their account"
    );

    let (status, body) = app
        .get(&format!("/api/v1/profiles/{org_id}"), &Auth::None)
        .await;
    assert_eq!(
        (status, body["handle"].as_str()),
        (StatusCode::OK, Some("ana_studio"))
    );
    assert_eq!(
        app.get("/api/v1/profiles/by-handle/ANA_STUDIO", &Auth::None)
            .await
            .0,
        StatusCode::OK
    );

    let org_uri = format!("/api/v1/profiles/{org_id}");
    let (status, body) = app
        .call(
            Method::PATCH,
            &org_uri,
            &bob,
            Some(json!({ "display_name": "Mine now" })),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    let (status, body) = app
        .call(
            Method::PATCH,
            &org_uri,
            &ana,
            Some(json!({ "handle": "bob" })),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("handle_taken"))
    );
    let (status, body) = app
        .call(
            Method::PATCH,
            &org_uri,
            &ana,
            Some(json!({ "about": "We make things.", "handle": null })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (body["about"].as_str(), body["handle"].clone()),
        (Some("We make things."), Value::Null)
    );

    let (status, _) = app
        .call(
            Method::PUT,
            "/api/v1/me/active-profile",
            &ana,
            Some(json!({ "profile_id": org_id })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get("/api/v1/me", &ana).await.1["active_profile_id"],
        org_id.as_str()
    );
    let (_, bob_me) = app.get("/api/v1/me", &bob).await;
    let bob_profile = bob_me["profiles"][0]["id"].as_str().unwrap();
    let (status, _) = app
        .call(
            Method::PUT,
            "/api/v1/me/active-profile",
            &ana,
            Some(json!({ "profile_id": bob_profile })),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let settings = IdentitySettings {
        max_profiles_per_account: 2,
        ..IdentitySettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let (status, body) = app
        .post(
            "/api/v1/profiles",
            &ana,
            json!({ "kind": "person", "display_name": "Third" }),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("profile_limit"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pending_profiles_and_roles(pool: PgPool) {
    let app = app(&pool).await;
    let settings = IdentitySettings {
        auto_approve_profiles: false,
        require_verified_email: false,
        ..IdentitySettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let ana = app.register("ana@example.com", "ana").await;

    let (_, me) = app.get("/api/v1/me", &ana).await;
    assert_eq!(me["roles"], json!(["pending"]));
    let profile = me["profiles"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        app.get(&format!("/api/v1/profiles/{profile}"), &Auth::None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get(&format!("/api/v1/profiles/{profile}"), &ana)
            .await
            .0,
        StatusCode::OK
    );

    sqlx::query("UPDATE profiles SET status = 'active'")
        .execute(&pool)
        .await
        .unwrap();
    let account = una_identity::find_account_by_email(app.state().db(), "ana@example.com")
        .await
        .unwrap()
        .unwrap();
    una_acl::assign_role(app.state().db(), account.id, "admin", None, None)
        .await
        .unwrap();
    let (_, me) = app.get("/api/v1/me", &ana).await;
    assert_eq!(me["roles"], json!(["admin", "member"]));
    assert!(
        me["permissions"]
            .as_array()
            .unwrap()
            .contains(&json!("identity.profiles.edit_any"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sessions_can_be_listed_and_revoked(pool: PgPool) {
    let app = app(&pool).await;
    let first = app.register("ana@example.com", "ana").await;
    let (_, body) = app
        .post("/api/v1/auth/login", &Auth::None, json!({ "email": "ana@example.com", "password": "a long passphrase", "client": "native" }))
        .await;
    let second = Auth::Bearer(body["session"]["token"].as_str().unwrap().to_owned());

    let (_, sessions) = app.get("/api/v1/me/sessions", &second).await;
    let sessions = sessions.as_array().unwrap().clone();
    assert_eq!(sessions.len(), 2);
    let other = sessions.iter().find(|s| s["current"] == false).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        app.call(
            Method::DELETE,
            &format!("/api/v1/me/sessions/{other}"),
            &second,
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.get("/api/v1/me", &first).await.0,
        StatusCode::UNAUTHORIZED
    );

    let (status, _) = app
        .post(
            "/api/v1/me/password",
            &second,
            json!({ "current_password": "wrong", "new_password": "a brand new passphrase" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = app
        .post("/api/v1/me/password", &second, json!({ "current_password": "a long passphrase", "new_password": "a brand new passphrase" }))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get("/api/v1/me", &second).await.0,
        StatusCode::OK,
        "the current session stays signed in"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn public_clients_sign_in_with_pkce(pool: PgPool) {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    use una_identity::{OAuthClient, OAuthSettings};

    let app = app(&pool).await;
    let client = |uris: &[&str]| OAuthSettings {
        clients: vec![OAuthClient {
            id: "una.desktop".into(),
            name: "UNA Desktop".into(),
            redirect_uris: uris.iter().map(|u| (*u).to_owned()).collect(),
        }],
    };
    let settings = app.state().settings();
    assert!(
        settings
            .update(app.state().db(), client(&["http://example.com/cb"]))
            .await
            .is_err(),
        "plain http is only for loopback"
    );
    settings
        .update(app.state().db(), client(&["http://127.0.0.1/callback"]))
        .await
        .unwrap();
    let ana = app.register("ana@example.com", "ana").await;

    let (status, body) = app
        .get("/api/v1/oauth/clients/una.desktop", &Auth::None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "UNA Desktop");

    let verifier = "a-verifier-long-enough-to-be-a-real-pkce-verifier-0123";
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(verifier.as_bytes()));
    let authorize = |redirect: &str, deny: bool| {
        json!({
            "client_id": "una.desktop",
            "redirect_uri": redirect,
            "code_challenge": challenge,
            "code_challenge_method": "S256",
            "state": "xyz",
            "deny": deny,
        })
    };
    let redirect = "http://127.0.0.1:53682/callback";

    // Unregistered places are refused, never sent to; guests can't approve.
    let (status, body) = app
        .post(
            "/api/v1/oauth/authorize",
            &ana,
            authorize("http://127.0.0.1:53682/other", false),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    let (status, _) = app
        .post(
            "/api/v1/oauth/authorize",
            &Auth::None,
            authorize(redirect, false),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Saying no tells the client so.
    let (_, body) = app
        .post("/api/v1/oauth/authorize", &ana, authorize(redirect, true))
        .await;
    assert_eq!(
        body["redirect_to"],
        format!("{redirect}?error=access_denied&state=xyz")
    );

    let code = || {
        let body = authorize(redirect, false);
        let (app, ana) = (&app, &ana);
        async move {
            let (status, body) = app.post("/api/v1/oauth/authorize", ana, body).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            let to = body["redirect_to"].as_str().unwrap().to_owned();
            assert!(to.starts_with(&format!("{redirect}?code=")), "{to}");
            assert!(to.ends_with("&state=xyz"), "{to}");
            to.split("code=")
                .nth(1)
                .unwrap()
                .split('&')
                .next()
                .unwrap()
                .to_owned()
        }
    };
    let exchange = |code: String, verifier: &'static str| {
        let form = format!(
            "grant_type=authorization_code&code={code}&redirect_uri={}&client_id=una.desktop&code_verifier={verifier}",
            form_urlencoded::byte_serialize(redirect.as_bytes()).collect::<String>(),
        );
        let request = Request::post("/api/v1/oauth/token")
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(form))
            .unwrap();
        let app = &app;
        async move {
            let (status, body, _) = app.send(request).await;
            (status, body)
        }
    };

    // A wrong verifier spends the code.
    let first = code().await;
    let (status, body) = exchange(
        first.clone(),
        "the-wrong-verifier-but-the-right-length-0123456789",
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"], "invalid_grant");
    assert_eq!(body["code"], "invalid_grant");
    let (status, _) = exchange(first, verifier).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "spent");

    // The right one gets a session, once.
    let second = code().await;
    let (status, body) = exchange(second.clone(), verifier).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["token_type"], "Bearer");
    let token = Auth::Bearer(body["access_token"].as_str().unwrap().to_owned());
    let (status, me) = app.get("/api/v1/me", &token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(me["account"]["email"], "ana@example.com");
    let (status, body) = exchange(second, verifier).await;
    assert_eq!(
        (status, body["error"].as_str()),
        (StatusCode::BAD_REQUEST, Some("invalid_grant"))
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn email_changes_need_the_password_and_a_new_confirmation(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.register("ana@example.com", "ana").await;
    let old_link = link_token(&app.emails().await.last().unwrap().body);
    app.register("bob@example.com", "bob").await;

    let change =
        |email: &str, password: &str| json!({ "email": email, "current_password": password });
    let (status, body) = app
        .post("/api/v1/me/email", &ana, change("ana@new.example", "wrong"))
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::UNAUTHORIZED, Some("invalid_credentials"))
    );
    let (status, body) = app
        .post(
            "/api/v1/me/email",
            &ana,
            change("BOB@example.com", "a long passphrase"),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("email_taken"))
    );
    let (status, _) = app
        .post(
            "/api/v1/me/email",
            &ana,
            change("not an email", "a long passphrase"),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        app.post(
            "/api/v1/me/email",
            &Auth::None,
            change("ana@new.example", "a long passphrase")
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );

    let (status, _) = app
        .post(
            "/api/v1/me/email",
            &ana,
            change("ana@new.example", "a long passphrase"),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Ana never confirmed her first address, so the new one replaces it at
    // once (a confirmed one waits: tests/security.rs).
    let (_, me) = app.get("/api/v1/me", &ana).await;
    assert_eq!(me["account"]["email"], "ana@new.example");
    assert_eq!(me["account"]["email_verified"], false);

    // The link sent to the old address no longer confirms anything.
    let (status, _) = app
        .post(
            "/api/v1/auth/email/verify",
            &Auth::None,
            json!({ "token": old_link }),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let emails = app.emails().await;
    let sent = emails.last().unwrap();
    assert_eq!(sent.to, "ana@new.example");
    app.verify_latest_email().await;
    assert_eq!(
        app.get("/api/v1/me", &ana).await.1["account"]["email_verified"],
        true
    );

    // Signing in takes the new address, not the old one.
    let login = |email: &str| json!({ "email": email, "password": "a long passphrase", "client": "native" });
    assert_eq!(
        app.post("/api/v1/auth/login", &Auth::None, login("ana@example.com"))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.post("/api/v1/auth/login", &Auth::None, login("ana@new.example"))
            .await
            .0,
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn accounts_can_be_deleted_but_not_the_last_admin(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.register("ana@example.com", "ana").await;
    let (_, me) = app.get("/api/v1/me", &ana).await;
    let profile = me["active_profile_id"].as_str().unwrap().to_owned();

    let delete = |password: &str| json!({ "current_password": password });
    let (status, _) = app.post("/api/v1/me/delete", &ana, delete("wrong")).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        app.post(
            "/api/v1/me/delete",
            &Auth::None,
            delete("a long passphrase")
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );

    // The site's only administrator keeps their account.
    let account = me["account"]["id"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    sqlx::query("INSERT INTO account_roles (account_id, role) VALUES ($1, 'admin')")
        .bind(account)
        .execute(&pool)
        .await
        .unwrap();
    let (status, body) = app
        .post("/api/v1/me/delete", &ana, delete("a long passphrase"))
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("last_admin"))
    );
    // An admin with an end date doesn't stand in for a permanent one.
    let bea = app.register("bea@example.com", "bea").await;
    let (_, bea_me) = app.get("/api/v1/me", &bea).await;
    let bea_account = bea_me["account"]["id"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    sqlx::query(
        "INSERT INTO account_roles (account_id, role, expires_at) VALUES ($1, 'admin', now() + interval '30 days')",
    )
    .bind(bea_account)
    .execute(&pool)
    .await
    .unwrap();
    let (status, body) = app
        .post("/api/v1/me/delete", &ana, delete("a long passphrase"))
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("last_admin"))
    );
    // And a temporary admin may go when a permanent one stays.
    let (status, _) = app
        .post("/api/v1/me/delete", &bea, delete("a long passphrase"))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The site's only admin keeps their account with an end date too.
    sqlx::query(
        "UPDATE account_roles SET expires_at = now() + interval '30 days' WHERE account_id = $1",
    )
    .bind(account)
    .execute(&pool)
    .await
    .unwrap();
    let (status, body) = app
        .post("/api/v1/me/delete", &ana, delete("a long passphrase"))
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("last_admin"))
    );
    sqlx::query("DELETE FROM account_roles WHERE account_id = $1 AND role = 'admin'")
        .bind(account)
        .execute(&pool)
        .await
        .unwrap();

    let (status, _) = app
        .post("/api/v1/me/delete", &ana, delete("a long passphrase"))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        app.get("/api/v1/me", &ana).await.0,
        StatusCode::UNAUTHORIZED,
        "every session ends"
    );
    let login =
        json!({ "email": "ana@example.com", "password": "a long passphrase", "client": "native" });
    assert_eq!(
        app.post("/api/v1/auth/login", &Auth::None, login).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        app.get(&format!("/api/v1/profiles/{profile}"), &Auth::None)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "the profiles are hidden"
    );
    // The address is free again.
    app.register("ana@example.com", "ana_again").await;
}

/// The profile `handle`'s id.
async fn profile_id(app: &App, handle: &str) -> String {
    let (status, body) = app
        .get(&format!("/api/v1/profiles/by-handle/{handle}"), &Auth::None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["id"].as_str().unwrap().to_owned()
}

async fn make_moderator(app: &App, email: &str) {
    let account = una_identity::find_account_by_email(app.state().db(), email)
        .await
        .unwrap()
        .unwrap();
    una_acl::assign_role(app.state().db(), account.id, "moderator", None, None)
        .await
        .unwrap();
}

/// Who may see a profile and who may contact it are its owner's to set,
/// and staff's who may edit any profile; nobody else's. Only the edit
/// form's read tells who may contact it. A group has neither: its privacy
/// is the group's own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_audiences_are_its_owners_to_set(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.register("ana@example.com", "ana").await;
    app.verify_latest_email().await;
    let bob = app.register("bob@example.com", "bob").await;
    app.verify_latest_email().await;
    let mod_ = app.register("mod@example.com", "mod").await;
    app.verify_latest_email().await;
    make_moderator(&app, "mod@example.com").await;
    let id = profile_id(&app, "ana").await;
    let uri = format!("/api/v1/profiles/{id}");
    let stored = |pool: PgPool, id: String| async move {
        sqlx::query_as::<_, (String, String)>(
            "SELECT visible_to::text, contactable_by::text FROM profiles WHERE id = $1::bigint",
        )
        .bind(id)
        .fetch_one(&pool)
        .await
        .unwrap()
    };

    // A new profile is open to everyone.
    let (_, fresh) = app.get(&format!("{uri}/editable"), &ana).await;
    assert_eq!(
        (
            &fresh["visible_to"],
            &fresh["contactable_by"],
            &fresh["restricted"]
        ),
        (&json!("public"), &json!("public"), &json!(false))
    );

    let (status, body) = app
        .call(
            Method::PATCH,
            &uri,
            &ana,
            Some(json!({ "about": "Sails.", "visible_to": "friends", "contactable_by": "followers" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The owner's answer is in full.
    assert_eq!(
        (&body["visible_to"], &body["restricted"], &body["about"]),
        (&json!("friends"), &json!(false), &json!("Sails."))
    );
    assert!(body.get("contactable_by").is_none(), "{body}");
    assert_eq!(
        stored(pool.clone(), id.clone()).await,
        ("friends".to_owned(), "followers".to_owned())
    );

    // The edit form's read is the owner's, in full, with who may contact.
    let (status, editable) = app.get(&format!("{uri}/editable"), &ana).await;
    assert_eq!(status, StatusCode::OK, "{editable}");
    assert_eq!(
        (
            &editable["visible_to"],
            &editable["contactable_by"],
            &editable["restricted"],
            &editable["about"]
        ),
        (
            &json!("friends"),
            &json!("followers"),
            &json!(false),
            &json!("Sails.")
        )
    );
    let (_, me) = app.get("/api/v1/me", &ana).await;
    assert_eq!(
        (
            &me["profiles"][0]["about"],
            &me["profiles"][0]["restricted"]
        ),
        (&json!("Sails."), &json!(false))
    );
    // Not for anyone else, and a stranger reads the private copy.
    let (status, body) = app.get(&format!("{uri}/editable"), &bob).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    let (_, seen) = app.get(&uri, &bob).await;
    assert_eq!(
        (&seen["restricted"], &seen["about"], &seen["display_name"]),
        (&json!(true), &json!(""), &json!("Ana"))
    );
    assert!(seen.get("contactable_by").is_none(), "{seen}");

    // Leaving them out changes neither.
    let (status, _) = app
        .call(
            Method::PATCH,
            &uri,
            &ana,
            Some(json!({ "about": "Sails more." })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        stored(pool.clone(), id.clone()).await,
        ("friends".to_owned(), "followers".to_owned())
    );

    // Someone else may not change them, and nothing changes.
    let (status, body) = app
        .call(
            Method::PATCH,
            &uri,
            &bob,
            Some(json!({ "visible_to": "public", "contactable_by": "public" })),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::FORBIDDEN, Some("permission_denied"))
    );
    let (status, _) = app
        .call(
            Method::PATCH,
            &uri,
            &Auth::None,
            Some(json!({ "visible_to": "public" })),
        )
        .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        stored(pool.clone(), id.clone()).await,
        ("friends".to_owned(), "followers".to_owned())
    );

    // Staff who may edit any profile may change them, but read it as its
    // audience lets them (A5): past it only under an elevation of the
    // sensitive `identity.profiles.view_restricted`.
    let (_, seen) = app.get(&uri, &mod_).await;
    assert_eq!(
        (&seen["restricted"], &seen["about"]),
        (&json!(true), &json!(""))
    );
    let (status, body) = app
        .call(
            Method::PATCH,
            &uri,
            &mod_,
            Some(json!({ "contactable_by": "private" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        stored(pool.clone(), id.clone()).await,
        ("friends".to_owned(), "private".to_owned())
    );

    // Content's `context` isn't a profile's audience, nor is anything else.
    for bad in ["context", "everyone", ""] {
        for field in ["visible_to", "contactable_by"] {
            let (status, body) = app
                .call(Method::PATCH, &uri, &ana, Some(json!({ field: bad })))
                .await;
            assert_eq!(
                status,
                StatusCode::UNPROCESSABLE_ENTITY,
                "{field}={bad}: {body}"
            );
        }
    }
    for update in [
        "UPDATE profiles SET visible_to = 'context'",
        "UPDATE profiles SET contactable_by = 'context'",
    ] {
        let refused = sqlx::query(update).execute(&pool).await;
        assert!(refused.is_err(), "{update}");
    }

    // A new profile takes them too.
    let (status, org) = app
        .post(
            "/api/v1/profiles",
            &ana,
            json!({ "kind": "organization", "display_name": "Studio", "visible_to": "members", "contactable_by": "friends" }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{org}");
    assert_eq!(
        (&org["visible_to"], &org["restricted"]),
        (&json!("members"), &json!(false))
    );
    assert_eq!(
        stored(pool.clone(), org["id"].as_str().unwrap().to_owned()).await,
        ("members".to_owned(), "friends".to_owned())
    );

    // A group isn't made or edited here, with or without audiences.
    let (status, _) = app
        .post(
            "/api/v1/profiles",
            &ana,
            json!({ "kind": "group", "display_name": "Crew", "visible_to": "friends" }),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let group: i64 = sqlx::query_scalar(
        "INSERT INTO profiles (id, account_id, kind, display_name, status)
         SELECT 4242, account_id, 'group', 'Crew', 'active' FROM profiles WHERE id = $1::bigint
         RETURNING id",
    )
    .bind(&id)
    .fetch_one(&pool)
    .await
    .unwrap();
    for auth in [&ana, &mod_] {
        let (status, body) = app
            .call(
                Method::PATCH,
                &format!("/api/v1/profiles/{group}"),
                auth,
                Some(json!({ "visible_to": "private", "contactable_by": "private" })),
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }
    assert_eq!(
        stored(pool.clone(), group.to_string()).await,
        ("public".to_owned(), "public".to_owned())
    );
}

/// The list of people shows a guest only public profiles; anyone signed
/// in, all but the private ones, and their own; staff who may edit any
/// profile, all of them. A profile that isn't public is listed by name and
/// picture alone, also to itself.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn people_are_listed_by_who_asks(pool: PgPool) {
    let app = app(&pool).await;
    let mut members = Vec::new();
    for (handle, audience) in [
        ("open", "public"),
        ("signed", "members"),
        ("followed", "followers"),
        ("close", "friends"),
        ("hidden", "private"),
    ] {
        let auth = app.register(&format!("{handle}@example.com"), handle).await;
        app.verify_latest_email().await;
        let id = profile_id(&app, handle).await;
        let (status, body) = app
            .call(
                Method::PATCH,
                &format!("/api/v1/profiles/{id}"),
                &auth,
                Some(json!({ "about": format!("About {handle}."), "visible_to": audience })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        members.push((handle, auth));
    }
    let staff = app.register("mod@example.com", "mod").await;
    app.verify_latest_email().await;
    make_moderator(&app, "mod@example.com").await;
    sqlx::query("UPDATE profiles SET featured_at = now()")
        .execute(&pool)
        .await
        .unwrap();

    let listed = |body: &Value| -> Vec<String> {
        let mut handles: Vec<String> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["handle"].as_str().unwrap().to_owned())
            .filter(|h| h != "mod")
            .collect();
        handles.sort();
        handles
    };
    let auth_of = |handle: &str| &members.iter().find(|(h, _)| *h == handle).unwrap().1;
    for uri in ["/api/v1/people", "/api/v1/people?featured=true"] {
        let (status, guest) = app.get(uri, &Auth::None).await;
        assert_eq!(status, StatusCode::OK, "{guest}");
        assert_eq!(listed(&guest), ["open"], "{uri}");

        let (_, member) = app.get(uri, auth_of("open")).await;
        assert_eq!(
            listed(&member),
            ["close", "followed", "open", "signed"],
            "{uri}"
        );
        // One's own private profile is listed to oneself, and no one else's.
        let (_, own) = app.get(uri, auth_of("hidden")).await;
        assert_eq!(
            listed(&own),
            ["close", "followed", "hidden", "open", "signed"],
            "{uri}"
        );
        let (_, all) = app.get(uri, &staff).await;
        assert_eq!(
            listed(&all),
            ["close", "followed", "hidden", "open", "signed"],
            "{uri}"
        );

        // By name and picture alone, whoever asks.
        for body in [&member, &own, &all] {
            for profile in body["items"].as_array().unwrap() {
                let public = profile["visible_to"] == "public";
                assert_eq!(profile["restricted"], !public, "{profile}");
                let about = match profile["handle"].as_str().unwrap() {
                    "open" => "About open.",
                    _ => "",
                };
                assert_eq!(profile["about"], about, "{profile}");
                assert!(profile.get("contactable_by").is_none());
            }
        }
    }

    // Pages are of what the viewer may see: a guest's second page of one
    // is the oldest member, past the four in between, and the last.
    let (_, first) = app.get("/api/v1/people?limit=1", &Auth::None).await;
    assert_eq!(first["items"][0]["handle"], "mod", "{first}");
    let cursor = first["next_cursor"].as_str().unwrap();
    let (_, second) = app
        .get(
            &format!("/api/v1/people?limit=1&cursor={cursor}"),
            &Auth::None,
        )
        .await;
    assert_eq!(listed(&second), ["open"], "{second}");
    assert!(second["next_cursor"].is_null(), "{second}");
}

/// `q` narrows the list to a name's or a handle's words, to whoever the
/// whole list shows the person: a private profile isn't found by its name.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn people_are_searched_as_they_are_listed(pool: PgPool) {
    let app = app(&pool).await;
    let mut auths = std::collections::HashMap::new();
    for (handle, name, audience) in [
        ("kay1", "Ann Reed", "public"),
        ("ann2", "Kayla 100%", "public"),
        ("bob3", "Mackay", "members"),
        ("kay4", "Hidden", "private"),
        ("okay", "Zed", "public"),
        ("dan5", "Dan", "public"),
    ] {
        let auth = app.register(&format!("{handle}@example.com"), handle).await;
        app.verify_latest_email().await;
        let id = profile_id(&app, handle).await;
        let (status, body) = app
            .call(
                Method::PATCH,
                &format!("/api/v1/profiles/{id}"),
                &auth,
                Some(json!({ "display_name": name, "visible_to": audience })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        auths.insert(handle, auth);
    }
    let found = async |query: &str, auth: &Auth| -> Vec<String> {
        let (status, body) = app.get(&format!("/api/v1/people?{query}"), auth).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let items = body["items"].as_array().unwrap();
        items
            .iter()
            .map(|p| p["handle"].as_str().unwrap().to_owned())
            .collect()
    };
    let (dan, kay4) = (&auths["dan5"], &auths["kay4"]);
    // In a name anywhere, in a handle from its start; newest first, as the list.
    assert_eq!(found("q=KAY", &Auth::None).await, ["ann2", "kay1"]);
    assert_eq!(found("q=kay", dan).await, ["bob3", "ann2", "kay1"]);
    assert_eq!(found("q=kay", kay4).await, ["kay4", "bob3", "ann2", "kay1"]);
    // What a pattern would read as a wildcard is a character.
    assert_eq!(found("q=0%25", &Auth::None).await, ["ann2"]);
    assert!(found("q=%25%25", &Auth::None).await.is_empty());
    assert!(found("q=k_y", &Auth::None).await.is_empty());
    // Nothing to find is the whole list.
    assert_eq!(found("q=%20", &Auth::None).await.len(), 4);
    // The featured ones alone, and one the viewer blocked in neither.
    sqlx::query("UPDATE profiles SET featured_at = now() WHERE handle IN ('kay1', 'dan5')")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(found("featured=true&q=kay", dan).await, ["kay1"]);
    sqlx::query(
        "INSERT INTO blocks (blocker_id, blocked_id)
         SELECT a.id, b.id FROM profiles a, profiles b WHERE a.handle = 'kay1' AND b.handle = 'dan5'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(found("q=kay", dan).await, ["bob3", "ann2"]);
    assert!(found("featured=true&q=kay", dan).await.is_empty());

    // By pages, each found once.
    let (_, first) = app.get("/api/v1/people?q=kay&limit=1", &Auth::None).await;
    assert_eq!(first["items"][0]["handle"], "ann2", "{first}");
    let cursor = first["next_cursor"].as_str().unwrap();
    let rest = found(&format!("q=kay&limit=1&cursor={cursor}"), &Auth::None).await;
    assert_eq!(rest, ["kay1"]);
    let (status, body) = app.get("/api/v1/people?q=k", &Auth::None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}

const OAUTH_REDIRECT: &str = "http://127.0.0.1:53682/callback";
const OAUTH_VERIFIER: &str = "a-verifier-long-enough-to-be-a-real-pkce-verifier-0123";

/// Registers the public client `una.desktop`.
async fn oauth_client(app: &App) {
    use una_identity::{OAuthClient, OAuthSettings};
    app.state()
        .settings()
        .update(
            app.state().db(),
            OAuthSettings {
                clients: vec![OAuthClient {
                    id: "una.desktop".into(),
                    name: "UNA Desktop".into(),
                    redirect_uris: vec!["http://127.0.0.1/callback".into()],
                }],
            },
        )
        .await
        .unwrap();
}

/// An authorization code `auth` approves for `una.desktop`.
async fn oauth_code(app: &App, auth: &Auth) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .encode(Sha256::digest(OAUTH_VERIFIER.as_bytes()));
    let (status, body) = app
        .post(
            "/api/v1/oauth/authorize",
            auth,
            json!({
                "client_id": "una.desktop",
                "redirect_uri": OAUTH_REDIRECT,
                "code_challenge": challenge,
                "code_challenge_method": "S256",
            }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let to = body["redirect_to"].as_str().unwrap();
    to.split("code=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_owned()
}

/// Exchanges `code` at the token endpoint, with the right verifier.
async fn oauth_exchange(app: &App, code: &str) -> (StatusCode, Value) {
    let form = format!(
        "grant_type=authorization_code&code={code}&redirect_uri={}&client_id=una.desktop&code_verifier={OAUTH_VERIFIER}",
        form_urlencoded::byte_serialize(OAUTH_REDIRECT.as_bytes()).collect::<String>(),
    );
    let request = Request::post("/api/v1/oauth/token")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form))
        .unwrap();
    let (status, body, _) = app.send(request).await;
    (status, body)
}

/// A code someone minted before a reset, or before a new password, starts
/// no session after it: it would outlive the sessions the change signed
/// out. Nor does one for an account deleted since.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_oauth_code_doesnt_outlive_a_reset_or_a_new_password(pool: PgPool) {
    let app = app(&pool).await;
    oauth_client(&app).await;
    let ana = app.register("ana@example.com", "ana").await;
    let refused = |(status, body): (StatusCode, Value), case: &str| {
        assert_eq!(
            (status, body["error"].as_str()),
            (StatusCode::BAD_REQUEST, Some("invalid_grant")),
            "{case}: {body}"
        );
    };

    let held = oauth_code(&app, &ana).await;
    let (status, _) = app
        .post(
            "/api/v1/auth/password/forgot",
            &Auth::None,
            json!({ "email": "ana@example.com" }),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let token = link_token(&app.emails().await.pop().unwrap().body);
    let (status, body) = app
        .post(
            "/api/v1/auth/password/reset",
            &Auth::None,
            json!({ "token": token, "password": "a brand new passphrase" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    refused(oauth_exchange(&app, &held).await, "after a reset");

    let (status, body) = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "ana@example.com", "password": "a brand new passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ana = Auth::Bearer(body["session"]["token"].as_str().unwrap().to_owned());
    let held = oauth_code(&app, &ana).await;
    let (status, body) = app
        .post(
            "/api/v1/me/password",
            &ana,
            json!({ "current_password": "a brand new passphrase", "new_password": "yet another passphrase" }),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    refused(oauth_exchange(&app, &held).await, "after a new password");

    let held = oauth_code(&app, &ana).await;
    sqlx::query("UPDATE accounts SET status = 'deleted'")
        .execute(&pool)
        .await
        .unwrap();
    refused(oauth_exchange(&app, &held).await, "a deleted account");
    // A fresh code is still exchanged for an active account.
    sqlx::query("UPDATE accounts SET status = 'active'")
        .execute(&pool)
        .await
        .unwrap();
    let fresh = oauth_code(&app, &ana).await;
    let (status, body) = oauth_exchange(&app, &fresh).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// A session an OAuth client's token is names the client in the sessions
/// list, by the name the site gave it; one signed in to directly names
/// none.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_sessions_list_names_the_app_a_session_is(pool: PgPool) {
    let app = app(&pool).await;
    oauth_client(&app).await;
    let ana = app.register("ana@example.com", "ana").await;
    let code = oauth_code(&app, &ana).await;
    let (status, body) = oauth_exchange(&app, &code).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let desktop = Auth::Bearer(body["access_token"].as_str().unwrap().to_owned());
    let (_, sessions) = app.get("/api/v1/me/sessions", &desktop).await;
    let sessions = sessions.as_array().unwrap();
    assert_eq!(sessions.len(), 2);
    let named = |current: bool| {
        sessions.iter().find(|s| s["current"] == current).unwrap()["client"].clone()
    };
    assert_eq!(named(true), json!("UNA Desktop"));
    assert_eq!(named(false), Value::Null);
}
