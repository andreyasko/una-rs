//! What a standing notification says is decided with nothing locked, so an
//! event may join it meanwhile: it is then decided on again, and what goes
//! out is what it says with that event.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::json;
use sqlx::PgPool;
use una_core::Id;
use una_kernel::{AppState, Channel, Manifest, Module, NoData, NotificationSpec, Registrar};
use una_notify::Note;
use una_notify::outgoing::{Describer, Describers, Said, Waiting, Wording};
use una_notify::push::Pusher;
use una_testkit::{Member, TestApp};

const RINGING: &str = "bells.ringing";

/// Who rings, once, while the describer is first asked; and how many events
/// it was asked about each time.
#[derive(Default)]
struct Bell {
    rings: Mutex<Option<Id>>,
    asked: Mutex<Vec<i32>>,
}

struct Bells(Arc<Bell>);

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
            NotificationSpec::new::<NoData>(RINGING, "A bell rings.")
                .channel(Channel::InApp, None)
                .email(true)
                .push(true),
        );
        let bell = self.0.clone();
        r.install(move |state: AppState| async move {
            state.ext::<Describers>().install(bell);
            Ok(())
        });
        r.translations(
            "en",
            r#"{
                "bells.notification.ringing.label": "A bell rings",
                "bells.notification.ringing.email.subject": "{actor} rang",
                "bells.notification.ringing.email.body": "{actor} rang on {site}: {link}",
                "bells.notification.ringing.push.title": "A bell",
                "bells.notification.ringing.push.body": "{actor} rang"
            }"#,
        );
    }
}

fn ring(to: Id, by: Id) -> Note {
    Note::new(to, RINGING, by, RINGING.into())
}

impl Describer for Bell {
    fn kind(&self) -> &'static str {
        RINGING
    }

    fn describe<'a>(
        &'a self,
        state: &'a AppState,
        recipient: Id,
        rows: &'a [Waiting],
        _locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Said>>> {
        Box::pin(async move {
            let by = self.rings.lock().unwrap().take();
            if let Some(by) = by {
                una_notify::deliver(state, state.new_id()?, ring(recipient, by)).await?;
            }
            Ok(rows
                .iter()
                .map(|row| {
                    self.asked.lock().unwrap().push(row.actors);
                    Said::Send(Wording {
                        path: "/bells".into(),
                        mark: Some(row.actors.into()),
                        ..Wording::default()
                    })
                })
                .collect())
        })
    }
}

/// Rings `ana`'s bell, and has `cyd` ring it too while the first is decided
/// on.
async fn rung(pool: &PgPool) -> (TestApp, Arc<Bell>, Member) {
    let bell = Arc::new(Bell::default());
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(Bells(bell.clone())),
        ],
    )
    .await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let device = json!({ "provider": "fcm", "token": "fcm-token:ana" });
    let device = app.post("/api/v1/me/push-devices", &ana.auth, device).await;
    assert_eq!(device.status, StatusCode::OK, "{}", device.body);
    app.kernel.run_pending().await.unwrap();
    let event = app.state().new_id().unwrap();
    una_notify::deliver(app.state(), event, ring(ana.profile_id, bob.profile_id))
        .await
        .unwrap();
    *bell.rings.lock().unwrap() = Some(cyd.profile_id);
    (app, bell, ana)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_email_says_what_came_while_it_was_decided(pool: PgPool) {
    let (app, bell, _) = rung(&pool).await;
    sqlx::query("DELETE FROM jobs WHERE kind LIKE 'notify.push%'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    assert_eq!(bell.asked.lock().unwrap()[..2], [1, 2]);
    let sent: Vec<String> = app
        .emails()
        .await
        .into_iter()
        .map(|e| e.subject)
        .filter(|subject| subject.contains("rang"))
        .collect();
    assert_eq!(sent, ["cyd and one other rang"]);
    let marked: (Option<i32>, Option<i64>) =
        sqlx::query_as("SELECT emailed_actors, emailed_mark FROM notifications WHERE kind = $1")
            .bind(RINGING)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(marked, (Some(2), Some(2)));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_push_says_what_came_while_it_was_decided(pool: PgPool) {
    let (app, bell, _) = rung(&pool).await;
    app.kernel.run_pending().await.unwrap();
    assert_eq!(bell.asked.lock().unwrap()[..2], [1, 2]);
    let pushes = app.state().ext::<Pusher>().captured();
    assert_eq!(pushes.len(), 1, "{pushes:?}");
    let mark: Option<i64> =
        sqlx::query_scalar("SELECT pushed_mark FROM notifications WHERE kind = $1")
            .bind(RINGING)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(mark, Some(2));
}
