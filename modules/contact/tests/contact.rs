//! The contact form: who may write, what is refused, and that the site gets
//! one email of what was written, as it was written, and nobody else any.
//! `run_pending` runs every job twice.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_contact::{ContactSettings, PruneMessages};
use una_kernel::Enqueue;
use una_mail::SentEmail;
use una_testkit::{Auth, Member, TestApp, mailboxes, racing};

const CONTACT: &str = "/api/v1/contact";

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::with_config(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_admin::AdminModule),
            Arc::new(una_layout::LayoutModule),
            Arc::new(una_contact::ContactModule),
        ],
        // So that a request may say which address it is from.
        |config| config.http.trusted_proxy_hops = 1,
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app
}

/// An app whose messages go to `site@example.org`.
async fn open(pool: &PgPool) -> TestApp {
    let app = app(pool).await;
    set(&app, "site@example.org", true).await;
    app
}

async fn set(app: &TestApp, email: &str, reply_to: bool) {
    let settings = ContactSettings {
        email: email.into(),
        reply_to,
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
}

fn message() -> Value {
    json!({
        "name": "Zoe Fisher",
        "email": "zoe@example.net",
        "subject": "Lost lantern",
        "body": "I left a lantern at the harbour.",
    })
}

/// [`message`] with `field` as `value`.
fn with(field: &str, value: &str) -> Value {
    let mut body = message();
    body[field] = json!(value);
    body
}

/// Sends `body` from the address `ip`.
async fn send_from(app: &TestApp, auth: &Auth, ip: &str, body: Value) -> una_testkit::Reply {
    let headers = [("x-forwarded-for", ip)];
    app.call_with(Method::POST, CONTACT, auth, Some(body), &headers)
        .await
        .0
}

async fn send(app: &TestApp, auth: &Auth, body: Value) -> una_testkit::Reply {
    send_from(app, auth, "192.0.2.1", body).await
}

/// The emails the form has sent so far, whoever they went to.
async fn letters(app: &TestApp) -> Vec<SentEmail> {
    let mut sent = app.emails().await;
    sent.retain(|e| e.subject.starts_with("Contact form on") || e.subject.contains("с сайта"));
    sent
}

/// The one email the form has sent.
async fn letter(app: &TestApp) -> SentEmail {
    let mut sent = letters(app).await;
    assert_eq!(sent.len(), 1, "{sent:#?}");
    sent.remove(0)
}

async fn count(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

const STORED: &str = "SELECT count(*) FROM contact_messages";
const QUEUED: &str = "SELECT count(*) FROM jobs WHERE kind = 'mail.send'";

/// The fields a 422 names, with their codes.
fn failed(reply: &una_testkit::Reply) -> Vec<(String, String)> {
    reply.assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let errors = reply.body["errors"].as_array().unwrap();
    errors
        .iter()
        .map(|e| (text(&e["field"]), text(&e["code"])))
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_writes_and_only_the_site_is_mailed_once(pool: PgPool) {
    let app = open(&pool).await;
    let reply = send(&app, &Auth::None, message()).await;
    reply.assert_status(StatusCode::ACCEPTED);
    assert!(reply.body.is_null(), "{}", reply.body);

    let sent = letter(&app).await;
    assert_eq!(sent.to, "site@example.org");
    assert_eq!(sent.subject, "Contact form on UNA: Lost lantern");
    for said in [
        "Name: Zoe Fisher\nEmail: zoe@example.net\nSubject: Lost lantern\n",
        "\n\nI left a lantern at the harbour.\n",
    ] {
        assert!(sent.body.contains(said), "{}", sent.body);
    }
    assert_eq!(
        mailboxes(&sent.raw, "Reply-To"),
        [("Zoe Fisher".to_owned(), "zoe@example.net".to_owned())]
    );
    // Nothing goes to the address that was typed in.
    let all = app.emails().await;
    assert!(all.iter().all(|e| e.to != "zoe@example.net"), "{all:#?}");
    let from: Option<i64> = sqlx::query_scalar("SELECT account_id FROM contact_messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(from, None);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_writes_under_any_name(pool: PgPool) {
    let app = open(&pool).await;
    let ana = app.member("ana").await;
    send(&app, &ana.auth, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    assert_eq!(letter(&app).await.to, "site@example.org");
    let from: Option<i64> = sqlx::query_scalar("SELECT account_id FROM contact_messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(from, Some(ana.account_id.get()));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_answer_goes_to_the_sender_where_the_site_wants_that(pool: PgPool) {
    let app = open(&pool).await;
    let named = [
        r#"Zoe "Zo" Fisher"#,
        "Fisher, Zoe",
        "Иванова, Анна",
        "Eve <eve@evil.example>",
    ];
    for (i, name) in named.into_iter().enumerate() {
        send(&app, &Auth::None, with("name", name))
            .await
            .assert_status(StatusCode::ACCEPTED);
        let sent = letters(&app).await;
        assert_eq!(sent.len(), i + 1);
        assert_eq!(
            mailboxes(&sent[i].raw, "Reply-To"),
            [(name.to_owned(), "zoe@example.net".to_owned())],
            "{}",
            sent[i].raw
        );
    }

    // An address the form takes and a header can't: the site still hears.
    let odd = with("email", "zoe..fisher@example.net");
    send_from(&app, &Auth::None, "192.0.2.2", odd)
        .await
        .assert_status(StatusCode::ACCEPTED);
    let sent = letters(&app).await.pop().unwrap();
    assert!(sent.body.contains("zoe..fisher@example.net"));
    assert_eq!(sent.header("Reply-To"), None);

    // Asked as the email goes out, not as it is queued.
    send_from(&app, &Auth::None, "192.0.2.2", message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    set(&app, "site@example.org", false).await;
    let sent = letters(&app).await;
    assert_eq!(sent.len(), named.len() + 2);
    let last = sent.last().unwrap();
    assert!(last.body.contains("zoe@example.net"));
    assert_eq!(mailboxes(&last.raw, "Reply-To"), []);
}

/// A guest's client sends a message again, with its key, when the answer
/// was lost: it is one message, and one of the address's five.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_message_sent_again_is_taken_once(pool: PgPool) {
    let app = open(&racing(&pool)).await;
    let send = async |key: &str, body: Value| {
        let headers = [("x-forwarded-for", "192.0.2.1"), ("idempotency-key", key)];
        app.call_with(Method::POST, CONTACT, &Auth::None, Some(body), &headers)
            .await
            .0
    };
    for _ in 0..6 {
        send("one", message())
            .await
            .assert_status(StatusCode::ACCEPTED);
    }
    letter(&app).await;
    assert_eq!(count(&pool, STORED).await, 1);
    // Two at once, before either is stored.
    let (a, b) = tokio::join!(send("two", message()), send("two", message()));
    a.assert_status(StatusCode::ACCEPTED);
    b.assert_status(StatusCode::ACCEPTED);
    assert_eq!(letters(&app).await.len(), 2);
    // A key a client uses for everything loses nothing that was written.
    send("two", with("subject", "Lost umbrella"))
        .await
        .assert_status(StatusCode::ACCEPTED);
    assert_eq!(letters(&app).await.len(), 3);
}

/// A name or a subject that ends its header would start another.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_name_and_a_subject_are_one_line(pool: PgPool) {
    let app = open(&pool).await;
    for field in ["name", "subject"] {
        for odd in ["\0", "\u{b}", "\u{85}"] {
            let text = format!("Lantern{odd}Bcc: eve@evil.example");
            let reply = send(&app, &Auth::None, with(field, &text)).await;
            assert_eq!(
                failed(&reply),
                [(field.to_owned(), "invalid_characters".to_owned())],
                "{text:?}"
            );
        }
    }
    let email = with("email", "zoe@example.net\r\nBcc: eve@evil.example");
    let reply = send(&app, &Auth::None, email).await;
    assert_eq!(
        failed(&reply),
        [("email".to_owned(), "invalid_email".to_owned())]
    );
    // The body has lines, and nothing a database or a terminal chokes on.
    let reply = send(&app, &Auth::None, with("body", "A lantern\0 is lost")).await;
    assert_eq!(
        failed(&reply),
        [("body".to_owned(), "invalid_characters".to_owned())]
    );
    assert_eq!(count(&pool, STORED).await, 0);

    // What was pasted with a break or a tab in it is on one line, and one
    // around it is no part of it.
    for (i, odd) in ["\r\n", "\n", "\r", "\t", "\u{2028}", "\u{2029}"]
        .into_iter()
        .enumerate()
    {
        let text = format!(" Lantern{odd}Bcc: eve@evil.example{odd}");
        let mut body = with("name", &text);
        body["subject"] = json!(text);
        send_from(&app, &Auth::None, &format!("192.0.2.{i}"), body)
            .await
            .assert_status(StatusCode::ACCEPTED);
        let sent = letters(&app).await.pop().unwrap();
        let line = "Lantern Bcc: eve@evil.example";
        assert_eq!(mailboxes(&sent.raw, "Reply-To")[0].0, line, "{odd:?}");
        assert_eq!(sent.subject, format!("Contact form on UNA: {line}"));
        assert_eq!(mailboxes(&sent.raw, "Bcc"), []);
    }
}

/// What is typed is text: no markup, and none of the wording's arguments.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_is_written_comes_out_as_typed(pool: PgPool) {
    let app = open(&pool).await;
    let typed = "<script>alert(1)</script> & <b>bold</b>\r\n\
                 {site} {name} {message} {link} {{ 7*7 }} {% raw %} {n, plural, one {#}}\n\n\
                 Second paragraph: https://example.net/?a=1&b=2";
    let mut body = with("body", typed);
    body["name"] = json!("{subject} <i>Zoe</i>");
    body["subject"] = json!("{email} <u>lantern</u>");
    send(&app, &Auth::None, body)
        .await
        .assert_status(StatusCode::ACCEPTED);

    let sent = letter(&app).await;
    let typed = typed.replace("\r\n", "\n");
    assert_eq!(sent.subject, "Contact form on UNA: {email} <u>lantern</u>");
    assert!(sent.body.contains(&typed), "{}", sent.body);
    assert!(sent.body.contains("Name: {subject} <i>Zoe</i>\n"));
    for markup in ["<script", "<b>", "<i>Zoe", "<u>"] {
        assert!(!sent.html.contains(markup), "{markup}: {}", sent.html);
    }
    for escaped in [
        "&lt;script&gt;alert(1)&lt;",
        "&amp; &lt;b&gt;bold",
        "{site} {name} {message} {link} {{ 7*7 }} {% raw %} {n, plural, one {#}}",
        "{subject} &lt;i&gt;Zoe",
    ] {
        assert!(sent.html.contains(escaped), "{escaped}: {}", sent.html);
    }
    // No button is made of anything written.
    assert!(!sent.html.contains(">Open</a>"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_field_is_checked_at_once(pool: PgPool) {
    let app = open(&pool).await;
    let failed_all = |code: &str| {
        ["email", "name", "subject", "body"].map(|field| {
            let code = if field == "email" {
                "invalid_email"
            } else {
                code
            };
            (field.to_owned(), code.to_owned())
        })
    };
    let four = |name: usize, subject: usize, body: usize, email: &str| {
        // Two bytes each: characters are what counts.
        json!({ "name": "ж".repeat(name), "email": email,
                "subject": "ж".repeat(subject), "body": "ж".repeat(body) })
    };
    let reply = send(&app, &Auth::None, four(0, 4, 9, "zoe")).await;
    assert_eq!(failed(&reply), failed_all("invalid_length"));
    let reply = send(&app, &Auth::None, four(151, 251, 5_001, "")).await;
    assert_eq!(failed(&reply), failed_all("invalid_length"));
    // Blank isn't written.
    let blank =
        json!({ "name": "   ", "email": " ", "subject": " a b \n", "body": "      \n\n    " });
    let reply = send(&app, &Auth::None, blank).await;
    assert_eq!(failed(&reply), failed_all("invalid_length"));

    for (name, subject, body) in [(1, 5, 10), (150, 250, 5_000)] {
        send(
            &app,
            &Auth::None,
            four(name, subject, body, "zoe@example.net"),
        )
        .await
        .assert_status(StatusCode::ACCEPTED);
    }
    assert_eq!(letters(&app).await.len(), 2);
    for missing in ["name", "email", "subject", "body"] {
        let mut body = message();
        body.as_object_mut().unwrap().remove(missing);
        let reply = send(&app, &Auth::None, body).await;
        assert!(reply.status.is_client_error(), "{missing}: {}", reply.body);
    }
    assert_eq!(count(&pool, STORED).await, 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_may_take_the_form_from_guests(pool: PgPool) {
    let app = open(&pool).await;
    let (boss, ana) = (app.member("boss").await, app.member("ana").await);
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    app.put(
        "/api/v1/admin/roles/guest/permissions/contact.send",
        &boss.auth,
        json!({ "allowed": false }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);

    send(&app, &Auth::None, message())
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    assert_eq!(count(&pool, STORED).await, 0);
    let form = app.get("/api/v1/forms/contact.send", &Auth::None).await;
    assert_eq!(form.assert_ok()["allowed"], false);
    let form = app.get("/api/v1/forms/contact.send", &ana.auth).await;
    assert_eq!(form.assert_ok()["allowed"], true);
    send(&app, &ana.auth, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
}

/// The form is how someone suspended asks about it: signed in as they are,
/// they are shown it and may send it, until the site takes it from them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_suspended_writes_while_signed_in(pool: PgPool) {
    let app = open(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let form = app.get("/api/v1/forms/contact.send", &ana.auth).await;
    assert_eq!(form.assert_ok()["allowed"], true);
    send(&app, &ana.auth, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    assert_eq!(count(&pool, STORED).await, 1);

    let acl = app.state().ext::<una_acl::Acl>();
    let taken = una_acl::Grant {
        allowed: false,
        quota: None,
    };
    acl.set_grant(app.state().db(), "suspended", "contact.send", Some(taken))
        .await
        .unwrap();
    send(&app, &ana.auth, message())
        .await
        .assert_problem(StatusCode::FORBIDDEN, "account_suspended");
    assert_eq!(count(&pool, STORED).await, 1);
}

/// A site that names no address and has no administrator to mail takes
/// nothing, rather than lose it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_form_nobody_would_read_is_closed(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let queued = count(&pool, QUEUED).await;
    let closed = async || {
        send(&app, &Auth::None, message())
            .await
            .assert_problem(StatusCode::FORBIDDEN, "contact_closed");
        assert_eq!(count(&pool, STORED).await, 0);
        assert_eq!(count(&pool, QUEUED).await, queued);
    };
    closed().await;
    // Nor do an administrator without a confirmed address, a suspended one,
    // or one whose role has ended.
    app.grant(&ana, "admin").await;
    for change in [
        "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
        "UPDATE accounts SET email_verified_at = now(), status = 'suspended' WHERE id = $1",
        "WITH back AS (UPDATE accounts SET status = 'active' WHERE id = $1)
         UPDATE account_roles SET expires_at = now() - interval '1 day' WHERE account_id = $1",
    ] {
        sqlx::query(change)
            .bind(ana.account_id.get())
            .execute(&pool)
            .await
            .unwrap();
        closed().await;
    }
    sqlx::query("UPDATE account_roles SET expires_at = NULL")
        .execute(&pool)
        .await
        .unwrap();
    // More than an address may send: a closed form counts none.
    for _ in 0..5 {
        send(&app, &Auth::None, message())
            .await
            .assert_status(StatusCode::ACCEPTED);
    }
}

/// The administrator there has been longest, at the address they have when
/// the email goes out and in their language.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_an_address_the_first_administrator_is_mailed(pool: PgPool) {
    let app = app(&pool).await;
    // The oldest, but none of them can be asked: suspended, with an address
    // nobody confirmed, no administrator any more.
    for (handle, what) in [
        (
            "away",
            "UPDATE accounts SET status = 'suspended' WHERE id = $1",
        ),
        (
            "unsure",
            "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
        ),
        (
            "former",
            "UPDATE account_roles SET expires_at = now() - interval '1 day' WHERE account_id = $1",
        ),
    ] {
        let admin = app.member(handle).await;
        app.grant(&admin, "admin").await;
        sqlx::query(what)
            .bind(admin.account_id.get())
            .execute(&pool)
            .await
            .unwrap();
    }
    let (old, first, second) = (
        app.member("old").await,
        app.member("first").await,
        app.member("second").await,
    );
    app.grant(&second, "admin").await;
    app.grant_studio(&second, "owner").await;
    app.confirm(&second).await;
    app.patch(
        "/api/v1/admin/i18n/languages/ru",
        &second.auth,
        json!({ "enabled": true }),
    )
    .await
    .assert_status(StatusCode::OK);
    // Held by a profile, it makes its account an administrator too.
    app.grant_profile(first.profile_id, "admin").await;
    app.grant(&old, "moderator").await;
    sqlx::query("UPDATE accounts SET locale = 'ru' WHERE id = $1")
        .bind(first.account_id.get())
        .execute(&pool)
        .await
        .unwrap();

    send(&app, &Auth::None, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    sqlx::query("UPDATE accounts SET email = 'first@moved.example' WHERE id = $1")
        .bind(first.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let sent = letter(&app).await;
    assert_eq!(sent.to, "first@moved.example");
    assert_eq!(sent.subject, "Сообщение с сайта UNA: Lost lantern");
    assert!(sent.body.contains("Имя: Zoe Fisher\n"), "{}", sent.body);

    // An address of the site's own comes before them, in its language.
    set(&app, " site@example.org ", true).await;
    send(&app, &Auth::None, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    let last = letters(&app).await.pop().unwrap();
    assert_eq!(last.to, "site@example.org");
    assert_eq!(last.subject, "Contact form on UNA: Lost lantern");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_address_writes_five_times_an_hour_and_a_refused_body_costs_none(pool: PgPool) {
    let app = open(&pool).await;
    let ana = app.member("ana").await;
    for _ in 0..8 {
        failed(&send(&app, &Auth::None, with("name", "")).await);
    }
    for i in 0..5 {
        // Signed in or not, it is one address.
        let auth = if i % 2 == 0 { &Auth::None } else { &ana.auth };
        send(&app, auth, message())
            .await
            .assert_status(StatusCode::ACCEPTED);
    }
    for auth in [&Auth::None, &ana.auth] {
        send(&app, auth, message())
            .await
            .assert_problem(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    }
    assert_eq!(count(&pool, STORED).await, 5);
    // Another address has its own five, until the site has had a hundred.
    send_from(&app, &Auth::None, "192.0.2.2", message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    // However many addresses one IPv6 subscriber takes, they are one.
    for i in 1..=6 {
        let status = if i <= 5 {
            StatusCode::ACCEPTED
        } else {
            StatusCode::TOO_MANY_REQUESTS
        };
        let ip = format!("2001:db8:1:2::{i}");
        send_from(&app, &Auth::None, &ip, message())
            .await
            .assert_status(status);
    }
    let set = "UPDATE rate_limits SET hits = 99 WHERE key = 'contact.send'";
    let counted = sqlx::query(set).execute(&pool).await.unwrap();
    assert_eq!(counted.rows_affected(), 1);
    send_from(&app, &Auth::None, "192.0.2.3", message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    send_from(&app, &Auth::None, "192.0.2.4", message())
        .await
        .assert_problem(StatusCode::TOO_MANY_REQUESTS, "rate_limited");
    assert_eq!(count(&pool, STORED).await, 12);
}

/// A message nobody will be mailed isn't kept.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_message_and_its_email_are_one_change(pool: PgPool) {
    let app = open(&pool).await;
    let refuse = "ALTER TABLE jobs ADD CHECK (payload::text NOT LIKE '%\"compose\"%')";
    sqlx::query(refuse).execute(&pool).await.unwrap();
    send(&app, &Auth::None, message())
        .await
        .assert_status(StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(count(&pool, STORED).await, 0);
}

/// The text waits in its own row alone: a job holds only which one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_queued_job_holds_none_of_the_text(pool: PgPool) {
    let app = open(&pool).await;
    send(&app, &Auth::None, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    let jobs: Vec<String> = sqlx::query_scalar("SELECT to_jsonb(j)::text FROM jobs j")
        .fetch_all(&pool)
        .await
        .unwrap();
    let jobs = jobs.join("\n");
    assert!(jobs.contains("site@example.org"), "{jobs}");
    for text in ["Zoe", "zoe@example.net", "Lost", "lantern", "harbour"] {
        assert!(!jobs.contains(text), "`{text}` is in {jobs}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_message_deleted_before_its_email_sends_none(pool: PgPool) {
    let app = open(&pool).await;
    for _ in 0..2 {
        send(&app, &Auth::None, message())
            .await
            .assert_status(StatusCode::ACCEPTED);
    }
    let first = "DELETE FROM contact_messages WHERE id = (SELECT min(id) FROM contact_messages)";
    sqlx::query(first).execute(&pool).await.unwrap();
    assert_eq!(letters(&app).await.len(), 1);
    // Its job is done, not failed and tried again for days.
    let failing = "SELECT count(*) FROM jobs WHERE last_error IS NOT NULL";
    assert_eq!(count(&pool, failing).await, 0);
}

async fn delete_account(app: &TestApp, who: &Member) {
    app.post(
        "/api/v1/me/delete",
        &who.auth,
        json!({ "current_password": "a long passphrase" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_accounts_messages_go_with_it(pool: PgPool) {
    let app = open(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for auth in [&ana.auth, &ana.auth, &bob.auth, &Auth::None] {
        send(&app, auth, message())
            .await
            .assert_status(StatusCode::ACCEPTED);
    }
    app.kernel.run_pending().await.unwrap();
    delete_account(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    let left: Vec<Option<i64>> =
        sqlx::query_scalar("SELECT account_id FROM contact_messages ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(left, [Some(bob.account_id.get()), None]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_takes_along_what_they_wrote(pool: PgPool) {
    let app = open(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    send(&app, &ana.auth, message())
        .await
        .assert_status(StatusCode::ACCEPTED);
    send(&app, &bob.auth, with("body", "What Bob wrote to the site."))
        .await
        .assert_status(StatusCode::ACCEPTED);
    let scope = una_identity::export::scope(app.state(), ana.account_id)
        .await
        .unwrap();
    let sources = app.state().ext::<una_identity::export::ExportSources>();
    let sources = sources.all();
    let source = sources.iter().find(|s| s.name() == "contact").unwrap();
    let data = source.export(app.state(), &scope).await.unwrap().data;
    let messages = data["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "{data}");
    for field in ["name", "email", "subject", "body"] {
        assert_eq!(messages[0][field], message()[field]);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn messages_are_kept_for_thirty_days(pool: PgPool) {
    let app = open(&pool).await;
    for (subject, days) in [("Month old", 31), ("Nearly so", 29)] {
        send(&app, &Auth::None, with("subject", subject))
            .await
            .assert_status(StatusCode::ACCEPTED);
        sqlx::query(
            "UPDATE contact_messages SET created_at = now() - make_interval(days => $2)
             WHERE subject = $1",
        )
        .bind(subject)
        .bind(days)
        .execute(&pool)
        .await
        .unwrap();
    }
    Enqueue::new(&PruneMessages)
        .unwrap()
        .send(&mut pool.acquire().await.unwrap(), app.state().ids())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT subject FROM contact_messages")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, ["Nearly so"]);
}

async fn page(app: &TestApp) -> Value {
    let page = app
        .get("/api/v1/layout/resolve?path=/contact", &Auth::None)
        .await;
    page.assert_ok().clone()
}

/// The page's form, answered with everything a client draws it from.
fn form(page: &Value) -> &Value {
    let blocks = page["cells"][0]["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 1, "{page}");
    assert_eq!(blocks[0]["kind"], "layout.form");
    &blocks[0]
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_page_has_the_form_until_the_module_is_off(pool: PgPool) {
    let app = open(&pool).await;
    let page_on = page(&app).await;
    let data = &form(&page_on)["data"];
    assert_eq!(data["allowed"], true, "{page_on}");
    assert_eq!(data["action"], "/api/v1/contact");
    let fields: Vec<_> = data["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["field"].clone())
        .collect();
    assert_eq!(fields, ["name", "email", "subject", "body"]);
    let mut required = data["schema"]["required"].as_array().unwrap().clone();
    required.sort_by_key(ToString::to_string);
    assert_eq!(required, ["body", "email", "name", "subject"]);

    app.state()
        .modules()
        .set_enabled(app.state().db(), "contact", false)
        .await
        .unwrap();
    app.sync().await;
    for auth in [&Auth::None, &app.member("ana").await.auth] {
        assert_eq!(
            app.get("/api/v1/forms/contact.send", auth).await.status,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&app, auth, message()).await.status,
            StatusCode::NOT_FOUND
        );
    }
    let page_off = page(&app).await;
    assert!(form(&page_off)["data"].is_null(), "{page_off}");
    assert_eq!(count(&pool, STORED).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_settings_take_an_address_or_none(pool: PgPool) {
    let app = app(&pool).await;
    let boss = app.member("boss").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let uri = "/api/v1/admin/settings/contact";
    for (email, status) in [
        ("", StatusCode::OK),
        ("site@example.org", StatusCode::OK),
        (" site@example.org ", StatusCode::OK),
        ("site", StatusCode::UNPROCESSABLE_ENTITY),
        // Addresses by their looks, which the mailer can't send to.
        ("mailto:site@example.org", StatusCode::UNPROCESSABLE_ENTITY),
        ("site@example.org,", StatusCode::UNPROCESSABLE_ENTITY),
        ("site..desk@example.org", StatusCode::UNPROCESSABLE_ENTITY),
        ("info@сайт.рф", StatusCode::UNPROCESSABLE_ENTITY),
        (
            "a@example.org, b@example.org",
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let reply = app.put(uri, &boss.auth, json!({ "email": email })).await;
        assert_eq!(reply.status, status, "{email}: {}", reply.body);
    }
}

/// Puts the site back to before the module's migration, changes it as `sql`
/// says, and runs the migration on what there is.
async fn migrated_after(pool: &PgPool, sql: &'static str) {
    let before = "DROP TABLE contact_messages;
        DELETE FROM pages WHERE id = 44;
        DELETE FROM menu_items WHERE target->>'path' = '/contact'";
    let migration = include_str!("../../../migrations/20261226000143_contact.sql");
    for step in [before, sql, migration] {
        let mut tx = pool.begin().await.unwrap();
        sqlx::raw_sql(step).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
    }
}

/// The paths the menu `name` leads to, in order.
async fn menu(pool: &PgPool, name: &str) -> Vec<Option<String>> {
    sqlx::query_scalar(
        "SELECT target->>'path' FROM menu_items WHERE menu = $1 ORDER BY position, id",
    )
    .bind(name)
    .fetch_all(pool)
    .await
    .unwrap()
}

const BLOCKS: &str = "SELECT count(*) FROM page_blocks b JOIN pages p ON p.id = b.page_id
                      WHERE p.uri = '/contact'";

/// UNA's places for the links, on a site that still has what they stand
/// after; a site that has its own page there or arranged its menus itself
/// keeps them as they are.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_migration_leaves_what_a_site_made_itself(pool: PgPool) {
    let path = |path: &str| Some(path.to_owned());
    let all = || {
        [path("/about"), path("/terms"), path("/privacy")]
            .into_iter()
            .collect::<Vec<_>>()
    };
    let ours = [all(), vec![path("/contact"), None, None, None]].concat();
    assert_eq!(menu(&pool, "footer").await, ours);
    let visitor = [path("/"), path("/about"), path("/contact")];
    assert_eq!(menu(&pool, "visitor").await, visitor);

    // The visitors' menu was saved in Studio, which gives its items new ids.
    migrated_after(
        &pool,
        "UPDATE menu_items SET id = id + 1000000 WHERE menu = 'visitor'",
    )
    .await;
    assert_eq!(menu(&pool, "footer").await, ours);
    assert_eq!(menu(&pool, "visitor").await, visitor[..2]);
    assert_eq!(count(&pool, BLOCKS).await, 1);

    // The site's own page has the address: no form on it, and no new links.
    migrated_after(
        &pool,
        "INSERT INTO pages (id, uri, layout, title) VALUES (1000000, '/contact', 'single', 'Find us')",
    )
    .await;
    assert_eq!(count(&pool, BLOCKS).await, 0);
    assert_eq!(
        menu(&pool, "footer").await,
        [all(), vec![None, None, None]].concat()
    );
    let pages = "SELECT count(*) FROM pages WHERE id = 44";
    assert_eq!(count(&pool, pages).await, 0);
}
