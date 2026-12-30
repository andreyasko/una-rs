//! An event delivered to many costs what it costs to deliver to one, and
//! delivered again (its job failed part of the way, or its worker stopped)
//! passes over the recipients it reached already in one query, and still
//! reaches the others.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::json;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_kernel::{AppState, Channel, Manifest, Module, NoData, NotificationSpec, Registrar};
use una_notify::Note;
use una_notify::outgoing::{Describer, Describers, Said, Waiting};
use una_testkit::{Member, TestApp, blocked, racing};

const MENTIONED: &str = "social.mentioned";
const WAITING: &str = "bells.waiting";

/// A module with a standing kind.
struct Bells;

impl Module for Bells {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "bells",
            version: "0.0.0",
            core: false,
            depends_on: &["notify"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<Describers>();
        r.notification(
            NotificationSpec::new::<NoData>(WAITING, "A bell waits.")
                .channel(Channel::InApp, None)
                .email(true),
        );
        r.install(|state: AppState| async move {
            state.ext::<Describers>().install(Arc::new(Bell));
            Ok(())
        });
        r.translations(
            "en",
            r#"{
                "bells.notification.waiting.label": "A bell waits",
                "bells.notification.waiting.email.subject": "{actor} rang",
                "bells.notification.waiting.email.body": "{actor} rang on {site}: {link}"
            }"#,
        );
    }
}

struct Bell;

impl Describer for Bell {
    fn kind(&self) -> &'static str {
        WAITING
    }

    fn describe<'a>(
        &'a self,
        _state: &'a AppState,
        _recipient: Id,
        rows: &'a [Waiting],
        _locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Said>>> {
        Box::pin(async { Ok(rows.iter().map(|_| Said::Wait).collect()) })
    }
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(Bells),
        ],
    )
    .await
}

/// A public item of `author`'s, which each notification is about.
async fn item(app: &TestApp, author: &Member) -> Id {
    item_for(app, author, Audience::Public).await
}

async fn item_for(app: &TestApp, author: &Member, audience: Audience) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience,
        state: ContentState::Published,
        moderation: Moderation::Approved,
        publish_at: None,
        comments_enabled: true,
    };
    una_content::insert(&mut conn, id, &new).await.unwrap();
    id
}

fn mention(to: &Member, by: &Member, item: Id) -> Note {
    Note {
        object_id: Some(item),
        ..Note::new(
            to.profile_id,
            MENTIONED,
            by.profile_id,
            format!("{MENTIONED}:{item}"),
        )
    }
}

/// How many events `to`'s notification of `kind` stands for; none without one.
async fn told(pool: &PgPool, to: &Member, kind: &str) -> Option<i32> {
    sqlx::query_scalar("SELECT actors FROM notifications WHERE recipient_id = $1 AND kind = $2")
        .bind(to.profile_id.get())
        .bind(kind)
        .fetch_optional(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_repeat_costs_one_query_however_many_it_reached(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let post = item(&app, &author).await;
    let mut fans = Vec::new();
    for name in ["ana", "bob", "cyd"] {
        fans.push(app.member(name).await);
    }
    for reached in [1, 3] {
        let event = app.state().new_id().unwrap();
        let notes = || -> Vec<Note> {
            fans[..reached]
                .iter()
                .map(|fan| mention(fan, &author, post))
                .collect()
        };
        una_notify::deliver_all(app.state(), event, notes())
            .await
            .unwrap();
        let (again, statements) = app
            .statements(|| una_notify::deliver_all(app.state(), event, notes()))
            .await;
        again.unwrap();
        let queries: i64 = statements.iter().map(|(_, calls)| calls).sum();
        assert_eq!(queries, 1, "{reached} reached: {statements:#?}");
    }
    assert_eq!(told(&pool, &fans[0], MENTIONED).await, Some(2));
    assert_eq!(told(&pool, &fans[2], MENTIONED).await, Some(1));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_repeat_still_reaches_those_it_had_not(pool: PgPool) {
    let app = app(&pool).await;
    let (author, ana, bob) = (
        app.member("author").await,
        app.member("ana").await,
        app.member("bob").await,
    );
    let post = item(&app, &author).await;
    let event = app.state().new_id().unwrap();
    una_notify::deliver(app.state(), event, mention(&ana, &author, post))
        .await
        .unwrap();
    let everyone = vec![mention(&ana, &author, post), mention(&bob, &author, post)];
    una_notify::deliver_all(app.state(), event, everyone)
        .await
        .unwrap();
    assert_eq!(told(&pool, &ana, MENTIONED).await, Some(1));
    assert_eq!(told(&pool, &bob, MENTIONED).await, Some(1));
}

/// A standing kind keeps no delivery record, so another kind's record for
/// the same event says nothing about it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_standing_kind_isnt_passed_over(pool: PgPool) {
    let app = app(&pool).await;
    let (author, ana) = (app.member("author").await, app.member("ana").await);
    let post = item(&app, &author).await;
    let event = app.state().new_id().unwrap();
    una_notify::deliver(app.state(), event, mention(&ana, &author, post))
        .await
        .unwrap();
    for _ in 0..2 {
        let standing = Note::new(ana.profile_id, WAITING, author.profile_id, WAITING.into());
        una_notify::deliver_all(
            app.state(),
            event,
            vec![mention(&ana, &author, post), standing],
        )
        .await
        .unwrap();
        assert_eq!(told(&pool, &ana, WAITING).await, Some(1));
        assert_eq!(told(&pool, &ana, MENTIONED).await, Some(1));
    }
}

/// What the recipients may see is read together, and what they're told is
/// written together. (An email is still held for each by itself, so they
/// take none here.)
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_fan_out_costs_the_same_however_many_it_reaches(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let post = item(&app, &author).await;
    let mut fans = Vec::new();
    for name in ["ana", "bob", "cyd"] {
        fans.push(app.member(name).await);
    }
    sqlx::query(
        "INSERT INTO notification_prefs (profile_id, kind, channel, enabled)
         SELECT id, $1, 'email', false FROM profiles",
    )
    .bind(MENTIONED)
    .execute(&pool)
    .await
    .unwrap();
    let mut cost = Vec::new();
    for reached in [1, 3] {
        let event = app.state().new_id().unwrap();
        let notes = fans[..reached]
            .iter()
            .map(|fan| mention(fan, &author, post))
            .collect();
        let (told, statements) = app
            .statements(|| una_notify::deliver_all(app.state(), event, notes))
            .await;
        told.unwrap();
        cost.push(statements);
    }
    let count = |i: usize| -> i64 { cost[i].iter().map(|(_, calls)| calls).sum() };
    assert_eq!(count(0), count(1), "{cost:#?}");
    // Both notifications of the first, and one of each of the others.
    let actors: Vec<i32> =
        sqlx::query_scalar("SELECT actors FROM notifications ORDER BY recipient_id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(actors, [2, 1, 1]);
}

/// Their emails are held together too, whether none is held yet or all are.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn holding_a_fan_outs_emails_costs_the_same_however_many(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let mut fans = Vec::new();
    for name in ["ana", "bob", "cyd", "dan"] {
        fans.push(app.member(name).await);
    }
    let mut cost = Vec::new();
    for reached in [&fans[..1], &fans[1..], &fans[..1], &fans[1..]] {
        let post = item(&app, &author).await;
        let event = app.state().new_id().unwrap();
        let notes = reached
            .iter()
            .map(|fan| mention(fan, &author, post))
            .collect();
        let (told, statements) = app
            .statements(|| una_notify::deliver_all(app.state(), event, notes))
            .await;
        told.unwrap();
        cost.push(statements);
    }
    let count = |i: usize| -> i64 { cost[i].iter().map(|(_, calls)| calls).sum() };
    assert_eq!(count(0), count(1), "{cost:#?}");
    assert_eq!(count(2), count(3), "{cost:#?}");
    assert_eq!(held(&pool).await, [1, 1, 1, 1]);
}

/// Whoever has an email waiting keeps the one, brought forward if it would
/// go later; whoever's is being sent gets another after it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_fan_out_joins_each_held_email_as_it_stands(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let tell = async |to: &[&Member]| {
        let post = item(&app, &author).await;
        let event = app.state().new_id().unwrap();
        let notes = to.iter().map(|to| mention(to, &author, post)).collect();
        una_notify::deliver_all(app.state(), event, notes)
            .await
            .unwrap();
    };
    tell(&[&ana, &bob]).await;
    let of = |who: &Member| format!("notify.email:{}", who.profile_id);
    for (who, sql) in [
        (
            &ana,
            "UPDATE jobs SET run_at = now() + interval '1 day' WHERE unique_key = $1",
        ),
        (
            &bob,
            "UPDATE jobs SET status = 'running', locked_by = 'elsewhere',
                             locked_until = now() + interval '1 hour' WHERE unique_key = $1",
        ),
    ] {
        let changed = sqlx::query(sql).bind(of(who)).execute(&pool).await.unwrap();
        assert_eq!(changed.rows_affected(), 1);
    }
    tell(&[&ana, &bob, &cyd]).await;
    assert_eq!(held(&pool).await, [1, 2, 1]);
    let far: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'notify.email' AND run_at > now() + interval '1 hour'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(far, 0);
}

/// Two members' fan-outs to the same people while the email of one of them, being
/// sent when the first looked, is done: the first has queued another's and
/// comes back for hers, which the second has queued by then.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fan_outs_that_queue_the_same_emails_dont_stop_each_other(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let (author, other) = (app.member("author").await, app.member("other").await);
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let tell = async |by: &Member, to: &[&Member]| {
        let post = item(&app, by).await;
        let event = app.state().new_id().unwrap();
        let notes = to.iter().map(|to| mention(to, by, post)).collect();
        una_notify::deliver_all(app.state(), event, notes).await
    };
    let of = |who: &Member| format!("notify.email:{}", who.profile_id);
    tell(&author, &[&ana, &cyd]).await.unwrap();
    sqlx::query(
        "UPDATE jobs SET status = 'running', locked_by = 'elsewhere',
                         locked_until = now() + interval '1 hour' WHERE unique_key = $1",
    )
    .bind(of(&ana))
    .execute(&pool)
    .await
    .unwrap();
    // The first stops at Cyd's, with Bob's queued.
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM jobs WHERE unique_key = $1 FOR UPDATE")
        .bind(of(&cyd))
        .execute(&mut *gate)
        .await
        .unwrap();
    let (all, two) = ([&ana, &bob, &cyd], [&ana, &bob]);
    let (first, second) = tokio::join!(tell(&author, &all), async {
        blocked(&mut gate, 1).await;
        sqlx::query("DELETE FROM jobs WHERE unique_key = $1")
            .bind(of(&ana))
            .execute(&pool)
            .await
            .unwrap();
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        tokio::join!(tell(&other, &two), release).0
    });
    first.unwrap();
    second.unwrap();
    assert_eq!(held(&pool).await, [1, 1, 1]);
}

/// The email jobs each recipient has, by recipient.
async fn held(pool: &PgPool) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM jobs WHERE kind = 'notify.email'
         GROUP BY payload ->> 'profile' ORDER BY (payload ->> 'profile')::bigint",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Of several notes to one recipient the first it may have is the one it
/// gets, and one that got none has no record that would hold back a later.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn of_several_notes_the_first_that_may_go_goes(pool: PgPool) {
    let app = app(&pool).await;
    let (author, other) = (app.member("author").await, app.member("other").await);
    let hidden = item_for(&app, &author, Audience::Private).await;
    let (first, second) = (item(&app, &author).await, item(&app, &author).await);
    let ana = app.member("ana").await;
    let blocker = app.member("blocker").await;
    let gone = app.member("gone").await;
    sqlx::query("INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)")
        .bind(blocker.profile_id.get())
        .bind(other.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET status = 'deleted' WHERE id = $1")
        .bind(gone.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let event = app.state().new_id().unwrap();
    let ring = |to: &Member| Note::new(to.profile_id, WAITING, author.profile_id, "bell".into());
    let site = |to: &Member| Note::from_site(to.profile_id, MENTIONED, "site".into());
    let notes = vec![
        ring(&ana),
        mention(&ana, &author, hidden),
        mention(&ana, &author, first),
        mention(&ana, &author, second),
        mention(&blocker, &other, first),
        // Told of nothing else by the same event.
        mention(&blocker, &author, first),
        ring(&blocker),
        site(&gone),
        site(&gone),
    ];
    una_notify::deliver_all(app.state(), event, notes)
        .await
        .unwrap();
    let told: Vec<(i64, String, Option<i64>, i32)> = sqlx::query_as(
        "SELECT recipient_id, kind, object_id, actors FROM notifications ORDER BY recipient_id, kind",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        told,
        [
            (ana.profile_id.get(), WAITING.to_owned(), None, 1),
            (
                ana.profile_id.get(),
                MENTIONED.to_owned(),
                Some(first.get()),
                1
            ),
            (blocker.profile_id.get(), WAITING.to_owned(), None, 1),
        ]
    );
    let recorded: Vec<i64> = sqlx::query_scalar(
        "SELECT recipient_id FROM notification_deliveries WHERE event_id = $1 ORDER BY 1",
    )
    .bind(event.get())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(recorded, [ana.profile_id.get(), blocker.profile_id.get()]);
}

/// A block that is being made is waited for, and then heeded.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_block_under_way_is_waited_for(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = item(&app, &author).await;
    let mut blocking = pool.begin().await.unwrap();
    una_graph::lock_pair(&mut blocking, bob.profile_id, author.profile_id)
        .await
        .unwrap();
    sqlx::query("INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)")
        .bind(bob.profile_id.get())
        .bind(author.profile_id.get())
        .execute(&mut *blocking)
        .await
        .unwrap();
    let event = app.state().new_id().unwrap();
    let notes = vec![mention(&ana, &author, post), mention(&bob, &author, post)];
    let mut telling = std::pin::pin!(una_notify::deliver_all(app.state(), event, notes));
    let wait = Duration::from_secs(1);
    assert!(
        tokio::time::timeout(wait, &mut telling).await.is_err(),
        "it didn't wait for the block"
    );
    blocking.commit().await.unwrap();
    telling.await.unwrap();
    let told: Vec<i64> = sqlx::query_scalar("SELECT recipient_id FROM notifications")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(told, [ana.profile_id.get()]);
}

/// An account deleted and erased while a fan-out waits for the notification
/// of somebody else in it isn't left with one nothing would take.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_erasure_waits_for_a_fan_out_that_waits(pool: PgPool) {
    let app = app(&racing(&pool)).await;
    let author = app.member("author").await;
    let (ana, leaver) = (app.member("ana").await, app.member("leaver").await);
    app.confirm(&leaver).await;
    app.kernel.run_pending().await.unwrap();
    let post = item(&app, &author).await;
    let tell = |notes| {
        let event = app.state().new_id().unwrap();
        una_notify::deliver_all(app.state(), event, notes)
    };
    tell(vec![mention(&ana, &author, post)]).await.unwrap();
    let mut held = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM notifications WHERE recipient_id = $1 FOR UPDATE")
        .bind(ana.profile_id.get())
        .execute(&mut *held)
        .await
        .unwrap();
    let both = vec![
        mention(&ana, &author, post),
        mention(&leaver, &author, post),
    ];
    let mut telling = std::pin::pin!(tell(both));
    let wait = Duration::from_secs(1);
    assert!(
        tokio::time::timeout(wait, &mut telling).await.is_err(),
        "it didn't wait for ana's"
    );
    let left = app.post("/api/v1/me/delete", &leaver.auth, json!({})).await;
    assert_eq!(left.status, StatusCode::NO_CONTENT, "{}", left.body);
    let mut erasing = std::pin::pin!(app.kernel.run_pending());
    let early = tokio::time::timeout(wait, &mut erasing).await;
    held.commit().await.unwrap();
    telling.await.unwrap();
    if early.is_err() {
        erasing.await.unwrap();
    }
    let told: Vec<i64> = sqlx::query_scalar("SELECT recipient_id FROM notifications")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(told, [ana.profile_id.get()]);
}

/// Fan-outs to the same people at once, each in an order of its own, while
/// one of them blocks the actor and another's account is deleted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn overlapping_fan_outs_dont_stop_each_other(pool: PgPool) {
    const FANS: i64 = 120;
    let app = app(&racing(&pool)).await;
    let author = app.member("author").await;
    let (blocker, leaver) = (app.member("blocker").await, app.member("leaver").await);
    app.confirm(&leaver).await;
    app.kernel.run_pending().await.unwrap();
    for sql in [
        "INSERT INTO accounts (id, email) SELECT i, i || '@example.com' FROM generate_series(1, $1) i",
        "INSERT INTO profiles (id, account_id, kind, display_name)
         SELECT i, i, 'person', 'Fan' FROM generate_series(1, $1) i",
    ] {
        sqlx::query(sql).bind(FANS).execute(&pool).await.unwrap();
    }
    let post = item(&app, &author).await;
    let tell = |turn: usize| {
        let mut to: Vec<Id> = (1..=FANS).map(Id::from_raw).collect();
        to.extend([blocker.profile_id, leaver.profile_id]);
        if turn % 2 == 1 {
            to.reverse();
        }
        to.rotate_left(turn * 7);
        let notes = to
            .into_iter()
            .map(|to| Note {
                object_id: Some(post),
                ..Note::new(
                    to,
                    MENTIONED,
                    author.profile_id,
                    format!("mentioned:{post}"),
                )
            })
            .collect();
        let event = app.state().new_id().unwrap();
        una_notify::deliver_all(app.state(), event, notes)
    };
    let block = format!("/api/v1/profiles/{}/block", author.profile_id);
    let (a, b, c, d, blocked, left) = tokio::join!(
        tell(0),
        tell(1),
        tell(2),
        tell(3),
        app.post(&block, &blocker.auth, json!({})),
        app.post("/api/v1/me/delete", &leaver.auth, json!({})),
    );
    for told in [a, b, c, d] {
        told.unwrap();
    }
    assert_eq!(blocked.status, StatusCode::NO_CONTENT, "{}", blocked.body);
    assert_eq!(left.status, StatusCode::NO_CONTENT, "{}", left.body);
    app.kernel.run_pending().await.unwrap();
    let (rows, least, most): (i64, i32, i32) = sqlx::query_as(
        "SELECT count(*), min(actors), max(actors) FROM notifications WHERE recipient_id <= $1",
    )
    .bind(FANS)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((rows, least, most), (FANS, 4, 4));
    let left: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notifications WHERE recipient_id = $1")
            .bind(leaver.profile_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(left, 0);
}
