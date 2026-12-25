//! Reports of every type of subject (`una_social::reports`): items and
//! comments, people and organizations. Groups' and messages' are tested in
//! their modules.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_content::{Audience, ContentState, Moderation, NewContent};
use una_core::Id;
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
        ],
    )
    .await
}

async fn item(app: &TestApp, author: &Member, audience: Audience) -> Id {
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

async fn report(
    app: &TestApp,
    who: &Member,
    kind: &str,
    id: impl ToString,
    reason: &str,
) -> (StatusCode, Value) {
    let reply = app
        .post(
            "/api/v1/reports",
            &who.auth,
            json!({ "subject_type": kind, "subject_id": id.to_string(), "reason": reason, "note": "see this" }),
        )
        .await;
    (reply.status, reply.body)
}

fn field_code(body: &Value) -> (String, String) {
    let e = &body["errors"][0];
    (
        e["field"].as_str().unwrap_or_default().to_owned(),
        e["code"].as_str().unwrap_or_default().to_owned(),
    )
}

/// The audit rows of `action`: (target, subject profile, subject item).
async fn audited(pool: &PgPool, action: &str) -> Vec<(String, Option<i64>, Option<i64>)> {
    sqlx::query_as(
        "SELECT target, subject_profile_id, subject_item_id FROM admin_audit WHERE action = $1 ORDER BY id",
    )
    .bind(action)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn people_are_reported_by_whoever_is_shown_them(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let ana_id = ana.profile_id.to_string();
    // Ana shows her profile to her friends only, and blocks bob: her name
    // and picture still reach him, and so may his report.
    sqlx::query("UPDATE profiles SET visible_to = 'friends', about = 'Selling followers, DM me' WHERE id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let blocked = app
        .post(
            &format!("/api/v1/profiles/{}/block", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(blocked.status.is_success(), "{}", blocked.body);

    let guest = app
        .post(
            "/api/v1/reports",
            &una_testkit::Auth::None,
            json!({ "subject_type": "profile", "subject_id": ana_id, "reason": "spam" }),
        )
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "{}", guest.body);
    let (status, body) = report(&app, &bob, "profile", &ana_id, "spam").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let (status, body) = report(&app, &bob, "profile", &ana_id, "abuse").await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_reported"))
    );
    // Only the one filed counts against the quota.
    let used: i64 = sqlx::query_scalar(
        "SELECT sum(used) FROM permission_usage WHERE permission = 'social.report'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(used, 1);
    let (status, body) = report(&app, &ana, "profile", &ana_id, "spam").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        field_code(&body),
        ("subject_id".into(), "own_content".into())
    );
    let (status, body) = report(&app, &bob, "planet", &ana_id, "spam").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(field_code(&body), ("subject_type".into(), "unknown".into()));
    let (status, _) = report(&app, &bob, "profile", Id::from_raw(77), "spam").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A suspended profile is shown to nobody but staff: not reported.
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(mod_.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let (status, _) = report(&app, &bob, "profile", mod_.profile_id, "spam").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE profiles SET status = 'active' WHERE id = $1")
        .bind(mod_.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    // The queue is moderators'.
    assert_eq!(
        app.get("/api/v1/moderation/reports", &bob.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let open = app
        .get(
            "/api/v1/moderation/reports?subject_type=profile",
            &mod_.auth,
        )
        .await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    let one = &open.body["items"][0];
    assert_eq!(one["subject_type"], "profile");
    assert_eq!(one["target_id"], ana_id);
    assert_eq!(one["target_kind"], "person");
    assert_eq!(one["subject"]["kind"], "person");
    assert_eq!(one["subject"]["title"], "ana");
    assert_eq!(one["subject"]["text"], "Selling followers, DM me");
    assert_eq!(one["subject"]["author"]["id"], ana_id);
    assert_eq!(one["subject"]["path"], format!("/people/{ana_id}"));
    assert_eq!(one["subject"]["gone"], false);
    assert_eq!(one["subject"]["sealed_by"], Value::Null);
    assert_eq!(one["reporter"]["id"], bob.profile_id.to_string());
    assert_eq!(one["note"], "see this");
    assert_eq!(one["actions"], json!(["dismiss"]));
    // Her about is her friends': the moderator read it through the report.
    assert_eq!(
        audited(&pool, "report.read").await,
        vec![(ana_id.clone(), Some(ana.profile_id.get()), None)]
    );
    assert!(
        app.get(
            "/api/v1/moderation/reports?subject_type=content",
            &mod_.auth
        )
        .await
        .body["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    let id = one["id"].as_str().unwrap().to_owned();
    let resolve = format!("/api/v1/moderation/reports/{id}/resolve");
    let refused = app
        .post(&resolve, &mod_.auth, json!({ "action": "delete" }))
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        field_code(&refused.body),
        ("action".into(), "not_available".into())
    );
    assert_eq!(
        app.post(&resolve, &bob.auth, json!({ "action": "dismiss" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let done = app
        .post(&resolve, &mod_.auth, json!({ "action": "dismiss" }))
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
    assert_eq!(
        audited(&pool, "moderation.report_dismiss").await,
        vec![(ana_id.clone(), Some(ana.profile_id.get()), None)]
    );
    assert_eq!(
        app.get("/api/v1/moderation/reports", &mod_.auth).await.body["items"],
        json!([])
    );
    // Dismissed is done: a second one is a report of its own.
    assert_eq!(
        app.post(&resolve, &mod_.auth, json!({ "action": "dismiss" }))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn comments_are_reported_and_shown_with_their_item(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana, Audience::Followers).await;
    for who in [&bob, &cyd] {
        app.post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &who.auth,
            json!({}),
        )
        .await;
    }
    let comment = app
        .post(
            &format!("/api/v1/content/{post}/comments"),
            &bob.auth,
            json!({ "body": "You are all idiots" }),
        )
        .await;
    assert_eq!(comment.status, StatusCode::CREATED, "{}", comment.body);
    let comment = comment.body["id"].as_str().unwrap().to_owned();

    // Cyd sees it, through the typed route; the moderator, who doesn't
    // follow ana, doesn't see the item, so can't report it.
    let (status, body) = report(&app, &cyd, "content", &comment, "harassment").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let (status, _) = report(&app, &mod_, "content", &comment, "harassment").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = report(&app, &bob, "content", &comment, "spam").await;
    assert_eq!(
        field_code(&body),
        ("subject_id".into(), "own_content".into()),
        "{status}"
    );
    // The item's own route is the same report: cyd's second is refused.
    let again = app
        .post(
            &format!("/api/v1/content/{comment}/report"),
            &cyd.auth,
            json!({ "reason": "spam" }),
        )
        .await;
    assert_eq!(again.code(), Some("already_reported"));

    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let one = &open.body["items"][0];
    assert_eq!(one["subject_type"], "content");
    assert_eq!(one["target_kind"], "comment");
    assert_eq!(one["subject"]["text"], "You are all idiots");
    assert_eq!(one["subject"]["author"]["id"], bob.profile_id.to_string());
    assert_eq!(one["actions"], json!(["dismiss", "reject", "delete"]));
    // The comment is on an item only ana's followers see: read through the
    // report, recorded.
    assert_eq!(
        audited(&pool, "report.read").await,
        vec![(
            comment.clone(),
            Some(bob.profile_id.get()),
            Some(comment.parse().unwrap())
        )]
    );

    let id = one["id"].as_str().unwrap();
    let done = app
        .post(
            &format!("/api/v1/moderation/reports/{id}/resolve"),
            &mod_.auth,
            json!({ "action": "delete" }),
        )
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
    let state: String = sqlx::query_scalar("SELECT state::text FROM content WHERE id = $1")
        .bind(comment.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(state, "deleted");
    assert_eq!(audited(&pool, "moderation.report_delete").await.len(), 1);
}

/// What a moderator deletes through a report leaves the counts as its own
/// delete route does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reported_comment_that_is_deleted_leaves_the_counts(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana, Audience::Public).await;
    let comments = format!("/api/v1/content/{post}/comments");
    let mut written: Vec<String> = Vec::new();
    for _ in 0..3 {
        let body = json!({ "body": "Nice", "parent_id": written.first() });
        let reply = app.post(&comments, &bob.auth, body).await;
        reply.assert_status(StatusCode::CREATED);
        written.push(reply.body["id"].as_str().unwrap().to_owned());
    }
    let (status, body) = report(&app, &ana, "content", &written[1], "spam").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let id = open.assert_page_len(1)[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let resolve = format!("/api/v1/moderation/reports/{id}/resolve");
    let counts = async || {
        let stats = app
            .get(&format!("/api/v1/content/{post}/social"), &ana.auth)
            .await;
        let listed = app.get(&comments, &ana.auth).await;
        (
            stats.assert_ok()["stats"]["comments"].clone(),
            listed.assert_page_len(1)[0]["replies"].clone(),
        )
    };

    let delete = json!({ "action": "delete" });
    app.post(&resolve, &ana.auth, delete.clone())
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    assert_eq!(counts().await, (json!(3), json!(2)));
    app.post(&resolve, &mod_.auth, delete.clone())
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(counts().await, (json!(2), json!(1)));

    // The one the other reply hangs under keeps its place, and the reply.
    let (status, body) = report(&app, &ana, "content", &written[0], "spam").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let id = open.assert_page_len(1)[0]["id"].as_str().unwrap();
    app.post(
        &format!("/api/v1/moderation/reports/{id}/resolve"),
        &mod_.auth,
        delete,
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(counts().await, (json!(2), json!(1)));
    let listed = app.get(&comments, &ana.auth).await;
    assert_eq!(listed.assert_page_len(1)[0]["deleted"], json!(true));
}

/// A comment reported and then deleted by its author, its replies left: the
/// queue shows it gone, with nothing of who wrote it, and it can't be
/// reported any more.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reported_comment_kept_for_its_replies_is_gone(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana, Audience::Public).await;
    let comments = format!("/api/v1/content/{post}/comments");
    let made = app
        .post(&comments, &bob.auth, json!({ "body": "Rude words" }))
        .await;
    let top = made.body["id"].as_str().unwrap().to_owned();
    app.post(
        &comments,
        &ana.auth,
        json!({ "body": "Please don't", "parent_id": top }),
    )
    .await
    .assert_status(StatusCode::CREATED);
    let (status, body) = report(&app, &ana, "content", &top, "spam").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    app.delete(&format!("/api/v1/comments/{top}"), &bob.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);

    let queue = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let text = queue.body["items"].to_string();
    assert!(
        !text.contains("Rude words") && !text.contains(&format!("\"{}\"", bob.profile_id)),
        "{text}"
    );
    for shown in queue.body["items"].as_array().unwrap() {
        assert_eq!(shown["subject"]["gone"], true, "{shown}");
    }
    let (status, body) = report(&app, &mod_, "content", &top, "spam").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
}

/// A comment whose author's words were erased is there for its replies
/// only: when a report takes the last one, it goes too, out of the counts
/// once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_reply_deleted_through_a_report_takes_the_erased_comment_along(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana, Audience::Public).await;
    let comments = format!("/api/v1/content/{post}/comments");
    let write = async |who: &Member, parent: Option<&str>| {
        let body = json!({ "body": "Nice", "parent_id": parent });
        let reply = app.post(&comments, &who.auth, body).await;
        reply.assert_status(StatusCode::CREATED);
        reply.body["id"].as_str().unwrap().to_owned()
    };
    let counted = async || {
        let path = format!("/api/v1/content/{post}/social");
        app.get(&path, &ana.auth).await.assert_ok()["stats"]["comments"].clone()
    };
    let answered = write(&bob, None).await;
    let last = write(&cyd, Some(&answered)).await;
    write(&bob, None).await;
    app.kernel.run_pending().await.unwrap();
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES (1, 'social.erase_profile', $1)")
        .bind(json!({ "profile_id": bob.profile_id, "content": true }))
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left = app.get(&comments, &ana.auth).await;
    let left = left.assert_page_len(1);
    assert_eq!(
        (&left[0]["id"], &left[0]["deleted"]),
        (&json!(answered), &json!(true))
    );
    assert_eq!(counted().await, 2);

    let (status, body) = report(&app, &ana, "content", &last, "spam").await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await;
    let id = open.assert_page_len(1)[0]["id"].as_str().unwrap();
    app.post(
        &format!("/api/v1/moderation/reports/{id}/resolve"),
        &mod_.auth,
        json!({ "action": "delete" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    app.get(&comments, &ana.auth).await.assert_page_len(0);
    assert_eq!(counted().await, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reports_go_with_their_subject(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let post = item(&app, &ana, Audience::Public).await;
    for who in [&bob, &cyd] {
        assert_eq!(
            report(&app, who, "content", post, "spam").await.0,
            StatusCode::ACCEPTED
        );
        assert_eq!(
            report(&app, who, "profile", ana.profile_id, "spam").await.0,
            StatusCode::ACCEPTED
        );
    }
    let open = app.get("/api/v1/moderation/reports", &mod_.auth).await.body;
    assert_eq!(open["items"].as_array().unwrap().len(), 4);
    assert!(
        open["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["reports_on_target"] == 2)
    );

    // An item deleted by its author stays reported, shown gone, and is
    // only dismissed.
    una_content::set_state(
        &mut app.state().db().rw().acquire().await.unwrap(),
        post,
        ContentState::Deleted,
    )
    .await
    .unwrap();
    let open = app
        .get(
            "/api/v1/moderation/reports?subject_type=content",
            &mod_.auth,
        )
        .await
        .body;
    assert_eq!(open["items"][0]["subject"]["gone"], true);
    assert_eq!(open["items"][0]["subject"]["text"], Value::Null);
    assert_eq!(open["items"][0]["actions"], json!(["dismiss"]));

    // Rows deleted take their reports: the item's, then ana's whole
    // profile.
    sqlx::query("DELETE FROM content WHERE id = $1")
        .bind(post.get())
        .execute(&pool)
        .await
        .unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT subject_type FROM reports ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(left, ["profile", "profile"]);
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM reports")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
