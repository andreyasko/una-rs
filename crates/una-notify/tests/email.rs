//! Notifications by email: held, gathered per recipient, sent once, in the
//! recipient's language, and only what they still want and haven't read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_kernel::{Manifest, Module, Registrar};
use una_mail::SentEmail;
use una_testkit::{Member, TestApp};

/// German wording of a follow, so a recipient's language can be told.
struct German;

impl Module for German {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "german",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.translations(
            "de",
            r#"{
                "graph.notification.followed.email.subject": "{actor} folgt dir jetzt",
                "graph.notification.followed.email.body": "Hallo,\n\n{actor} folgt dir jetzt auf {site}.\n\n{link}"
            }"#,
        );
    }
}

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(German),
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
        ],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::AdminSettings {
                require_two_factor: false,
            },
        )
        .await
        .unwrap();
    app
}

async fn follow(app: &TestApp, fan: &Member, star: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", star.profile_id),
            &fan.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
}

async fn post(app: &TestApp, author: &Member, title: &str) -> String {
    let post = app
        .post(
            "/api/v1/posts",
            &author.auth,
            json!({ "title": title, "body_html": "<p>In the garden</p>" }),
        )
        .await;
    assert_eq!(post.status, StatusCode::CREATED, "{}", post.body);
    app.kernel.run_pending().await.unwrap();
    post.body["id"].as_str().unwrap().to_owned()
}

async fn comment(app: &TestApp, author: &Member, on: &str) {
    let comment = app
        .post(
            &format!("/api/v1/content/{on}/comments"),
            &author.auth,
            json!({ "body": "Lovely" }),
        )
        .await;
    assert!(comment.status.is_success(), "{}", comment.body);
    app.kernel.run_pending().await.unwrap();
}

/// Ends every hold now, as if `notify.email_hold_seconds` had passed, and
/// runs what was waiting (every job twice, as the test kit does).
async fn hold_over(app: &TestApp) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// Notification emails `member` got: every email to them but the one
/// confirming their address.
async fn inbox(app: &TestApp, member: &str) -> Vec<SentEmail> {
    app.kernel.run_pending().await.unwrap();
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.to == format!("{member}@example.com") && !e.subject.starts_with("Confirm"))
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_notification_goes_out_once_after_the_hold(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    // Held.
    assert!(inbox(&app, "ana").await.is_empty());
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    let email = &sent[0];
    assert_eq!(email.subject, "bob started following you");
    let profile = format!("https://app.example/profiles/{}", bob.profile_id);
    assert!(
        email.body.contains("bob started following you on UNA."),
        "{}",
        email.body
    );
    assert!(email.body.contains(&profile), "{}", email.body);
    assert!(email.html.contains(">View on UNA</a>"), "{}", email.html);
    assert!(email.header("List-Unsubscribe").is_some());
    // The job ran twice (the test kit runs each twice), and runs again:
    // still one email.
    hold_over(&app).await;
    assert_eq!(inbox(&app, "ana").await.len(), 1);
    // The watermark moved: the job finds nothing new.
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'notify.email'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(waiting, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_was_read_during_the_hold_isnt_sent(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    let reply = app
        .post("/api/v1/notifications/read", &ana.auth, json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    hold_over(&app).await;
    assert!(inbox(&app, "ana").await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_comes_during_the_hold_goes_in_one_email(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    for title in ["Tulips", "Roses", "Daisies"] {
        let id = post(&app, &ana, title).await;
        comment(&app, &bob, &id).await;
    }
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    let email = &sent[0];
    assert_eq!(email.subject, "3 new notifications on UNA");
    // Newest first, each linking to its page, before the button.
    let lines: Vec<usize> = ["Daisies", "Roses", "Tulips"]
        .iter()
        .map(|title| {
            email
                .body
                .find(&format!(
                    "- bob commented on {title}\n  https://app.example/posts/"
                ))
                .unwrap_or_else(|| panic!("{title} in {}", email.body))
        })
        .collect();
    assert!(lines.windows(2).all(|w| w[0] < w[1]), "{}", email.body);
    let button = email
        .body
        .find("\nhttps://app.example/notifications")
        .unwrap();
    assert!(lines[2] < button);
    assert!(email.html.contains(">See all notifications</a>"));
    assert!(email.html.contains(">bob commented on Daisies</a>"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_notification_that_gathered_others_names_them(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for fan in ["bob", "cyd", "dee"] {
        let fan = app.member(fan).await;
        follow(&app, &fan, &ana).await;
    }
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].subject, "dee and 2 others started following you");

    // One more later, while the first is still unread, is an email of its own.
    let eve = app.member("eve").await;
    follow(&app, &eve, &ana).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].subject, "eve and 3 others started following you");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn it_goes_out_in_the_recipients_language(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    sqlx::query("UPDATE accounts SET locale = 'de' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    // A catalog the server ships is offered to the site: until the site
    // switches German on, nobody is written to in it.
    follow(&app, &cyd, &ana).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].subject, "cyd started following you");
    sqlx::query("UPDATE notifications SET read_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO i18n_languages (locale, title) VALUES ('de', 'Deutsch')")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    follow(&app, &bob, &ana).await;
    hold_over(&app).await;
    let sent: Vec<SentEmail> = inbox(&app, "ana").await.into_iter().skip(1).collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].subject, "bob folgt dir jetzt");
    assert!(sent[0].body.contains("bob folgt dir jetzt auf UNA."));
    assert!(sent[0].html.contains("<html lang=\"de\" dir=\"ltr\">"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn choices_made_during_the_hold_are_honoured(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    // Ana switches follows off by email while one waits.
    follow(&app, &bob, &ana).await;
    let reply = app
        .put(
            "/api/v1/me/notification-settings",
            &ana.auth,
            json!({ "changes": [{ "kind": "graph.followed", "channel": "email", "enabled": false }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // Bob all notification emails.
    follow(&app, &ana, &bob).await;
    app.patch(
        "/api/v1/me",
        &bob.auth,
        json!({ "email_notifications": false }),
    )
    .await;
    // Cyd's address stops being confirmed, Dee's account is suspended.
    follow(&app, &ana, &cyd).await;
    follow(&app, &ana, &dee).await;
    sqlx::query("UPDATE accounts SET email_verified_at = NULL WHERE id = $1")
        .bind(cyd.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(dee.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    hold_over(&app).await;
    for member in ["ana", "bob", "cyd", "dee"] {
        assert!(inbox(&app, member).await.is_empty(), "{member}");
    }
    // What waited isn't sent later when they're switched back on.
    app.patch(
        "/api/v1/me",
        &bob.auth,
        json!({ "email_notifications": true }),
    )
    .await;
    hold_over(&app).await;
    assert!(inbox(&app, "bob").await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_email_about_an_item_links_to_its_page(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = post(&app, &ana, "Spring garden").await;
    comment(&app, &bob, &id).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].subject, "bob commented on Spring garden");
    assert!(
        sent[0]
            .body
            .contains(&format!("https://app.example/posts/{id}")),
        "{}",
        sent[0].body
    );
}

/// Delivers a follow of `star` by `fan` as event `event`, as the
/// subscriber does, for an event whose delivery comes late.
async fn deliver_follow(app: &TestApp, event: una_core::Id, fan: &Member, star: &Member) {
    una_notify::deliver(
        app.state(),
        event,
        una_notify::Note::new(
            star.profile_id,
            "graph.followed",
            fan.profile_id,
            "graph.followed".into(),
        ),
    )
    .await
    .unwrap();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_notification_delivered_late_still_goes_out(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
    );
    // Events made before bob's follow, delivered after its email (a retried
    // subscriber, a slow fan-out): their ids are older than any it sent.
    let (early, earlier) = (app.state().new_id().unwrap(), app.state().new_id().unwrap());
    follow(&app, &bob, &ana).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1, "{sent:?}");

    // One that coalesces into the row that was emailed, still unread.
    deliver_follow(&app, early, &cyd, &ana).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[1].subject, "bob and one other started following you");
    // Once.
    hold_over(&app).await;
    assert_eq!(inbox(&app, "ana").await.len(), 2);

    // One that starts a row of its own, after ana read the others.
    let reply = app
        .post("/api/v1/notifications/read", &ana.auth, json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    deliver_follow(&app, earlier, &dee, &ana).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert_eq!(sent[2].subject, "dee started following you");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_not_shown_in_the_app_starts_afresh_once_emailed(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let reply = app
        .put(
            "/api/v1/me/notification-settings",
            &ana.auth,
            json!({ "changes": [{ "kind": "graph.followed", "channel": "in_app", "enabled": false }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    follow(&app, &bob, &ana).await;
    hold_over(&app).await;
    follow(&app, &cyd, &ana).await;
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    let subjects: Vec<&str> = sent.iter().map(|e| e.subject.as_str()).collect();
    // Not "cyd and one other": bob's went out already.
    assert_eq!(
        subjects,
        ["bob started following you", "cyd started following you"]
    );
    // Neither is in the app.
    let list = app.get("/api/v1/notifications", &ana.auth).await;
    assert_eq!(list.body["items"], json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_written_while_the_job_runs_goes_out_after_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    follow(&app, &bob, &ana).await;
    // Ana's job starts and reads what's due, before cyd's follow commits.
    sqlx::query(
        "UPDATE jobs SET status = 'running', locked_by = 'elsewhere',
                         locked_until = now() + interval '1 hour'
         WHERE kind = 'notify.email'",
    )
    .execute(&pool)
    .await
    .unwrap();
    follow(&app, &cyd, &ana).await;
    // It ends without having seen it.
    sqlx::query("DELETE FROM jobs WHERE kind = 'notify.email' AND status = 'running'")
        .execute(&pool)
        .await
        .unwrap();
    hold_over(&app).await;
    let sent = inbox(&app, "ana").await;
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].subject, "cyd and one other started following you");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_from_a_profile_blocked_since_isnt_sent(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    follow(&app, &bob, &ana).await;
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    hold_over(&app).await;
    assert!(inbox(&app, "ana").await.is_empty());
}
