//! Items behind a gate (`una_content::Gate`) whose place is a group's: what
//! every shared feature lets whom do with one, asked over HTTP and of the
//! helpers modules share (`una_social::kind`).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use futures::future::BoxFuture;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool, Postgres, QueryBuilder};
use una_content::{
    Audience, ContentMeta, Contexts, Gate, Gates, Moderation, NewGated, ViewerCtx, ViewerValues,
};
use una_core::{Error, Id, Result};
use una_identity::Viewer;
use una_kernel::AppState;
use una_notify::Note;
use una_social::kind::{self, KindSpec, StaffChange};
use una_testkit::{Auth, Member, TestApp};

const SPEC: KindSpec = KindSpec {
    kind: "note",
    noun: "note",
    plural: "notes",
    create: una_social::permissions::COMMENT,
    edit_any: una_social::permissions::MODERATE,
    delete_any: una_social::permissions::MODERATE,
    spam_kind: "comment",
    review_exempt: una_social::permissions::MODERATE,
    path: "",
};

/// Notes in rooms of groups, read by the group's members.
struct Rooms;

impl Gate for Rooms {
    fn name(&self) -> &'static str {
        "rooms"
    }

    fn push_opens(&self, query: &mut QueryBuilder<Postgres>, item: &str, viewer: ViewerValues<'_>) {
        query.push(format!(
            "EXISTS (SELECT 1 FROM test_rooms r WHERE r.id = {item}.id AND r.context_id = ANY("
        ));
        viewer.push_contexts(query);
        query.push("))");
    }

    fn context_of<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        item: Id,
    ) -> BoxFuture<'a, Result<Option<Id>>> {
        Box::pin(async move {
            let context: Option<i64> =
                sqlx::query_scalar("SELECT context_id FROM test_rooms WHERE id = $1")
                    .bind(item.get())
                    .fetch_optional(conn)
                    .await?;
            Ok(context.map(Id::from_raw))
        })
    }

    fn check_author<'a>(
        &'a self,
        state: &'a AppState,
        item: &'a ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let mut conn = state.db().ro().acquire().await?;
            let context = self.context_of(&mut conn, item.id).await?;
            drop(conn);
            let context = context.ok_or(Error::not_found("note"))?;
            state
                .ext::<Contexts>()
                .posting_audience(state, item.author_id, context, Audience::Context)
                .await?;
            Ok(())
        })
    }
}

/// A closed group with its owner, a moderator and two members, someone
/// outside it, and a note one of the members wrote in a room of it.
struct World {
    app: TestApp,
    group: Id,
    author: Member,
    member: Member,
    moderator: Member,
    outsider: Member,
    note: Id,
}

async fn world(pool: &PgPool) -> World {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_groups::GroupsModule),
        ],
    )
    .await;
    app.state().ext::<Gates>().install(Arc::new(Rooms));
    sqlx::query("CREATE TABLE test_rooms (id bigint PRIMARY KEY, context_id bigint NOT NULL)")
        .execute(pool)
        .await
        .unwrap();
    let owner = app.member("ana").await;
    let author = app.member("bob").await;
    let member = app.member("cyd").await;
    let outsider = app.member("dan").await;
    let moderator = app.member("mod").await;
    let made = app
        .post(
            "/api/v1/groups",
            &owner.auth,
            json!({ "display_name": "Makers", "visibility": "closed", "join_policy": "open" }),
        )
        .await;
    let group: Id = serde_json::from_value(made.body["id"].clone()).unwrap();
    for who in [&author, &member, &moderator] {
        let joined = app.post(&membership(group), &who.auth, json!({})).await;
        assert_eq!(joined.body["status"], "active", "{}", joined.body);
    }
    let role = format!(
        "/api/v1/groups/{group}/members/{}/role",
        moderator.profile_id
    );
    app.put(&role, &owner.auth, json!({ "role": "moderator" }))
        .await
        .assert_status(StatusCode::NO_CONTENT);

    let note = app.state().new_id().unwrap();
    let mut conn = pool.acquire().await.unwrap();
    let new = NewGated {
        kind: "note",
        author_id: author.profile_id,
        gate: "rooms",
        moderation: Moderation::Approved,
    };
    una_content::insert_gated(&mut conn, note, &new)
        .await
        .unwrap();
    sqlx::query("INSERT INTO test_rooms (id, context_id) VALUES ($1, $2)")
        .bind(note.get())
        .bind(group.get())
        .execute(&mut *conn)
        .await
        .unwrap();
    World {
        app,
        group,
        author,
        member,
        moderator,
        outsider,
        note,
    }
}

fn membership(group: Id) -> String {
    format!("/api/v1/groups/{group}/membership")
}

impl World {
    fn on(&self, what: &str) -> String {
        format!("/api/v1/content/{}/{what}", self.note)
    }

    async fn leave(&self, who: &Member) {
        self.app
            .delete(&membership(self.group), &who.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
        self.app.sync().await;
    }

    async fn reacts(&self, who: &Auth) -> StatusCode {
        let like = json!({ "kind": "like" });
        self.app.put(&self.on("reaction"), who, like).await.status
    }

    /// The member as the shared helpers take them.
    async fn viewer(&self, who: &Member) -> (Viewer, ViewerCtx) {
        let state = self.app.state();
        let session: i64 = sqlx::query_scalar("SELECT id FROM sessions WHERE account_id = $1")
            .bind(who.account_id.get())
            .fetch_one(state.db().rw())
            .await
            .unwrap();
        let viewer = una_identity::viewer_for_session(state, Id::from_raw(session))
            .await
            .unwrap()
            .unwrap();
        let (_, ctx) = kind::viewer_ctx(state, &viewer).await.unwrap();
        (viewer, ctx)
    }

    async fn item(&self) -> ContentMeta {
        let mut conn = self.app.state().db().rw().acquire().await.unwrap();
        una_content::load(&mut conn, self.note)
            .await
            .unwrap()
            .unwrap()
    }

    async fn may_edit(&self, who: &Member) -> Result<()> {
        let (viewer, ctx) = self.viewer(who).await;
        let item = self.item().await;
        kind::require_edit(self.app.state(), &viewer, &ctx, &SPEC, &item).await
    }

    async fn may_delete(&self, who: &Member) -> Result<()> {
        let (viewer, ctx) = self.viewer(who).await;
        let item = self.item().await;
        kind::require_delete(self.app.state(), &viewer, &ctx, &SPEC, &item).await
    }
}

/// Reading, reacting and saving are for whom the gate opens to, and end with
/// their membership.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn whoever_the_gate_opens_to_takes_part(pool: PgPool) {
    let w = world(&pool).await;
    let app = &w.app;
    for who in [&w.author, &w.member, &w.moderator] {
        assert_eq!(w.reacts(&who.auth).await, StatusCode::NO_CONTENT);
        app.put(&w.on("favorite"), &who.auth, json!({}))
            .await
            .assert_status(StatusCode::NO_CONTENT);
        let reactions = app.get(&w.on("reactions"), &who.auth).await;
        assert_eq!(reactions.status, StatusCode::OK, "{}", reactions.body);
    }
    assert_eq!(w.reacts(&w.outsider.auth).await, StatusCode::NOT_FOUND);
    for auth in [&w.outsider.auth, &Auth::None] {
        for what in ["reactions", "social", "comments"] {
            let reply = app.get(&w.on(what), auth).await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{what}");
        }
    }

    // A saved note isn't in the list of what was saved, nor its author's.
    for who in [&w.author, &w.member] {
        let saved = app.get("/api/v1/me/favorites", &who.auth).await;
        assert_eq!(saved.body["items"], json!([]));
    }
    // It has no comments: what answers it is its module's to keep.
    let comment = app
        .post(&w.on("comments"), &w.member.auth, json!({ "body": "hi" }))
        .await;
    assert_eq!(comment.code(), Some("comments_closed"));

    w.leave(&w.member).await;
    assert_eq!(w.reacts(&w.member.auth).await, StatusCode::NOT_FOUND);
    let reactions = app.get(&w.on("reactions"), &w.member.auth).await;
    assert_eq!(reactions.status, StatusCode::NOT_FOUND);
}

/// A note is reported by those who read it, after blocking its author too,
/// and by nobody else. The report opens it to the site's moderators.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_note_is_reported_where_it_is_read(pool: PgPool) {
    let w = world(&pool).await;
    let app = &w.app;
    let boss = app.member("boss").await;
    app.grant(&boss, "moderator").await;
    let spam = json!({ "reason": "spam" });
    let read = w.on("reactions");
    assert_eq!(
        app.get(&read, &boss.auth).await.status,
        StatusCode::NOT_FOUND
    );

    let block = format!("/api/v1/profiles/{}/block", w.author.profile_id);
    for who in [&w.member, &w.outsider] {
        let blocked = app.post(&block, &who.auth, json!({})).await;
        assert!(blocked.status.is_success(), "{}", blocked.body);
    }
    assert_eq!(w.reacts(&w.member.auth).await, StatusCode::NOT_FOUND);
    app.post(&w.on("report"), &w.outsider.auth, spam.clone())
        .await
        .assert_status(StatusCode::NOT_FOUND);
    app.post(&w.on("report"), &w.member.auth, spam)
        .await
        .assert_status(StatusCode::ACCEPTED);
    assert_eq!(app.get(&read, &boss.auth).await.status, StatusCode::OK);
    let audited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action = 'report.read'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(audited, 1, "the read is recorded");

    // Nobody would see it featured.
    let featured = app.put(&w.on("featured"), &boss.auth, json!({})).await;
    assert_eq!(featured.status, StatusCode::NOT_FOUND);
}

/// Its author edits it while they may still write there, and it is deleted
/// by them and by the group's moderators.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rights_follow_the_group_the_gate_names(pool: PgPool) {
    let w = world(&pool).await;
    let state = w.app.state();
    w.may_edit(&w.author).await.unwrap();
    for who in [&w.member, &w.moderator, &w.outsider] {
        assert!(w.may_edit(who).await.is_err(), "not theirs to edit");
    }
    w.may_delete(&w.author).await.unwrap();
    w.may_delete(&w.moderator).await.unwrap();
    for who in [&w.member, &w.outsider] {
        assert!(w.may_delete(who).await.is_err(), "not theirs to delete");
    }

    // The record says it was the group's moderator, and of which group.
    let (viewer, ctx) = w.viewer(&w.moderator).await;
    let item = w.item().await;
    let mut tx = pool.begin().await.unwrap();
    let change = StaffChange::Delete;
    kind::audit_staff_change_in(&mut tx, state, &viewer, None, &ctx, &item, change)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let details: Value =
        sqlx::query_scalar("SELECT details FROM admin_audit WHERE action = 'moderation.delete'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(details["by"], "group_moderator");
    assert_eq!(details["context"], json!(w.group));

    w.leave(&w.author).await;
    let refused = w.may_edit(&w.author).await;
    assert!(refused.is_err(), "they left the group");
    w.may_delete(&w.author).await.unwrap();
}

/// A notification about it reaches those who may read it, and says what it
/// is about to them alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_its_readers_hear_of_it(pool: PgPool) {
    let w = world(&pool).await;
    let state = w.app.state();
    let note = |to: &Member| Note {
        object_id: Some(w.note),
        ..Note::new(
            to.profile_id,
            "social.mentioned",
            w.author.profile_id,
            format!("mention:{}", w.note),
        )
    };
    let notes = vec![note(&w.member), note(&w.outsider)];
    una_notify::deliver_all(state, state.new_id().unwrap(), notes)
        .await
        .unwrap();
    let heard = async |who: &Member| -> Value {
        w.app.kernel.run_pending().await.unwrap();
        let list = w.app.get("/api/v1/notifications", &who.auth).await;
        list.body["items"].clone()
    };
    let told = heard(&w.member).await;
    assert_eq!(told[0]["kind"], "social.mentioned", "{told}");
    assert_eq!(told[0]["item"]["id"], json!(w.note), "{told}");
    let told = heard(&w.outsider).await;
    assert!(
        !told.to_string().contains(&w.note.to_string()),
        "the outsider isn't told: {told}"
    );

    w.leave(&w.member).await;
    let told = heard(&w.member).await;
    let still = told
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["kind"] == "social.mentioned");
    assert!(
        still.is_none_or(|n| n["item"].is_null()),
        "nothing more is said of it once they left: {told}"
    );
}
