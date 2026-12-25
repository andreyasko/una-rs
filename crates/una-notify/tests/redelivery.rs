//! An event delivered again (its job failed part of the way, or its worker
//! stopped) passes over the recipients it reached already in one query, and
//! still reaches the others.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use futures::future::BoxFuture;
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_kernel::{AppState, Channel, Manifest, Module, NoData, NotificationSpec, Registrar};
use una_notify::Note;
use una_notify::outgoing::{Describer, Describers, Said, Waiting};
use una_testkit::{Member, TestApp};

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
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind: "note",
        author_id: author.profile_id,
        anonymous: false,
        context_id: None,
        audience: Audience::Public,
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

/// What the recipients may see is read together.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_may_see_an_item_is_read_once_for_all(pool: PgPool) {
    let app = app(&pool).await;
    let author = app.member("author").await;
    let post = item(&app, &author).await;
    let mut fans = Vec::new();
    for name in ["ana", "bob", "cyd"] {
        fans.push(app.member(name).await);
    }
    let mut reads = Vec::new();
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
        // Of the recipients and of the item, not of what is written.
        let of = |q: &str| {
            q.starts_with("SELECT") && (q.contains("FROM profiles") || q.contains("content c"))
        };
        reads.push(
            statements
                .into_iter()
                .filter(|(q, _)| of(q))
                .collect::<Vec<_>>(),
        );
    }
    let count = |i: usize| -> i64 { reads[i].iter().map(|(_, calls)| calls).sum() };
    assert_eq!(count(0), count(1), "{reads:#?}");
    assert!(count(0) >= 3, "{reads:#?}");
}
