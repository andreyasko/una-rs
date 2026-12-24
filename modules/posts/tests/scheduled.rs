//! A scheduled post is published only if its author could still publish it
//! when its time comes. Otherwise it goes back to their drafts.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_content::{Administers, Audience, ContextProvider, Contexts, ItemPublished, Membership};
use una_core::{Error, Id, Result};
use una_kernel::AppState;
use una_testkit::{Member, TestApp};

/// What a group says of someone who would post in it.
#[derive(Clone, Copy)]
enum Says {
    NotAMember,
    AdminsOnly,
    NoSuchGroup,
    /// The check itself fails, as with the database away.
    Nothing,
}

/// Groups that let anyone post but those named, and keep what they're
/// asked. The groups module's own can't be used here: it tests with posts.
#[derive(Default)]
struct Groups {
    says: Mutex<HashMap<Id, Says>>,
    asked: Mutex<Vec<(Id, Id)>>,
    /// Run when next asked: a change made while the job checks.
    meanwhile: Mutex<Option<&'static str>>,
}

impl Groups {
    fn say(&self, author: &Member, says: Says) {
        self.says.lock().unwrap().insert(author.profile_id, says);
    }

    fn asked(&self) -> Vec<(Id, Id)> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

impl ContextProvider for Groups {
    fn memberships<'a>(
        &'a self,
        _state: &'a AppState,
        _profile: Id,
    ) -> BoxFuture<'a, Result<Vec<Membership>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn posting_audience<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
        requested: Audience,
    ) -> BoxFuture<'a, Result<Audience>> {
        Box::pin(async move {
            self.asked.lock().unwrap().push((profile, context));
            let meanwhile = self.meanwhile.lock().unwrap().take();
            if let Some(change) = meanwhile {
                sqlx::query(change).execute(state.db().rw()).await?;
            }
            let says = self.says.lock().unwrap().get(&profile).copied();
            match says {
                None => Ok(requested),
                Some(Says::NotAMember) => Err(Error::forbidden("not_a_member")),
                Some(Says::AdminsOnly) => Err(Error::forbidden("admins_only")),
                Some(Says::NoSuchGroup) => Err(Error::not_found("group")),
                Some(Says::Nothing) => Err(anyhow::anyhow!("connection reset").into()),
            }
        })
    }

    fn moderates<'a>(
        &'a self,
        _state: &'a AppState,
        _profile: Id,
        _context: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(false) })
    }

    fn administers<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut sqlx::PgConnection,
        _viewer: &'a una_identity::Viewer,
        _context: Id,
    ) -> BoxFuture<'a, Result<Administers>> {
        Box::pin(async { Err(Error::forbidden("not_an_admin")) })
    }

    fn members<'a>(
        &'a self,
        _state: &'a AppState,
        _context: Id,
        _after: Id,
        _limit: i64,
    ) -> BoxFuture<'a, Result<Vec<Id>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn member_count<'a>(
        &'a self,
        _state: &'a AppState,
        _context: Id,
    ) -> BoxFuture<'a, Result<i64>> {
        Box::pin(async { Ok(0) })
    }
}

async fn app(pool: &PgPool) -> (TestApp, Arc<Groups>) {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_posts::PostsModule),
        ],
    )
    .await;
    let groups = Arc::new(Groups::default());
    app.state().ext::<Contexts>().install(groups.clone());
    (app, groups)
}

/// Schedules a post by `author`, in `group` when there is one.
async fn schedule(app: &TestApp, author: &Member, group: Option<&Member>) -> Id {
    use una_core::Clock;
    let at = (app.clock.now() + chrono::Duration::hours(1)).to_rfc3339();
    let body = json!({
        "title": "Later", "body_html": "<p>Kept text</p>", "status": "scheduled", "publish_at": at,
        "audience": "public", "context_id": group.map(|g| g.profile_id),
    });
    let reply = app.post("/api/v1/posts", &author.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

/// Lets every scheduled post's time come, and the minute's job run.
async fn time_comes(app: &TestApp, pool: &PgPool) {
    sqlx::query(
        "UPDATE content SET publish_at = now() - interval '1 minute' WHERE state = 'scheduled'",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload)
         SELECT coalesce(max(id), 0) + 1, 'posts.publish_due', 'null' FROM jobs",
    )
    .execute(pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
}

/// The post's state, and whether it still has a time to be published at.
async fn state_of(pool: &PgPool, id: Id) -> (String, bool) {
    sqlx::query_as("SELECT state::text, publish_at IS NOT NULL FROM content WHERE id = $1")
        .bind(id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

fn draft() -> (String, bool) {
    ("draft".to_owned(), false)
}

fn published() -> (String, bool) {
    ("published".to_owned(), true)
}

/// The posts announced, in the order they were written.
async fn announced(app: &TestApp) -> Vec<Id> {
    let events = app.published::<ItemPublished>().await;
    let mut ids: Vec<Id> = events.iter().map(|e| e.item_id).collect();
    ids.sort_unstable();
    ids
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_that_no_longer_takes_the_author_gets_no_scheduled_post(pool: PgPool) {
    let (app, groups) = app(&pool).await;
    let (club, ana, bob, cyd, dan, eve) = (
        app.member("club").await,
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("dan").await,
        app.member("eve").await,
    );
    let mut posts = Vec::new();
    for author in [&ana, &bob, &cyd, &dan] {
        posts.push(schedule(&app, author, Some(&club)).await);
    }
    // Being out of a group stops nothing outside it.
    let own = schedule(&app, &bob, None).await;
    groups.say(&bob, Says::NotAMember);
    groups.say(&cyd, Says::AdminsOnly);
    groups.say(&dan, Says::NoSuchGroup);
    time_comes(&app, &pool).await;

    assert_eq!(state_of(&pool, posts[0]).await, published());
    assert_eq!(state_of(&pool, own).await, published());
    for refused in &posts[1..] {
        assert_eq!(state_of(&pool, *refused).await, draft());
    }
    assert_eq!(announced(&app).await, [posts[0], own]);

    // Bob keeps the text among his drafts, and nobody else sees it.
    let uri = format!("/api/v1/posts/{}", posts[1]);
    let drafts = app.get("/api/v1/me/posts", &bob.auth).await;
    drafts.assert_page_len(1);
    assert_eq!(drafts.body["items"][0]["id"], posts[1].to_string());
    let kept = app.get(&uri, &bob.auth).await;
    kept.assert_ok();
    assert_eq!(kept.body["body_html"], "<p>Kept text</p>");
    assert_eq!(
        (&kept.body["state"], &kept.body["publish_at"]),
        (&json!("draft"), &Value::Null)
    );
    app.get(&uri, &eve.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);

    // The API refuses him as the job did, until the group takes him again.
    let publish = json!({ "status": "published" });
    app.patch(&uri, &bob.auth, publish.clone())
        .await
        .assert_problem(StatusCode::FORBIDDEN, "not_a_member");
    groups.says.lock().unwrap().remove(&bob.profile_id);
    let again = app.patch(&uri, &bob.auth, publish).await;
    again.assert_ok();
    assert_eq!(again.body["state"], "published");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_author_no_longer_active_publishes_nothing(pool: PgPool) {
    let (app, _) = app(&pool).await;
    let mut posts = Vec::new();
    let mut authors = Vec::new();
    for name in ["ana", "bob", "cyd", "dan", "eve"] {
        let author = app.member(name).await;
        posts.push(schedule(&app, &author, None).await);
        authors.push(author);
    }
    let [_, suspended, locked, pending, gone] = &authors[..] else {
        unreachable!()
    };
    for (what, status, id) in [
        ("profiles", "suspended", suspended.profile_id),
        ("accounts", "suspended", locked.account_id),
        ("profiles", "pending", pending.profile_id),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE {what} SET status = '{status}' WHERE id = $1"
        )))
        .bind(id.get())
        .execute(&pool)
        .await
        .unwrap();
    }
    app.post(
        "/api/v1/me/delete",
        &gone.auth,
        json!({ "current_password": "a long passphrase" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    time_comes(&app, &pool).await;

    assert_eq!(state_of(&pool, posts[0]).await, published());
    for refused in &posts[1..] {
        assert_eq!(state_of(&pool, *refused).await, draft());
    }
    assert_eq!(announced(&app).await, [posts[0]]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_check_that_fails_changes_nothing_and_is_tried_again(pool: PgPool) {
    let (app, groups) = app(&pool).await;
    let (club, ana, bob) = (
        app.member("club").await,
        app.member("ana").await,
        app.member("bob").await,
    );
    let own = schedule(&app, &ana, None).await;
    let posts = [
        schedule(&app, &ana, Some(&club)).await,
        schedule(&app, &bob, Some(&club)).await,
    ];
    groups.say(&ana, Says::NotAMember);
    groups.say(&bob, Says::Nothing);
    time_comes(&app, &pool).await;
    for id in [own, posts[0], posts[1]] {
        assert_eq!(state_of(&pool, id).await, ("scheduled".to_owned(), true));
    }
    assert_eq!(announced(&app).await, []);

    groups.says.lock().unwrap().remove(&bob.profile_id);
    let retried = sqlx::query(
        "UPDATE jobs SET run_at = now() WHERE kind = 'posts.publish_due' AND status = 'queued'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(retried.rows_affected(), 1, "the job waits for another try");
    app.kernel.run_pending().await.unwrap();
    assert_eq!(state_of(&pool, own).await, published());
    assert_eq!(state_of(&pool, posts[0]).await, draft());
    assert_eq!(state_of(&pool, posts[1]).await, published());
}

/// The checks hold no lock, so the author may change the post meanwhile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_post_changed_during_the_checks_stays_as_its_author_left_it(pool: PgPool) {
    let (app, groups) = app(&pool).await;
    let (club, ana, bob) = (
        app.member("club").await,
        app.member("ana").await,
        app.member("bob").await,
    );
    groups.say(&bob, Says::NotAMember);
    let later =
        "UPDATE content SET publish_at = now() + interval '1 day' WHERE state = 'scheduled'";
    let deleted = "UPDATE content SET state = 'deleted' WHERE state = 'scheduled'";
    for author in [&ana, &bob] {
        for (change, state) in [(later, "scheduled"), (deleted, "deleted")] {
            groups.says.lock().unwrap().remove(&bob.profile_id);
            let id = schedule(&app, author, Some(&club)).await;
            groups.say(&bob, Says::NotAMember);
            *groups.meanwhile.lock().unwrap() = Some(change);
            time_comes(&app, &pool).await;
            assert_eq!(state_of(&pool, id).await, (state.to_owned(), true));
            sqlx::query("DELETE FROM content")
                .execute(&pool)
                .await
                .unwrap();
        }
    }
    assert_eq!(announced(&app).await, []);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn more_posts_due_cost_no_more_statements(pool: PgPool) {
    let (app, groups) = app(&pool).await;
    let (club, ana, bob) = (
        app.member("club").await,
        app.member("ana").await,
        app.member("bob").await,
    );
    let mut costs = Vec::new();
    for n in [1, 4] {
        for _ in 0..n {
            for author in [&ana, &bob] {
                schedule(&app, author, None).await;
                schedule(&app, author, Some(&club)).await;
            }
        }
        groups.asked();
        let (_, statements) = app.statements(|| time_comes(&app, &pool)).await;
        let about_posts: i64 = statements
            .iter()
            .filter(|(sql, _)| sql.contains("publish_at") && !sql.contains("interval"))
            .map(|(_, calls)| calls)
            .sum();
        costs.push((about_posts, groups.asked().len()));
    }
    // Each author is asked about once per group; the job's second delivery
    // finds nothing due.
    assert_eq!(costs[0], costs[1]);
    assert_eq!(costs[0].1, 2);
}
