//! What a kind's module is told when a moderator deletes or rejects one of
//! its items, through a report or in the queue
//! (`una_social::ModerationHooks`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use una_content::{Audience, ContentMeta, ContentState, Moderation, NewContent};
use una_core::{Error, Id, Result};
use una_kernel::AppState;
use una_social::{ModerationHooks, ModerationRegistry};
use una_testkit::{Member, TestApp};

/// Keeps what it's told, with the row as the transaction sees it then.
#[derive(Default)]
struct Told(Mutex<Vec<(&'static str, Id, ContentState, Moderation)>>);

impl Told {
    async fn keep(&self, what: &'static str, conn: &mut PgConnection, item: Id) -> Result<()> {
        let now = una_content::load(conn, item)
            .await?
            .ok_or(Error::not_found("content"))?;
        self.0
            .lock()
            .unwrap()
            .push((what, item, now.state, now.moderation));
        Ok(())
    }
}

impl ModerationHooks for Told {
    fn approved<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn deleted<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.keep("deleted", conn, item.id))
    }

    fn rejected<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.keep("rejected", conn, item.id))
    }
}

async fn item(app: &TestApp, author: &Member, kind: &'static str) -> Id {
    let id = app.state().new_id().unwrap();
    let mut conn = app.state().db().rw().acquire().await.unwrap();
    let new = NewContent {
        kind,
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

/// Reports `item` as `reporter`, and resolves it with `action` as `by`.
async fn resolve(
    app: &TestApp,
    reporter: &Member,
    item: Id,
    by: &Member,
    action: &str,
) -> StatusCode {
    app.post(
        &format!("/api/v1/content/{item}/report"),
        &reporter.auth,
        json!({ "reason": "spam" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
    let report: i64 = sqlx::query_scalar("SELECT id FROM reports WHERE target_id = $1")
        .bind(item.get())
        .fetch_one(app.state().db().rw())
        .await
        .unwrap();
    app.post(
        &format!("/api/v1/moderation/reports/{report}/resolve"),
        &by.auth,
        json!({ "action": action }),
    )
    .await
    .status
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_kind_hears_what_moderators_do_to_its_items(pool: PgPool) {
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
        ],
    )
    .await;
    let told = Arc::new(Told::default());
    app.state()
        .ext::<ModerationRegistry>()
        .install("note", told.clone());
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;

    // Dismissing changes nothing, and neither does someone who may not.
    let kept = item(&app, &ana, "note").await;
    let dismissed = resolve(&app, &bob, kept, &mod_, "dismiss").await;
    assert_eq!(dismissed, StatusCode::NO_CONTENT);
    let refused = item(&app, &ana, "note").await;
    let denied = resolve(&app, &bob, refused, &bob, "delete").await;
    assert_eq!(denied, StatusCode::FORBIDDEN);
    assert_eq!(*told.0.lock().unwrap(), []);

    let deleted = item(&app, &ana, "note").await;
    let rejected = item(&app, &ana, "note").await;
    for (id, action) in [(deleted, "delete"), (rejected, "reject")] {
        let done = resolve(&app, &bob, id, &mod_, action).await;
        assert_eq!(done, StatusCode::NO_CONTENT);
    }
    let expected = [
        (
            "deleted",
            deleted,
            ContentState::Deleted,
            Moderation::Approved,
        ),
        (
            "rejected",
            rejected,
            ContentState::Published,
            Moderation::Rejected,
        ),
    ];
    assert_eq!(*told.0.lock().unwrap(), expected);

    // One that waits is rejected in the queue, once.
    told.0.lock().unwrap().clear();
    let waiting = item(&app, &ana, "note").await;
    sqlx::query("UPDATE content SET moderation = 'pending' WHERE id = $1")
        .bind(waiting.get())
        .execute(&pool)
        .await
        .unwrap();
    let decide = format!("/api/v1/moderation/content/{waiting}");
    let reject = json!({ "decision": "reject" });
    app.post(&decide, &bob.auth, reject.clone())
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    app.post(&decide, &mod_.auth, reject.clone())
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.post(&decide, &mod_.auth, reject)
        .await
        .assert_problem(StatusCode::CONFLICT, "not_pending");
    assert_eq!(
        *told.0.lock().unwrap(),
        [(
            "rejected",
            waiting,
            ContentState::Published,
            Moderation::Rejected
        )]
    );

    // A kind that installs none is changed all the same.
    let other = item(&app, &ana, "sketch").await;
    let done = resolve(&app, &bob, other, &mod_, "delete").await;
    assert_eq!(done, StatusCode::NO_CONTENT);
    let mut conn = pool.acquire().await.unwrap();
    let other = una_content::load(&mut conn, other).await.unwrap().unwrap();
    assert_eq!(other.state, ContentState::Deleted);
}
