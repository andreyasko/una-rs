//! Emails in the layout: a plain-text and an HTML part, the site's name,
//! the button, and for notification and news emails the unsubscribe link
//! and the one-click headers (RFC 8058) that switch them off.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures::future::BoxFuture;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use una_core::Id;
use una_kernel::{AppState, Manifest, Module, Registrar};
use una_mail::{
    ComposeWith, Composed, Composer, Composers, EmailClass, EmailItem, Mailer, ReplyTo, SendEmail,
    SentEmail,
};
use una_testkit::{Auth, Member, TestApp, mailboxes};

const UNSUBSCRIBE: &str = "/api/v1/email/unsubscribe";

/// The wording of the emails these tests send.
struct Letters;

impl Module for Letters {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "letters",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.translations(
            "en",
            r#"{
                "letters.followed.subject": "{actor} started following you",
                "letters.followed.body": "Hi,\n\n{actor} started following you on {site}.\n\n{link}",
                "letters.list.subject": "{count} new notifications",
                "letters.list.body": "Hi,\n\nYou have {count} new notifications on {site}.\n\n{link}",
                "letters.line": "{actor} started following you"
            }"#,
        );
        r.install(|state: AppState| async move {
            let composer = std::sync::Arc::new(Answered);
            state.ext::<Composers>().install(composer);
            Ok(())
        });
    }
}

/// Words an email that `data` says whom to answer.
struct Answered;

impl Composer for Answered {
    fn name(&self) -> &'static str {
        "letters"
    }

    fn compose<'a>(
        &'a self,
        _state: &'a AppState,
        data: &'a Value,
        _locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Composed>>> {
        Box::pin(async move {
            let text = |key: &str| data[key].as_str().unwrap().to_owned();
            Ok(Some(Composed {
                template: "letters.list".into(),
                args: BTreeMap::from([("count".into(), "2".into())]),
                reply_to: Some(ReplyTo {
                    name: text("name"),
                    email: text("email"),
                }),
                ..Composed::default()
            }))
        })
    }
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![std::sync::Arc::new(Letters)]).await
}

async fn queue(app: &TestApp, email: SendEmail) {
    let mut tx = app.state().db().rw().begin().await.unwrap();
    email.queue(&mut tx, app.state().ids()).await.unwrap();
    tx.commit().await.unwrap();
    app.kernel.run_pending().await.unwrap();
}

fn notification(member: &Member, to: &str) -> SendEmail {
    SendEmail {
        to: to.into(),
        locale: "en".into(),
        template: "letters.followed".into(),
        args: BTreeMap::from([
            ("actor".into(), "Bob <script>".into()),
            ("link".into(), "https://app.example/profiles/1".into()),
        ]),
        class: EmailClass::Notification,
        account: Some(member.account_id),
        ..SendEmail::default()
    }
}

/// The last email sent to `to`.
async fn last_to(app: &TestApp, to: &str) -> SentEmail {
    app.emails()
        .await
        .into_iter()
        .rev()
        .find(|e| e.to == to)
        .expect("an email")
}

/// Posts `body` as `content_type` to `uri`, as a mail app would.
async fn post_raw(
    app: &TestApp,
    uri: &str,
    content_type: &str,
    body: &str,
) -> (StatusCode, Vec<u8>) {
    app.sync().await;
    let response = app
        .router
        .clone()
        .oneshot(
            Request::post(uri)
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(body.to_owned()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, bytes.to_vec())
}

async fn switches(app: &TestApp, account: Id) -> (bool, bool) {
    sqlx::query_as("SELECT email_notifications, email_news FROM accounts WHERE id = $1")
        .bind(account.get())
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_system_email_has_both_parts_and_no_unsubscribe_link(pool: PgPool) {
    let app = app(&pool).await;
    app.member("ana").await;
    let email = last_to(&app, "ana@example.com").await;
    assert_eq!(email.subject, "Confirm your email for UNA");

    // Both parts, in one multipart/alternative message.
    assert!(email.raw.contains("multipart/alternative"), "{}", email.raw);
    assert!(email.raw.contains("text/plain"));
    assert!(email.raw.contains("text/html"));
    let link = email
        .body
        .lines()
        .find(|l| l.starts_with("https://app.example/verify-email?token="))
        .expect("the link in the text")
        .to_owned();
    assert!(email.body.contains("Hi ana,"), "{}", email.body);
    assert!(email.body.contains("This email was sent by UNA."));
    // The HTML part: the site's name, the button with its label and the
    // address under it for clients that drop buttons.
    assert!(email.html.starts_with("<!DOCTYPE html>"));
    assert!(email.html.contains(">UNA</span>"), "{}", email.html);
    assert!(email.html.contains(">Confirm email</a>"), "{}", email.html);
    let escaped = link.replace('/', "&#x2f;");
    assert!(
        email.html.contains(&format!("href=\"{escaped}\"")),
        "{}",
        email.html
    );
    assert!(email.html.contains("background-color:#2563eb"));

    // Nothing to unsubscribe from.
    assert_eq!(email.header("List-Unsubscribe"), None);
    assert_eq!(email.header("List-Unsubscribe-Post"), None);
    assert!(!email.raw.contains("List-Unsubscribe"));
    assert!(!email.body.contains("/unsubscribe"));
    assert!(!email.html.contains("unsubscribe"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_notification_email_unsubscribes_in_one_click(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    queue(&app, notification(&ana, "ana@example.com")).await;
    let email = last_to(&app, "ana@example.com").await;
    assert_eq!(email.subject, "Bob <script> started following you");
    // Names are escaped in the HTML part, as written in the text one.
    assert!(email.html.contains("Bob &lt;script&gt;"));
    assert!(!email.html.contains("<script>"));
    assert!(
        email
            .body
            .contains("Bob <script> started following you on UNA.")
    );

    // RFC 8058: an https address mail apps post to, and the one-click line.
    let header = email.header("List-Unsubscribe").unwrap();
    let address = header
        .strip_prefix("<http://localhost:8080")
        .and_then(|h| h.strip_suffix('>'))
        .unwrap_or_else(|| panic!("{header}"));
    assert!(
        address.starts_with(&format!("{UNSUBSCRIBE}?token=")),
        "{address}"
    );
    assert_eq!(
        email.header("List-Unsubscribe-Post"),
        Some("List-Unsubscribe=One-Click")
    );
    assert!(
        email
            .raw
            .contains("List-Unsubscribe-Post: List-Unsubscribe=One-Click")
    );
    // The footer's links: the settings page, and the page that unsubscribes.
    let token = address.split_once("token=").unwrap().1;
    let page = format!("https://app.example/unsubscribe?token={token}");
    assert!(
        email.body.contains(&format!("Unsubscribe: {page}")),
        "{}",
        email.body
    );
    assert!(
        email
            .body
            .contains("Notification settings: https://app.example/settings/notifications")
    );
    assert!(email.html.contains(&page.replace('/', "&#x2f;")));

    // A mail app's one-click post switches notification emails off, and
    // only those.
    let (status, _) = post_raw(
        &app,
        address,
        "application/x-www-form-urlencoded",
        "List-Unsubscribe=One-Click",
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(switches(&app, ana.account_id).await, (false, false));
    // Again: the same answer.
    let (again, _) = post_raw(
        &app,
        address,
        "application/x-www-form-urlencoded",
        "List-Unsubscribe=One-Click",
    )
    .await;
    assert_eq!(again, StatusCode::NO_CONTENT);
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["email_notifications"], false);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_page_unsubscribes_from_news_with_its_token(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.patch("/api/v1/me", &ana.auth, json!({ "email_news": true }))
        .await;
    assert_eq!(switches(&app, ana.account_id).await, (true, true));
    let token = app
        .state()
        .ext::<Mailer>()
        .unsubscribe_token(ana.account_id, EmailClass::News);
    // What the page sends: JSON, signed out.
    let reply = app
        .post(UNSUBSCRIBE, &Auth::None, json!({ "token": token }))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(switches(&app, ana.account_id).await, (true, false));
    // A form with the token in it works too.
    let token = app
        .state()
        .ext::<Mailer>()
        .unsubscribe_token(ana.account_id, EmailClass::Notification);
    let (status, _) = post_raw(
        &app,
        UNSUBSCRIBE,
        "application/x-www-form-urlencoded",
        &format!("token={token}"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(switches(&app, ana.account_id).await, (false, false));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn any_token_is_answered_alike(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mailer = app.state().ext::<Mailer>();
    let valid = mailer.unsubscribe_token(ana.account_id, EmailClass::Notification);
    // A token for an account there isn't, one changed by a character, one
    // that isn't a token at all.
    let unknown = mailer.unsubscribe_token(Id::from_raw(987_654_321), EmailClass::Notification);
    let mut tampered = valid.clone().into_bytes();
    tampered[3] = if tampered[3] == b'A' { b'B' } else { b'A' };
    let tampered = String::from_utf8(tampered).unwrap();
    let mut answers = Vec::new();
    for token in [&unknown, &tampered, &"nonsense".to_owned()] {
        let (status, body) = post_raw(
            &app,
            &format!("{UNSUBSCRIBE}?token={token}"),
            "application/x-www-form-urlencoded",
            "List-Unsubscribe=One-Click",
        )
        .await;
        answers.push((status, body));
    }
    assert!(
        answers
            .iter()
            .all(|a| a == &(StatusCode::NO_CONTENT, Vec::new())),
        "{answers:?}"
    );
    // None of them touched an account.
    assert_eq!(switches(&app, ana.account_id).await, (true, false));
    // The valid one answers the same, and does.
    let (status, body) = post_raw(
        &app,
        &format!("{UNSUBSCRIBE}?token={valid}"),
        "application/x-www-form-urlencoded",
        "List-Unsubscribe=One-Click",
    )
    .await;
    assert_eq!((status, body), (StatusCode::NO_CONTENT, Vec::new()));
    assert_eq!(switches(&app, ana.account_id).await, (false, false));

    // Without a token there's nothing to answer for.
    let reply = app.post(UNSUBSCRIBE, &Auth::None, json!({})).await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_list_comes_before_the_button(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut email = notification(&ana, "ana@example.com");
    email.template = "letters.list".into();
    email.args = BTreeMap::from([
        ("count".into(), "2".into()),
        ("link".into(), "https://app.example/notifications".into()),
    ]);
    email.items = vec![
        EmailItem {
            template: "letters.line".into(),
            args: BTreeMap::from([("actor".into(), "Bob".into())]),
            link: Some("https://app.example/profiles/2".into()),
        },
        EmailItem {
            template: "letters.line".into(),
            args: BTreeMap::from([("actor".into(), "Cyd".into())]),
            link: Some("https://app.example/profiles/3".into()),
        },
    ];
    queue(&app, email).await;
    let email = last_to(&app, "ana@example.com").await;
    let bob = email.body.find("- Bob started following you").unwrap();
    let cyd = email.body.find("- Cyd started following you").unwrap();
    let link = email
        .body
        .find("\nhttps://app.example/notifications")
        .unwrap();
    assert!(bob < cyd && cyd < link, "{}", email.body);
    let item = email.html.find("Bob started following you").unwrap();
    let button = email
        .html
        .find("border-radius:8px;background-color")
        .unwrap();
    assert!(item < button);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn opening_the_list_address_leads_to_the_page_and_changes_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    queue(&app, notification(&ana, "ana@example.com")).await;
    let email = last_to(&app, "ana@example.com").await;
    let header = email.header("List-Unsubscribe").unwrap();
    let address = header
        .strip_prefix('<')
        .and_then(|h| h.strip_suffix('>'))
        .unwrap();
    let token = address.split_once("token=").unwrap().1;
    let before = switches(&app, ana.account_id).await;
    assert!(before.0);
    // A guest's GET, as a mail app or a link scanner sends it.
    let (status, headers, _) = app.raw(address).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(
        headers[header::LOCATION],
        format!("https://app.example/unsubscribe?token={token}")
    );
    assert_eq!(switches(&app, ana.account_id).await, before);
    // Without a token, the page alone.
    let (status, headers, _) = app.raw(UNSUBSCRIBE).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(headers[header::LOCATION], "https://app.example/unsubscribe");
}

/// Emails that wait, one for the account and one about the address, sent
/// after `change` to the account. Answers who got each.
async fn sent_after(app: &TestApp, member: &Member, change: &'static str) -> [Vec<String>; 2] {
    let old = "ana@example.com";
    let ours = SendEmail {
        class: EmailClass::System,
        ..notification(member, old)
    };
    let about_the_address = SendEmail {
        template: "letters.list".into(),
        args: BTreeMap::from([("count".into(), "2".into())]),
        account: None,
        ..ours.clone()
    };
    let mut tx = app.state().db().rw().begin().await.unwrap();
    for email in [&ours, &about_the_address] {
        email.queue(&mut tx, app.state().ids()).await.unwrap();
    }
    sqlx::query(change)
        .bind(member.account_id.get())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let sent = app.emails().await;
    ["started following you", "2 new notifications"].map(|subject| {
        let of = sent.iter().filter(|e| e.subject.contains(subject));
        of.map(|e| e.to.clone()).collect()
    })
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mail_for_an_account_goes_to_the_address_it_has_when_sent(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let moved = "UPDATE accounts SET email = 'ana@new.example' WHERE id = $1";
    let [ours, about_the_address] = sent_after(&app, &ana, moved).await;
    assert_eq!(ours, ["ana@new.example"]);
    // A confirmation, or a warning to an address given up, names no account.
    assert_eq!(about_the_address, ["ana@example.com"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_mail_for_an_account_that_cant_be_mailed_isnt_sent(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for change in [
        "UPDATE accounts SET email_verified_at = NULL WHERE id = $1",
        "UPDATE accounts SET status = 'suspended', email_verified_at = now() WHERE id = $1",
    ] {
        let [ours, _] = sent_after(&app, &ana, change).await;
        assert_eq!(ours, Vec::<String>::new(), "{change}");
    }
}

/// Sends an email whose answers go to `name` at `email`.
async fn answered_to(app: &TestApp, name: &str, email: &str) -> SentEmail {
    let queued = SendEmail {
        to: "site@example.com".into(),
        locale: "en".into(),
        compose: Some(ComposeWith {
            by: "letters".into(),
            data: json!({ "name": name, "email": email }),
        }),
        ..SendEmail::default()
    };
    let before = app.emails().await.len();
    queue(app, queued).await;
    let sent = app.emails().await;
    assert_eq!(sent.len(), before + 1, "{name} <{email}>: {sent:#?}");
    sent.into_iter().next_back().unwrap()
}

/// Whatever a person calls themselves, an answer goes to their address and
/// to no other, under the name they typed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reply_goes_to_the_one_the_email_is_from(pool: PgPool) {
    let app = app(&pool).await;
    let long = "Ж".repeat(150);
    for name in [
        "Ana",
        "Ana Ivanova",
        r#"Ana "Annie" \ Ivanova"#,
        "Ivanova, Ana",
        "Анна Иванова",
        r#"Иванова, "Аня""#,
        "Eve <eve@evil.example>, mallory@evil.example",
        "=?utf-8?b?QW5h?=",
        long.as_str(),
    ] {
        let sent = answered_to(&app, name, "ana@example.com").await;
        assert_eq!(
            mailboxes(&sent.raw, "Reply-To"),
            [(name.to_owned(), "ana@example.com".to_owned())],
            "{}",
            sent.raw
        );
        assert!(sent.header("Reply-To").unwrap().contains("ana@example.com"));
        // It's from the site, whoever wrote.
        assert_eq!(mailboxes(&sent.raw, "To").len(), 1);
        assert_eq!(mailboxes(&sent.raw, "From")[0].1, "no-reply@localhost");
    }
}

/// A name can't end the header and start another, and an address the header
/// can't carry leaves the email without one instead of never sent.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reply_address_never_breaks_the_email(pool: PgPool) {
    let app = app(&pool).await;
    let injected = "Ana\r\nBcc: mallory@evil.example\r\n";
    let sent = answered_to(&app, injected, "ana@example.com").await;
    assert_eq!(mailboxes(&sent.raw, "Bcc"), []);
    assert_eq!(
        mailboxes(&sent.raw, "Reply-To"),
        [(
            "Ana  Bcc: mallory@evil.example".to_owned(),
            "ana@example.com".to_owned()
        )]
    );
    // No name is no name, not an empty one.
    let sent = answered_to(&app, " ", "ana@example.com").await;
    assert_eq!(sent.header("Reply-To"), Some("ana@example.com"));

    for email in [
        "not an address",
        "a..b@example.com",
        "ana@example.com, mallory@evil.example",
        "ana@example.com\r\nBcc: mallory@evil.example",
        "анна@пример.example",
        "",
    ] {
        let sent = answered_to(&app, "Ana", email).await;
        assert_eq!(sent.header("Reply-To"), None, "{email}");
        assert_eq!(mailboxes(&sent.raw, "Reply-To"), [], "{email}");
        assert_eq!(mailboxes(&sent.raw, "Bcc"), [], "{email}");
    }
}
