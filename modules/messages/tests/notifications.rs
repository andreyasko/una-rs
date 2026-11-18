//! New messages by email and push (`messages.message`): one standing
//! notification per recipient and conversation while something in it is
//! unseen, pushed after a short delay and emailed after the hold, each then
//! quiet for a while, worded when it goes out, never the same message
//! twice, and ended by reading the conversation.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_kernel::{Manifest, Module, Registrar, SettingsGroup};
use una_messages::MessagesSettings;
use una_notify::push::{Pusher, SentPush};
use una_testkit::{Member, TestApp};

/// No quiet time on either channel, so what holds a second announcement
/// back is something else.
async fn without_quiet_times(app: &TestApp) {
    app.state()
        .settings()
        .update(
            app.state().db(),
            MessagesSettings {
                push_quiet_seconds: 0,
                email_quiet_seconds: 0,
                ..MessagesSettings::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
}

/// Ends the quiet time of both channels now, as if it had passed.
async fn quiet_times_over(app: &TestApp) {
    sqlx::query(
        "UPDATE notifications SET pushed_at = pushed_at - interval '2 days',
                                  emailed_at = emailed_at - interval '2 days'",
    )
    .execute(app.state().db().rw())
    .await
    .unwrap();
}

/// `who`'s `messages.message` notifications.
async fn standing(app: &TestApp, who: &Member) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM notifications WHERE kind = 'messages.message' AND recipient_id = $1",
    )
    .bind(who.profile_id.get())
    .fetch_one(app.state().db().rw())
    .await
    .unwrap()
}

/// Jobs of `kind` in the queue, waiting or not.
async fn jobs(app: &TestApp, kind: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = $1")
        .bind(kind)
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

/// What a counting statement answers.
async fn count(app: &TestApp, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(app.state().db().rw())
        .await
        .unwrap()
}

fn bodies(pushes: &[SentPush]) -> Vec<&str> {
    pushes.iter().map(|p| p.message.body.as_str()).collect()
}

/// German wording of a message, so a recipient's language can be told.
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
                "messages.notification.message.email.subject": "Neue Nachrichten: {title}",
                "messages.notification.message.email.body": "Hallo,\n\n{actor} schreibt dir auf {site}:\n\n{excerpt}\n\nUngelesen: {count}\n\n{link}",
                "messages.notification.message.push.title": "{title}",
                "messages.notification.message.push.body": "{actor} schreibt: {excerpt}"
            }"#,
        );
    }
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(German),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_messages::MessagesModule),
        ],
    )
    .await
}

/// A conversation `who` starts with `with`, and its id.
async fn start(app: &TestApp, who: &Member, with: &[&Member], title: Option<&str>) -> String {
    let mut body = json!({ "member_ids": with.iter().map(|m| m.profile_id).collect::<Vec<_>>() });
    if let Some(title) = title {
        body["title"] = json!(title);
    }
    let reply = app.post("/api/v1/conversations", &who.auth, body).await;
    assert!(reply.status.is_success(), "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Sends `text` without running what it sets off; returns the message's
/// id.
async fn post(app: &TestApp, who: &Member, conversation: &str, text: &str) -> String {
    let reply = app
        .post(
            &format!("/api/v1/conversations/{conversation}/messages"),
            &who.auth,
            json!({ "text": text }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Sends `text` and runs what it set off (the delivery, not the delayed
/// push nor the held email); returns the message's id.
async fn say(app: &TestApp, who: &Member, conversation: &str, text: &str) -> String {
    let id = post(app, who, conversation, text).await;
    app.kernel.run_pending().await.unwrap();
    id
}

async fn delete_message(app: &TestApp, who: &Member, message: &str) {
    let gone = app
        .delete(&format!("/api/v1/messages/{message}"), &who.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
}

async fn read(app: &TestApp, who: &Member, conversation: &str, message: &str) {
    let reply = app
        .post(
            &format!("/api/v1/conversations/{conversation}/read"),
            &who.auth,
            json!({ "message_id": message }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
}

async fn mute(app: &TestApp, who: &Member, conversation: &str) {
    let reply = app
        .patch(
            &format!("/api/v1/conversations/{conversation}"),
            &who.auth,
            json!({ "muted": true }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

async fn block(app: &TestApp, who: &Member, whom: &Member) {
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
}

/// Gives `member` a device that takes pushes.
async fn device(app: &TestApp, member: &Member, name: &str) {
    let reply = app
        .post(
            "/api/v1/me/push-devices",
            &member.auth,
            json!({ "provider": "fcm", "token": format!("fcm-token:{name}") }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

/// Ends every push delay now, as if `messages.push_delay_seconds` had
/// passed, and runs what was waiting (every job twice, as the test kit
/// does).
async fn push_delay_over(app: &TestApp) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.push_fan_out'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// Ends every email hold now, as if `notify.email_hold_seconds` had passed.
async fn hold_over(app: &TestApp) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
        .execute(app.state().db().rw())
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// Both of them over.
async fn all_over(app: &TestApp) {
    push_delay_over(app).await;
    hold_over(app).await;
}

/// Pushes that went to `member`'s device.
fn pushes(app: &TestApp, name: &str) -> Vec<SentPush> {
    app.state()
        .ext::<Pusher>()
        .captured()
        .into_iter()
        .filter(|p| p.token == format!("fcm-token:{name}"))
        .collect()
}

/// Notification emails `member` got: every email to them but the one
/// confirming their address.
async fn inbox(app: &TestApp, member: &str) -> Vec<una_mail::SentEmail> {
    app.kernel.run_pending().await.unwrap();
    app.emails()
        .await
        .into_iter()
        .filter(|e| e.to == format!("{member}@example.com") && !e.subject.starts_with("Confirm"))
        .collect()
}

async fn in_app(app: &TestApp, who: &Member) -> (Value, i64) {
    let list = app.get("/api/v1/notifications", &who.auth).await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.body);
    let count = app
        .get("/api/v1/notifications/unread-count", &who.auth)
        .await;
    assert_eq!(count.status, StatusCode::OK, "{}", count.body);
    (
        list.body["items"].clone(),
        count.body["unread"].as_i64().unwrap(),
    )
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_offline_recipient_gets_one_push_and_one_email(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "Hello there, <b>Bob</b>!").await;
    // The push waits its delay, the email its hold.
    assert!(pushes(&app, "bob").is_empty());
    assert!(inbox(&app, "bob").await.is_empty());

    push_delay_over(&app).await;
    let sent = pushes(&app, "bob");
    assert_eq!(sent.len(), 1, "{sent:?}");
    let push = &sent[0].message;
    assert_eq!(push.title, "ana");
    // As plain text.
    assert_eq!(push.body, "ana: Hello there, Bob!");
    // The conversation with unread messages counts on the app's icon.
    assert_eq!(push.badge, Some(1));
    assert_eq!(push.data["kind"], "messages.message");
    assert_eq!(push.data["path"], format!("/messenger/inbox/{talk}"));
    assert_eq!(push.data["profile_id"], bob.profile_id.to_string());

    hold_over(&app).await;
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    let email = &emails[0];
    assert_eq!(email.subject, "New messages: ana");
    assert!(
        email.body.contains("ana wrote to you on UNA:"),
        "{}",
        email.body
    );
    assert!(email.body.contains("Hello there, Bob!"), "{}", email.body);
    assert!(
        email.body.contains("Unread messages from ana: 1"),
        "{}",
        email.body
    );
    assert!(
        email
            .body
            .contains(&format!("https://app.example/messenger/inbox/{talk}")),
        "{}",
        email.body
    );

    // Everything ran twice; nothing more went out, and none of it shows
    // in the app.
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 1);
    assert_eq!(inbox(&app, "bob").await.len(), 1);
    assert_eq!(in_app(&app, &bob).await, (json!([]), 0));
    // The author is told of nothing.
    assert!(inbox(&app, "ana").await.is_empty());
    assert_eq!(standing(&app, &ana).await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_busy_unread_conversation_is_one_notification_quiet_on_both_channels(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    device(&app, &bob, "bob").await;
    let club = start(&app, &ana, &[&bob, &cyd], Some("Garden club")).await;
    // Three within the delay: one job, one push, of the newest.
    say(&app, &ana, &club, "one").await;
    say(&app, &cyd, &club, "two").await;
    say(&app, &ana, &club, "three").await;
    assert_eq!(jobs(&app, "notify.push_fan_out").await, 1);
    push_delay_over(&app).await;
    let sent = pushes(&app, "bob");
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].message.title, "Garden club");
    assert_eq!(sent[0].message.body, "ana: three");

    // One more while it's unread is quiet...
    say(&app, &cyd, &club, "four").await;
    push_delay_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 1);
    // ...until the quiet time is over.
    quiet_times_over(&app).await;
    say(&app, &cyd, &club, "five").await;
    push_delay_over(&app).await;
    let sent = pushes(&app, "bob");
    assert_eq!(bodies(&sent), ["ana: three", "cyd: five"]);
    assert_eq!(sent[1].message.collapse_id, sent[0].message.collapse_id);

    // One email, naming the conversation and how many wait.
    hold_over(&app).await;
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert_eq!(emails[0].subject, "New messages: Garden club");
    assert!(
        emails[0].body.contains("cyd wrote to you on UNA:\n\nfive"),
        "{}",
        emails[0].body
    );
    assert!(
        emails[0]
            .body
            .contains("Unread messages from Garden club: 5"),
        "{}",
        emails[0].body
    );
    // Cyd wrote last, so she has seen everything: nothing for her, and
    // nothing kept.
    assert!(inbox(&app, "cyd").await.is_empty());
    assert_eq!(standing(&app, &cyd).await, 0);
    // Ana wrote before cyd's last two: they're what she has unseen.
    let emails = inbox(&app, "ana").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert!(
        emails[0]
            .body
            .contains("Unread messages from Garden club: 2"),
        "{}",
        emails[0].body
    );

    // The emailed notification stays, unread: more messages are the same
    // one, quiet on both channels, with a job waiting for the email's
    // quiet time to end.
    say(&app, &ana, &club, "six").await;
    all_over(&app).await;
    say(&app, &ana, &club, "seven").await;
    all_over(&app).await;
    assert_eq!(standing(&app, &bob).await, 1);
    assert_eq!(pushes(&app, "bob").len(), 2);
    assert_eq!(inbox(&app, "bob").await.len(), 1);
    let waits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'notify.email' AND run_at > now() + interval '30 minutes'
           AND payload->>'profile' = $1",
    )
    .bind(bob.profile_id.to_string())
    .fetch_one(app.state().db().rw())
    .await
    .unwrap();
    assert!(waits >= 1);

    // When it ends, one more email of what came since, to the same count.
    quiet_times_over(&app).await;
    hold_over(&app).await;
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 2, "{emails:?}");
    assert!(
        emails[1].body.contains("ana wrote to you on UNA:\n\nseven"),
        "{}",
        emails[1].body
    );
    assert!(
        emails[1]
            .body
            .contains("Unread messages from Garden club: 7"),
        "{}",
        emails[1].body
    );
    // Nothing more waits.
    all_over(&app).await;
    assert_eq!(inbox(&app, "bob").await.len(), 2);
    assert_eq!(pushes(&app, "bob").len(), 2);
}

/// Messages that keep coming, each inside the delay of the one before,
/// are pushed after the first one's delay, by one job.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn messages_that_keep_coming_dont_put_their_push_off(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "m0").await;
    for i in 1..=6 {
        // The next message comes before the waiting push's delay is over...
        say(&app, &ana, &talk, &format!("m{i}")).await;
        assert!(jobs(&app, "notify.push_fan_out").await <= 1);
        // ...and then it is.
        push_delay_over(&app).await;
        // Pushed with the first that waited; the rest fall in its quiet
        // time.
        assert_eq!(bodies(&pushes(&app, "bob")), ["ana: m1"], "after m{i}");
    }
    // A lull, and the next burst is pushed again, once.
    quiet_times_over(&app).await;
    say(&app, &ana, &talk, "m7").await;
    say(&app, &ana, &talk, "m8").await;
    assert_eq!(jobs(&app, "notify.push_fan_out").await, 1);
    push_delay_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: m1", "ana: m8"]);
    assert_eq!(standing(&app, &bob).await, 1);
}

/// A device's push job that a newer message overtook still pushes, what is
/// newest then: the newer message's own job may fall in the quiet time.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_push_overtaken_by_a_newer_message_still_goes_out(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "one").await;
    say(&app, &ana, &talk, "two").await;
    // As the fan-out queued it for the first message's event.
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload)
         SELECT $1, 'notify.push', jsonb_build_object(
             'notification', n.id::text, 'last_event', (n.last_event - 1)::text, 'device', d.id::text)
         FROM notifications n, push_devices d WHERE n.recipient_id = $2",
    )
    .bind(app.state().new_id().unwrap().get())
    .bind(bob.profile_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: two"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reading_the_conversation_ends_the_notification(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    // Read within the delay, as in an open conversation: the notification
    // goes at once, and nothing is sent.
    say(&app, &ana, &talk, "Are you there?").await;
    let last = say(&app, &ana, &talk, "Hello?").await;
    assert_eq!(standing(&app, &bob).await, 1);
    read(&app, &bob, &talk, &last).await;
    assert_eq!(standing(&app, &bob).await, 0);
    all_over(&app).await;
    assert!(pushes(&app, "bob").is_empty());
    assert!(inbox(&app, "bob").await.is_empty());

    // Read only partly: the rest still goes out, quoting what's unseen.
    let first = say(&app, &ana, &talk, "First").await;
    say(&app, &ana, &talk, "Second").await;
    read(&app, &bob, &talk, &first).await;
    assert_eq!(standing(&app, &bob).await, 1);
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: Second"]);
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1);
    assert!(emails[0].body.contains("Unread messages from ana: 1"));

    // Answering is having seen it.
    say(&app, &ana, &talk, "Ping").await;
    say(&app, &bob, &talk, "Pong").await;
    assert_eq!(standing(&app, &bob).await, 0);
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 1);
    assert_eq!(inbox(&app, "bob").await.len(), 1);
}

/// A notification its reader couldn't take with them (a job held it) is
/// dropped by the next job that looks at it, with nothing sent: here the
/// marker is moved as the read moves it, without the read's own cleanup.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_notification_left_behind_is_dropped_by_whoever_finds_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    device(&app, &bob, "bob").await;
    let seen = |who: &Member, message: String| {
        let (pool, who) = (pool.clone(), who.profile_id.get());
        async move {
            sqlx::query(
                "UPDATE conversation_members SET last_read_message_id = $2 WHERE profile_id = $1",
            )
            .bind(who)
            .bind(message.parse::<i64>().unwrap())
            .execute(&pool)
            .await
            .unwrap();
        }
    };
    // With a device, the push's job finds it first.
    let talk = start(&app, &ana, &[&bob], None).await;
    let last = say(&app, &ana, &talk, "Seen elsewhere").await;
    seen(&bob, last).await;
    assert_eq!(standing(&app, &bob).await, 1);
    push_delay_over(&app).await;
    assert_eq!(standing(&app, &bob).await, 0);
    hold_over(&app).await;
    assert!(pushes(&app, "bob").is_empty());
    assert!(inbox(&app, "bob").await.is_empty());

    // Without one, the email's.
    let talk = start(&app, &ana, &[&cyd], None).await;
    let last = say(&app, &ana, &talk, "Seen elsewhere too").await;
    seen(&cyd, last).await;
    assert_eq!(standing(&app, &cyd).await, 1);
    hold_over(&app).await;
    assert_eq!(standing(&app, &cyd).await, 0);
    assert!(inbox(&app, "cyd").await.is_empty());
}

/// Reading and sending never wait for a job that holds the notification
/// (the email job, while it decides what goes out).
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reader_or_sender_never_waits_for_a_job(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let talk = start(&app, &ana, &[&bob], None).await;
    let first = say(&app, &ana, &talk, "hello").await;
    let mut held = pool.begin().await.unwrap();
    let locked: Vec<(i64,)> =
        sqlx::query_as("SELECT id FROM notifications WHERE recipient_id = $1 FOR UPDATE")
            .bind(bob.profile_id.get())
            .fetch_all(&mut *held)
            .await
            .unwrap();
    assert_eq!(locked.len(), 1);
    let within = Duration::from_secs(5);
    tokio::time::timeout(within, read(&app, &bob, &talk, &first))
        .await
        .expect("a read waited for the job");
    tokio::time::timeout(within, post(&app, &bob, &talk, "reply"))
        .await
        .expect("a send waited for the job");
    held.rollback().await.unwrap();
    // What the reader left behind goes when the email job finds nothing
    // unseen.
    assert_eq!(standing(&app, &bob).await, 1);
    hold_over(&app).await;
    assert_eq!(standing(&app, &bob).await, 0);
    assert!(inbox(&app, "bob").await.is_empty());
}

/// A conversation read as it comes keeps nothing: no notification, no
/// delivery record, no push record, and a job per recipient at most, not
/// one per message.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn messages_read_as_they_come_leave_nothing_behind(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &ana, "ana").await;
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    for i in 0..10 {
        let (who, other) = if i % 2 == 0 {
            (&ana, &bob)
        } else {
            (&bob, &ana)
        };
        let id = say(&app, who, &talk, &format!("m{i}")).await;
        read(&app, other, &talk, &id).await;
    }
    assert_eq!(count(&app, "SELECT count(*) FROM notifications").await, 0);
    assert_eq!(
        count(&app, "SELECT count(*) FROM notification_deliveries").await,
        0
    );
    // One push job and one email job for each of the two, however many
    // messages there were.
    assert_eq!(jobs(&app, "notify.push_fan_out").await, 2);
    assert_eq!(jobs(&app, "notify.email").await, 2);
    assert_eq!(jobs(&app, "notify.push").await, 0);
    all_over(&app).await;
    assert!(pushes(&app, "ana").is_empty() && pushes(&app, "bob").is_empty());
    assert!(inbox(&app, "ana").await.is_empty() && inbox(&app, "bob").await.is_empty());
    assert_eq!(count(&app, "SELECT count(*) FROM push_deliveries").await, 0);
    assert_eq!(jobs(&app, "notify.push_fan_out").await, 0);
    assert_eq!(jobs(&app, "notify.email").await, 0);
}

/// The same newest message is never announced twice on a channel, and a
/// message that is gone announces nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_message_announces_nothing_and_not_the_one_before_again(pool: PgPool) {
    let app = app(&pool).await;
    // No quiet times: only what was announced already holds anything back.
    without_quiet_times(&app).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "older").await;
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: older"]);
    assert_eq!(inbox(&app, "bob").await.len(), 1);

    // Sent and deleted: "older" is all that is unseen, and it went out.
    // Nothing is sent, no push is even queued, and neither channel counts
    // as having gone out again.
    let went_out = async || {
        sqlx::query_as::<_, (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)>(
            "SELECT pushed_at, emailed_at FROM notifications WHERE recipient_id = $1",
        )
        .bind(bob.profile_id.get())
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = went_out().await;
    let typo = say(&app, &ana, &talk, "tpyo").await;
    delete_message(&app, &ana, &typo).await;
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: older"]);
    assert_eq!(inbox(&app, "bob").await.len(), 1);
    assert_eq!(went_out().await, before);
    assert_eq!(count(&app, "SELECT count(*) FROM push_deliveries").await, 1);

    // An event that comes late or again (delivery is at least once), after
    // its message went out with a newer one: nothing more.
    say(&app, &ana, &talk, "newer").await;
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: older", "ana: newer"]);
    assert_eq!(inbox(&app, "bob").await.len(), 2);
    let db = app.state().db().rw();
    sqlx::query("UPDATE notifications SET actors = actors + 1 WHERE recipient_id = $1")
        .bind(bob.profile_id.get())
        .execute(db)
        .await
        .unwrap();
    for (kind, payload) in [
        ("notify.email", json!({ "profile": bob.profile_id })),
        (
            "notify.push_fan_out",
            json!({ "notification": "1", "standing": {
                "recipient": bob.profile_id, "group_key": format!("messages.message:{talk}") } }),
        ),
    ] {
        sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, $2, $3)")
            .bind(app.state().new_id().unwrap().get())
            .bind(kind)
            .bind(payload)
            .execute(db)
            .await
            .unwrap();
    }
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 2);
    assert_eq!(inbox(&app, "bob").await.len(), 2);

    // A message gone before it's delivered isn't delivered.
    let cyd = app.member("cyd").await;
    let other = start(&app, &ana, &[&cyd], None).await;
    let gone = post(&app, &ana, &other, "never mind").await;
    delete_message(&app, &ana, &gone).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(standing(&app, &cyd).await, 0);
}

/// What was announced and has been seen no longer holds a channel back:
/// the quiet times are for a conversation nobody is reading.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_was_seen_ends_the_quiet_time(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    let first = say(&app, &ana, &talk, "one").await;
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 1);
    assert_eq!(inbox(&app, "bob").await.len(), 1);

    // Another comes as bob reads the first: the notification stays (there
    // is something unseen), but what it announced was seen.
    say(&app, &ana, &talk, "two").await;
    read(&app, &bob, &talk, &first).await;
    assert_eq!(standing(&app, &bob).await, 1);
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: one", "ana: two"]);
    assert_eq!(inbox(&app, "bob").await.len(), 2);

    // Unseen, it keeps quiet.
    let third = say(&app, &ana, &talk, "three").await;
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 2);
    assert_eq!(inbox(&app, "bob").await.len(), 2);

    // Pushed, read to the end, and a new message inside the quiet time:
    // a new notification, pushed and emailed again.
    read(&app, &bob, &talk, &third).await;
    assert_eq!(standing(&app, &bob).await, 0);
    say(&app, &ana, &talk, "four").await;
    all_over(&app).await;
    assert_eq!(
        bodies(&pushes(&app, "bob")),
        ["ana: one", "ana: two", "ana: four"]
    );
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 3, "{emails:?}");
    assert!(emails[2].body.contains("Unread messages from ana: 1"));
}

/// The email going out first (a hold shorter than the delay) doesn't end
/// the notification: it's still pushed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_email_before_the_push_still_pushes(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "hello").await;
    hold_over(&app).await;
    assert_eq!(inbox(&app, "bob").await.len(), 1);
    assert!(pushes(&app, "bob").is_empty());
    assert_eq!(standing(&app, &bob).await, 1);
    push_delay_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: hello"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn muted_blocked_and_departed_members_get_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, dee, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dee").await,
        app.member("eve").await,
    );
    for (member, name) in [
        (&ana, "ana"),
        (&bob, "bob"),
        (&cyd, "cyd"),
        (&dee, "dee"),
        (&eve, "eve"),
    ] {
        device(&app, member, name).await;
    }
    let club = start(&app, &ana, &[&bob, &cyd, &dee, &eve], Some("Club")).await;
    let welcome = say(&app, &ana, &club, "Welcome").await;
    all_over(&app).await;
    for (member, name) in [(&bob, "bob"), (&cyd, "cyd"), (&dee, "dee"), (&eve, "eve")] {
        assert_eq!(pushes(&app, name).len(), 1, "{name}");
        assert_eq!(inbox(&app, name).await.len(), 1, "{name}");
        read(&app, member, &club, &welcome).await;
    }

    // Bob mutes it, cyd blocks ana after the conversation started, dee
    // leaves.
    mute(&app, &bob, &club).await;
    block(&app, &cyd, &ana).await;
    let left = app
        .delete(
            &format!("/api/v1/conversations/{club}/members/{}", dee.profile_id),
            &dee.auth,
        )
        .await;
    assert_eq!(left.status, StatusCode::NO_CONTENT, "{}", left.body);
    say(&app, &ana, &club, "News").await;
    // None of the three was delivered anything.
    for member in [&bob, &cyd, &dee] {
        assert_eq!(standing(&app, member).await, 0);
    }
    // Eve mutes it after the message was delivered, while it waits.
    assert_eq!(standing(&app, &eve).await, 1);
    mute(&app, &eve, &club).await;
    all_over(&app).await;
    for name in ["bob", "cyd", "dee", "eve"] {
        assert_eq!(pushes(&app, name).len(), 1, "{name}");
        assert_eq!(inbox(&app, name).await.len(), 1, "{name}");
    }
    // The author is never told of their own.
    assert!(pushes(&app, "ana").is_empty());
    assert!(inbox(&app, "ana").await.is_empty());

    // A block made while one waits stops it too.
    let fay = app.member("fay").await;
    device(&app, &fay, "fay").await;
    let talk = start(&app, &ana, &[&fay], None).await;
    say(&app, &ana, &talk, "Hi fay").await;
    block(&app, &fay, &ana).await;
    all_over(&app).await;
    assert!(pushes(&app, "fay").is_empty());
    assert!(inbox(&app, "fay").await.is_empty());
    assert_eq!(standing(&app, &fay).await, 0);
}

/// In a group, blocking one author leaves the others' messages coming.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocking_the_latest_author_leaves_the_others_messages(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    device(&app, &bob, "bob").await;
    let club = start(&app, &ana, &[&bob, &cyd], Some("Club")).await;
    say(&app, &cyd, &club, "from cyd").await;
    say(&app, &ana, &club, "from ana").await;
    block(&app, &bob, &ana).await;
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["cyd: from cyd"]);
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert!(
        emails[0]
            .body
            .contains("cyd wrote to you on UNA:\n\nfrom cyd"),
        "{}",
        emails[0].body
    );
    assert!(
        emails[0].body.contains("Unread messages from Club: 1"),
        "{}",
        emails[0].body
    );
}

/// A member the owner removes while a message waits gets nothing of it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_removed_while_it_waits_gets_nothing(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    device(&app, &bob, "bob").await;
    let club = start(&app, &ana, &[&bob, &cyd], Some("Club")).await;
    say(&app, &ana, &club, "Just between us").await;
    assert_eq!(standing(&app, &bob).await, 1);
    let removed = app
        .delete(
            &format!("/api/v1/conversations/{club}/members/{}", bob.profile_id),
            &ana.auth,
        )
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    all_over(&app).await;
    assert!(pushes(&app, "bob").is_empty());
    assert!(inbox(&app, "bob").await.is_empty());
    assert_eq!(standing(&app, &bob).await, 0);
    // Cyd, still in it, gets hers.
    assert_eq!(inbox(&app, "cyd").await.len(), 1);
}

/// A conversation hidden while a message waits is silent until the next
/// message brings it back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_hidden_conversation_is_silent_until_it_comes_back(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "one").await;
    let hidden = app
        .delete(&format!("/api/v1/conversations/{talk}"), &bob.auth)
        .await;
    assert_eq!(hidden.status, StatusCode::NO_CONTENT, "{}", hidden.body);
    all_over(&app).await;
    assert!(pushes(&app, "bob").is_empty());
    assert!(inbox(&app, "bob").await.is_empty());
    // Kept, for when it isn't hidden.
    assert_eq!(standing(&app, &bob).await, 1);

    say(&app, &ana, &talk, "two").await;
    all_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: two"]);
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert!(emails[0].body.contains("Unread messages from ana: 2"));
    assert_eq!(standing(&app, &bob).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_channel_switched_off_stays_off(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    device(&app, &bob, "bob").await;
    device(&app, &cyd, "cyd").await;
    // Offered by email and push, not in the app.
    let settings = app.get("/api/v1/me/notification-settings", &bob.auth).await;
    let row = settings
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["kind"] == "messages.message")
        .unwrap()
        .clone();
    let channels: Vec<&str> = row["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["channel"].as_str().unwrap())
        .collect();
    assert_eq!(channels, ["email", "push"]);
    assert_eq!(row["group"], "personal");

    for (who, channel) in [(&bob, "email"), (&cyd, "push")] {
        let reply = app
            .put(
                "/api/v1/me/notification-settings",
                &who.auth,
                json!({ "changes": [{ "kind": "messages.message", "channel": channel, "enabled": false }] }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    }
    let club = start(&app, &ana, &[&bob, &cyd], None).await;
    say(&app, &ana, &club, "Hi both").await;
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 1);
    assert!(inbox(&app, "bob").await.is_empty());
    assert!(pushes(&app, "cyd").is_empty());
    assert_eq!(inbox(&app, "cyd").await.len(), 1);
    // A group without a title is called by its other members.
    assert_eq!(pushes(&app, "bob")[0].message.title, "ana, cyd");

    // Switched off while one waits: it isn't sent, and stays for the
    // channel that is on.
    say(&app, &ana, &club, "Again").await;
    quiet_times_over(&app).await;
    let reply = app
        .put(
            "/api/v1/me/notification-settings",
            &bob.auth,
            json!({ "changes": [{ "kind": "messages.message", "channel": "push", "enabled": false }] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    all_over(&app).await;
    assert_eq!(pushes(&app, "bob").len(), 1);
    assert_eq!(standing(&app, &bob).await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn it_is_worded_in_the_recipients_language_from_what_is_there_now(pool: PgPool) {
    let app = app(&pool).await;
    // The site switched on the German the server ships a catalog for.
    sqlx::query("INSERT INTO i18n_languages (locale, title) VALUES ('de', 'Deutsch')")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    sqlx::query("UPDATE accounts SET locale = 'de' WHERE id = $1")
        .bind(bob.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    let first = say(&app, &ana, &talk, "Erste").await;
    let second = say(&app, &ana, &talk, "Zweite").await;
    // Edited and deleted while they wait: the edit is quoted, the deleted
    // one isn't, nor counted.
    let edit = app
        .patch(
            &format!("/api/v1/messages/{first}"),
            &ana.auth,
            json!({ "text": "Erste, bearbeitet" }),
        )
        .await;
    assert_eq!(edit.status, StatusCode::OK, "{}", edit.body);
    delete_message(&app, &ana, &second).await;
    all_over(&app).await;
    assert_eq!(
        bodies(&pushes(&app, "bob")),
        ["ana schreibt: Erste, bearbeitet"]
    );
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert_eq!(emails[0].subject, "Neue Nachrichten: ana");
    assert!(
        emails[0].body.contains("Erste, bearbeitet") && !emails[0].body.contains("Zweite"),
        "{}",
        emails[0].body
    );
    assert!(
        emails[0].body.contains("Ungelesen: 1"),
        "{}",
        emails[0].body
    );
    assert!(emails[0].html.contains("<html lang=\"de\" dir=\"ltr\">"));

    // With every message gone, nothing goes out and nothing is kept.
    let cyd = app.member("cyd").await;
    device(&app, &cyd, "cyd").await;
    let other = start(&app, &ana, &[&cyd], None).await;
    let only = say(&app, &ana, &other, "Dritte").await;
    delete_message(&app, &ana, &only).await;
    all_over(&app).await;
    assert!(pushes(&app, "cyd").is_empty());
    assert!(inbox(&app, "cyd").await.is_empty());
    assert_eq!(standing(&app, &cyd).await, 0);
}

/// The count stops at 99+, a long message is cut at 190 characters, a
/// message of uploads alone says so, and an author who is gone is someone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn long_many_and_wordless_messages_are_worded(pool: PgPool) {
    let app = app(&pool).await;
    without_quiet_times(&app).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;

    // Uploads alone.
    let image = image::RgbImage::from_pixel(8, 6, image::Rgb([10, 90, 40]));
    let mut jpeg = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut jpeg), image::ImageFormat::Jpeg)
        .unwrap();
    let upload = app.upload(&ana.auth, "photo.jpg", &jpeg).await;
    assert_eq!(upload.status, StatusCode::CREATED, "{}", upload.body);
    let sent = app
        .post(
            &format!("/api/v1/conversations/{talk}/messages"),
            &ana.auth,
            json!({ "media_ids": [upload.body["id"]] }),
        )
        .await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    app.kernel.run_pending().await.unwrap();
    push_delay_over(&app).await;
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: Sent a file"]);

    // A long one, the hundredth unseen.
    for i in 1..99 {
        post(&app, &ana, &talk, &format!("m{i}")).await;
    }
    let long = "word ".repeat(80);
    say(&app, &ana, &talk, &long).await;
    all_over(&app).await;
    let sent = pushes(&app, "bob");
    assert_eq!(sent.len(), 2, "{:?}", bodies(&sent));
    let quoted = sent[1].message.body.strip_prefix("ana: ").unwrap();
    assert!(quoted.ends_with("word…"), "{quoted}");
    assert!(quoted.chars().count() <= 191, "{}", quoted.chars().count());
    assert!(quoted.chars().count() > 180);
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert!(
        emails[0].body.contains("Unread messages from ana: 99+"),
        "{}",
        emails[0].body
    );
    assert!(emails[0].body.contains(quoted), "{}", emails[0].body);
    assert!(!emails[0].body.contains(long.trim()));

    // Its author's profile gone: someone wrote it, not no one.
    let bump = say(&app, &ana, &talk, "bump").await;
    sqlx::query("UPDATE messages SET author_id = NULL WHERE id = $1")
        .bind(bump.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    push_delay_over(&app).await;
    let sent = pushes(&app, "bob");
    assert_eq!(sent.len(), 3, "{:?}", bodies(&sent));
    assert_eq!(sent[2].message.body, "Someone: bump");
    assert_eq!(sent[2].message.title, "ana");
}

/// Two conversations in one hold are an email about messages that leads
/// to the messenger; with a notification of another kind, one that leads
/// to the site, each line with its own link.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn several_conversations_are_one_email_that_leads_to_the_messenger(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let with_ana = start(&app, &ana, &[&bob], None).await;
    let with_cyd = start(&app, &cyd, &[&bob], None).await;
    say(&app, &ana, &with_ana, "private one").await;
    say(&app, &cyd, &with_cyd, "private two").await;
    hold_over(&app).await;
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    let email = &emails[0];
    assert_eq!(email.subject, "New messages in 2 conversations on UNA");
    assert!(
        email
            .body
            .contains("You have new messages in 2 conversations on UNA."),
        "{}",
        email.body
    );
    for (name, talk) in [("ana", &with_ana), ("cyd", &with_cyd)] {
        assert!(
            email.body.contains(&format!("New messages: {name}")),
            "{}",
            email.body
        );
        assert!(
            email
                .body
                .contains(&format!("https://app.example/messenger/inbox/{talk}")),
            "{}",
            email.body
        );
    }
    assert!(email.html.contains(">Open messages</a>"), "{}", email.html);
    let links = |email: &una_mail::SentEmail, link: &str| {
        email.body.lines().filter(|l| l.trim() == link).count()
    };
    assert!(
        links(email, "https://app.example/messenger") >= 1,
        "{}",
        email.body
    );
    assert_eq!(links(email, "https://app.example/notifications"), 0);
    // The texts aren't in a list of several.
    assert!(!email.body.contains("private one"), "{}", email.body);

    // With a follow in the same hold: the app's list doesn't have the
    // message, so the button leads to the site.
    let dee = app.member("dee").await;
    let with_dee = start(&app, &ana, &[&dee], None).await;
    say(&app, &ana, &with_dee, "hello dee").await;
    let follow = app
        .post(
            &format!("/api/v1/profiles/{}/follow", dee.profile_id),
            &cyd.auth,
            json!({}),
        )
        .await;
    assert!(follow.status.is_success(), "{}", follow.body);
    app.kernel.run_pending().await.unwrap();
    hold_over(&app).await;
    let emails = inbox(&app, "dee").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    let email = &emails[0];
    assert_eq!(email.subject, "2 new notifications on UNA");
    assert!(email.body.contains("New messages: ana"), "{}", email.body);
    assert!(
        email.body.contains("cyd started following you"),
        "{}",
        email.body
    );
    assert!(email.html.contains(">View on UNA</a>"), "{}", email.html);
    assert!(links(email, "https://app.example") >= 1, "{}", email.body);
    assert_eq!(links(email, "https://app.example/notifications"), 0);
}

/// A push about anything carries the conversations with unread messages
/// on the badge, beside the unread notifications.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_push_counts_unread_conversations_on_the_badge(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "hello").await;
    let follow = app
        .post(
            &format!("/api/v1/profiles/{}/follow", bob.profile_id),
            &cyd.auth,
            json!({}),
        )
        .await;
    assert!(follow.status.is_success(), "{}", follow.body);
    app.kernel.run_pending().await.unwrap();
    // The follow, pushed at once: one notification and one conversation.
    let sent = pushes(&app, "bob");
    assert_eq!(bodies(&sent), ["cyd started following you"]);
    assert_eq!(sent[0].message.badge, Some(2));
    push_delay_over(&app).await;
    let sent = pushes(&app, "bob");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].message.badge, Some(2));
}

/// The mail job holds what the email is of, never its words: it's worded
/// when it's sent, so a message edited or deleted while the email waited
/// (a mail server that was down) goes out as it is then, or not at all.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_mail_job_holds_no_text_and_words_the_email_as_it_sends(pool: PgPool) {
    let app = app(&pool).await;
    without_quiet_times(&app).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let talk = start(&app, &ana, &[&bob], None).await;
    // Mail jobs wait, as while they're retried.
    sqlx::query(
        "CREATE FUNCTION test_hold_mail() RETURNS trigger LANGUAGE plpgsql AS $$
         BEGIN
             IF NEW.kind = 'mail.send' THEN NEW.run_at := now() + interval '1 hour'; END IF;
             RETURN NEW;
         END $$",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "CREATE TRIGGER test_hold_mail BEFORE INSERT ON jobs
         FOR EACH ROW EXECUTE FUNCTION test_hold_mail()",
    )
    .execute(&pool)
    .await
    .unwrap();
    let release = async || {
        sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'mail.send'")
            .execute(&pool)
            .await
            .unwrap();
        app.kernel.run_pending().await.unwrap();
    };
    let waiting = async || {
        sqlx::query_scalar::<_, Value>("SELECT payload FROM jobs WHERE kind = 'mail.send'")
            .fetch_all(&pool)
            .await
            .unwrap()
    };

    let secret = say(&app, &ana, &talk, "the secret text").await;
    hold_over(&app).await;
    let held = waiting().await;
    assert_eq!(held.len(), 1, "{held:?}");
    let payload = held[0].to_string();
    assert!(!payload.contains("secret"), "{payload}");
    assert!(!payload.contains("ana"), "{payload}");
    assert_eq!(held[0]["compose"]["by"], "notify");
    // Edited meanwhile: sent as it reads now.
    let edit = app
        .patch(
            &format!("/api/v1/messages/{secret}"),
            &ana.auth,
            json!({ "text": "the public text" }),
        )
        .await;
    assert_eq!(edit.status, StatusCode::OK, "{}", edit.body);
    release().await;
    let emails = inbox(&app, "bob").await;
    assert_eq!(emails.len(), 1, "{emails:?}");
    assert!(
        emails[0].body.contains("the public text") && !emails[0].body.contains("secret"),
        "{}",
        emails[0].body
    );

    // Deleted meanwhile: not sent, and not the one before it again.
    let regretted = say(&app, &ana, &talk, "said in anger").await;
    hold_over(&app).await;
    assert_eq!(waiting().await.len(), 1);
    delete_message(&app, &ana, &regretted).await;
    release().await;
    assert_eq!(inbox(&app, "bob").await.len(), 1);
    assert!(waiting().await.is_empty());

    // Read meanwhile: not sent.
    let last = say(&app, &ana, &talk, "are you there").await;
    hold_over(&app).await;
    assert_eq!(waiting().await.len(), 1);
    read(&app, &bob, &talk, &last).await;
    release().await;
    assert_eq!(inbox(&app, "bob").await.len(), 1);
    assert!(waiting().await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_push_delay_of_zero_pushes_at_once(pool: PgPool) {
    let app = app(&pool).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            MessagesSettings {
                push_delay_seconds: 0,
                push_quiet_seconds: 0,
                ..MessagesSettings::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    device(&app, &bob, "bob").await;
    let talk = start(&app, &ana, &[&bob], None).await;
    say(&app, &ana, &talk, "one").await;
    say(&app, &ana, &talk, "two").await;
    // Without a delay or a quiet time, each message is pushed as it comes.
    assert_eq!(bodies(&pushes(&app, "bob")), ["ana: one", "ana: two"]);
}

#[test]
fn timing_settings_are_bounded() {
    let defaults = MessagesSettings::default();
    assert_eq!(
        (
            defaults.push_delay_seconds,
            defaults.push_quiet_seconds,
            defaults.email_quiet_seconds
        ),
        (10, 300, 3_600)
    );
    assert!(defaults.validate().is_ok());
    let wrong = MessagesSettings {
        push_delay_seconds: 301,
        push_quiet_seconds: 86_401,
        email_quiet_seconds: 86_401,
        ..MessagesSettings::default()
    };
    let errors = wrong.validate().unwrap_err();
    let fields: Vec<&str> = errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(
        fields,
        [
            "push_delay_seconds",
            "push_quiet_seconds",
            "email_quiet_seconds"
        ]
    );
}
