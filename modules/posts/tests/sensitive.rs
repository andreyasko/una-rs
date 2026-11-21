//! Staff reach what an item's audience leaves them out of only through a
//! permission and a record (docs/access-model.md, A5): lists show staff
//! what their own audience shows them; by id, waiting and rejected items
//! open to `content.view_unpublished`, reported ones to moderators with
//! each read audited, and private ones only under an open elevation of the
//! sensitive `content.view_private`, with a reason, each read audited.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_acl::{Acl, Grant};
use una_testkit::{Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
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
    .await
}

async fn post(app: &TestApp, author: &Member, body: Value) -> String {
    let reply = app.post("/api/v1/posts", &author.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn allow(app: &TestApp, role: &str, permission: &str, allowed: bool) {
    app.state()
        .ext::<Acl>()
        .set_grant(
            app.state().db(),
            role,
            permission,
            Some(Grant {
                allowed,
                quota: None,
            }),
        )
        .await
        .unwrap();
}

fn titles(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["title"].as_str().unwrap().to_owned())
        .collect()
}

/// `(action, actor, subject account, subject item, reason)` of the rows
/// whose action starts with `prefix`, oldest first.
async fn audited(
    pool: &PgPool,
    prefix: &str,
) -> Vec<(
    String,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
)> {
    sqlx::query_as(
        "SELECT action, account_id, subject_account_id, subject_item_id, details->>'reason'
         FROM admin_audit WHERE starts_with(action, $1) ORDER BY id",
    )
    .bind(prefix)
    .fetch_all(pool)
    .await
    .unwrap()
}

const REASON: &str = "Police request 2026-118 names this diary";

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn private_items_open_to_staff_only_under_an_elevation_never_in_lists(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe, boss) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
        app.member("boss").await,
    );
    app.grant(&moe, "moderator").await;
    app.grant(&boss, "admin").await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Diary", "body_html": "<p>mine</p>", "audience": "private" }),
    )
    .await;
    let uri = format!("/api/v1/posts/{id}");
    let list = format!("/api/v1/posts?author={}", ana.profile_id);

    // Before A5 staff saw it by default. Now nobody holds the sensitive
    // permission until the site grants it, admins included.
    for viewer in [&bob, &moe, &boss] {
        assert_eq!(
            app.get(&uri, &viewer.auth).await.status,
            StatusCode::NOT_FOUND
        );
        assert!(titles(&app.get(&list, &viewer.auth).await.body).is_empty());
    }
    let elevate = json!({ "permission": "content.view_private", "reason": REASON });
    app.confirm(&moe).await;
    let refused = app
        .post("/api/v1/me/elevations", &moe.auth, elevate.clone())
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    assert_eq!(refused.body["code"], "permission_denied");

    // Granted to moderators: holding it still opens nothing.
    allow(&app, "moderator", "content.view_private", true).await;
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::NOT_FOUND);

    // Opening it takes a reason of some length and a recent confirmation.
    let short = app
        .post(
            "/api/v1/me/elevations",
            &moe.auth,
            json!({ "permission": "content.view_private", "reason": "because" }),
        )
        .await;
    assert_eq!(
        short.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        short.body
    );
    let opened = app
        .post("/api/v1/me/elevations", &moe.auth, elevate.clone())
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let elevation = opened.body["id"].as_str().unwrap().to_owned();

    // By id now, audited with the reason and whom it is about; never in
    // a list.
    let read = app.get(&uri, &moe.auth).await;
    assert_eq!(read.status, StatusCode::OK, "{}", read.body);
    assert_eq!(read.body["title"], "Diary");
    assert!(titles(&app.get(&list, &moe.auth).await.body).is_empty());
    let ana_account = ana.account_id.get();
    let item: i64 = id.parse().unwrap();
    assert_eq!(
        audited(&pool, "elevation.").await,
        [
            (
                "elevation.open".to_owned(),
                Some(moe.account_id.get()),
                None,
                None,
                Some(REASON.to_owned())
            ),
            (
                "elevation.read".to_owned(),
                Some(moe.account_id.get()),
                Some(ana_account),
                Some(item),
                Some(REASON.to_owned())
            ),
        ]
    );
    // The elevation is the session's, not the account's or the role's:
    // Moe's other session, signed in beside it, doesn't read the diary.
    assert_eq!(
        app.get(&uri, &boss.auth).await.status,
        StatusCode::NOT_FOUND
    );
    let second = app
        .post(
            "/api/v1/auth/login",
            &una_testkit::Auth::None,
            json!({ "email": "moe@example.com", "password": "a long passphrase", "client": "native" }),
        )
        .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    let second =
        una_testkit::Auth::Bearer(second.body["session"]["token"].as_str().unwrap().to_owned());
    assert_eq!(app.get(&uri, &second).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::OK);

    // Ana's data access request: everything recorded about her account.
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::StudioSettings {
                require_two_factor: false,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app.grant_studio(&boss, "owner").await;
    let about = app
        .get(
            &format!("/api/v1/admin/audit?subject_account={ana_account}"),
            &boss.auth,
        )
        .await;
    assert_eq!(about.status, StatusCode::OK, "{}", about.body);
    let rows = about.body["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{}", about.body);
    // The lookup itself is recorded first, about her too.
    assert_eq!(rows[0]["action"], "audit.read");
    assert_eq!(rows[0]["account_id"], boss.account_id.to_string());
    assert_eq!(rows[1]["action"], "elevation.read");
    assert_eq!(rows[1]["account_id"], moe.account_id.to_string());
    assert_eq!(rows[1]["details"]["reason"], REASON);
    assert_eq!(rows[1]["elevation_id"], elevation);

    // It ends when its window does, and can be ended before.
    sqlx::query("UPDATE elevations SET expires_at = now() - interval '1 second' WHERE id = $1")
        .bind(elevation.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::NOT_FOUND);
    let again = app.post("/api/v1/me/elevations", &moe.auth, elevate).await;
    assert_eq!(again.status, StatusCode::CREATED, "{}", again.body);
    let again = again.body["id"].as_str().unwrap();
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::OK);
    let closed = app
        .delete(&format!("/api/v1/me/elevations/{again}"), &moe.auth)
        .await;
    assert_eq!(closed.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::NOT_FOUND);
    let actions: Vec<String> = audited(&pool, "elevation.")
        .await
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(
        actions,
        [
            "elevation.open",
            "elevation.read",
            "elevation.read",
            "elevation.open",
            "elevation.read",
            "elevation.close"
        ]
    );

    // Taken from the role, an open elevation of it opens nothing.
    let reopened = app
        .post(
            "/api/v1/me/elevations",
            &moe.auth,
            json!({ "permission": "content.view_private", "reason": REASON }),
        )
        .await;
    assert_eq!(reopened.status, StatusCode::CREATED);
    allow(&app, "moderator", "content.view_private", false).await;
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_elevation_is_only_for_a_sensitive_permission_one_holds(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let open = |permission: &str| json!({ "permission": permission, "reason": REASON });
    let reply = app
        .post("/api/v1/me/elevations", &ana.auth, open("posts.create"))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    let reply = app
        .post("/api/v1/me/elevations", &ana.auth, open("no.such"))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let reply = app
        .post(
            "/api/v1/me/elevations",
            &ana.auth,
            open("content.view_private"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let listed = app.get("/api/v1/me/elevations", &ana.auth).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["available"], json!([]));
    assert_eq!(listed.body["minutes"], 15);
    let guest = app
        .get("/api/v1/me/elevations", &una_testkit::Auth::None)
        .await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);

    // Without a recent confirmation, a holder is refused too.
    let moe = app.member("moe").await;
    app.grant(&moe, "moderator").await;
    allow(&app, "moderator", "content.view_private", true).await;
    let reply = app
        .post(
            "/api/v1/me/elevations",
            &moe.auth,
            open("content.view_private"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.body["code"], "confirmation_required");
    let listed = app.get("/api/v1/me/elevations", &moe.auth).await;
    assert_eq!(listed.body["available"], json!(["content.view_private"]));
    assert!(audited(&pool, "elevation.").await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unpublished_items_open_by_id_to_their_permission(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moe, "moderator").await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Waiting", "body_html": "<p>x</p>" }),
    )
    .await;
    sqlx::query("UPDATE content SET moderation = 'pending' WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let uri = format!("/api/v1/posts/{id}");
    let list = format!("/api/v1/posts?author={}", ana.profile_id);
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::OK);
    assert!(
        titles(&app.get(&list, &moe.auth).await.body).is_empty(),
        "never in lists"
    );
    assert_eq!(titles(&app.get(&list, &ana.auth).await.body), ["Waiting"]);
    // Not a private read: nothing audited.
    assert!(
        audited(&pool, "")
            .await
            .iter()
            .all(|r| !r.0.ends_with(".read"))
    );

    allow(&app, "moderator", "content.view_unpublished", false).await;
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn moderators_read_what_was_reported_audited_while_the_report_is_open(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moe, "moderator").await;
    let id = post(
        &app,
        &ana,
        json!({ "title": "Rant", "body_html": "<p>x</p>" }),
    )
    .await;
    let reported = app
        .post(
            &format!("/api/v1/content/{id}/report"),
            &bob.auth,
            json!({ "reason": "abuse" }),
        )
        .await;
    assert_eq!(reported.status, StatusCode::ACCEPTED, "{}", reported.body);
    // Then its author hides it from everyone.
    let hidden = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "audience": "private" }),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.body);
    let uri = format!("/api/v1/posts/{id}");
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);

    // The report is the reason: no elevation, and each read is audited.
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::OK);
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::OK);
    let item: i64 = id.parse().unwrap();
    let reads = audited(&pool, "report.read").await;
    assert_eq!(reads.len(), 2);
    assert_eq!(
        reads[0],
        (
            "report.read".to_owned(),
            Some(moe.account_id.get()),
            Some(ana.account_id.get()),
            Some(item),
            None
        )
    );
    // Not someone who isn't a moderator.
    assert_eq!(app.get(&uri, &bob.auth).await.status, StatusCode::NOT_FOUND);

    // Resolved, the report no longer opens it; the decision is audited.
    let reports = app.get("/api/v1/moderation/reports", &moe.auth).await;
    let report = reports.body["items"][0]["id"].as_str().unwrap().to_owned();
    let resolved = app
        .post(
            &format!("/api/v1/moderation/reports/{report}/resolve"),
            &moe.auth,
            json!({ "action": "dismiss" }),
        )
        .await;
    assert_eq!(resolved.status, StatusCode::NO_CONTENT, "{}", resolved.body);
    assert_eq!(app.get(&uri, &moe.auth).await.status, StatusCode::NOT_FOUND);
    let decided = audited(&pool, "moderation.").await;
    assert_eq!(
        decided,
        [(
            "moderation.report_dismiss".to_owned(),
            Some(moe.account_id.get()),
            Some(ana.account_id.get()),
            Some(item),
            None
        )]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_changes_to_others_items_are_audited_with_them(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moe) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moe, "moderator").await;
    let own = post(
        &app,
        &moe,
        json!({ "title": "Mine", "body_html": "<p>x</p>" }),
    )
    .await;
    let hers = post(
        &app,
        &ana,
        json!({ "title": "Hers", "body_html": "<p>x</p>" }),
    )
    .await;

    let edited = app
        .patch(
            &format!("/api/v1/posts/{hers}"),
            &moe.auth,
            json!({ "title": "Hers, tidied" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    for id in [&own, &hers] {
        let deleted = app.delete(&format!("/api/v1/posts/{id}"), &moe.auth).await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    }
    let hers: i64 = hers.parse().unwrap();
    let rows = audited(&pool, "moderation.").await;
    let subject = Some(ana.account_id.get());
    assert_eq!(
        rows,
        [
            (
                "moderation.edit".to_owned(),
                Some(moe.account_id.get()),
                subject,
                Some(hers),
                None
            ),
            (
                "moderation.delete".to_owned(),
                Some(moe.account_id.get()),
                subject,
                Some(hers),
                None
            ),
        ],
        "an author's own changes record nothing"
    );
}

/// What staff may do with what they read: what an elevation or report
/// access opens is read, never joined. Commenting, reacting, voting,
/// favoriting, reporting and counting a view of it all answer as for an
/// item they can't see, so its author hears nothing from staff and a
/// report can't hand the item on to every moderator.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_elevation_or_report_access_reads_but_never_takes_part(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe, carl) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
        app.member("carl").await,
    );
    app.grant(&moe, "moderator").await;
    app.grant(&carl, "moderator").await;
    allow(&app, "moderator", "content.view_private", true).await;
    let diary = post(
        &app,
        &ana,
        json!({ "title": "Diary", "body_html": "<p>mine</p>", "audience": "private" }),
    )
    .await;
    // Reported while public, then made private by its author.
    let rant = post(
        &app,
        &ana,
        json!({ "title": "Rant", "body_html": "<p>x</p>" }),
    )
    .await;
    let reported = app
        .post(
            &format!("/api/v1/content/{rant}/report"),
            &bob.auth,
            json!({ "reason": "abuse" }),
        )
        .await;
    assert_eq!(reported.status, StatusCode::ACCEPTED, "{}", reported.body);
    let hidden = app
        .patch(
            &format!("/api/v1/posts/{rant}"),
            &ana.auth,
            json!({ "audience": "private" }),
        )
        .await;
    assert_eq!(hidden.status, StatusCode::OK, "{}", hidden.body);

    app.confirm(&moe).await;
    let opened = app
        .post(
            "/api/v1/me/elevations",
            &moe.auth,
            json!({ "permission": "content.view_private", "reason": REASON }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);

    // Moe reads the diary under his elevation, Carl the rant through its
    // report, without one.
    for (who, id) in [(&moe, &diary), (&carl, &rant)] {
        let read = app.get(&format!("/api/v1/posts/{id}"), &who.auth).await;
        assert_eq!(read.status, StatusCode::OK, "{}", read.body);
        for (method, path, body) in [
            ("POST", "comments", json!({ "body": "Seen it" })),
            ("PUT", "reaction", json!({ "kind": "like" })),
            ("PUT", "vote", json!({ "value": 1 })),
            ("PUT", "favorite", json!({})),
            ("POST", "report", json!({ "reason": "abuse" })),
            ("POST", "view", json!({})),
        ] {
            let uri = format!("/api/v1/content/{id}/{path}");
            let reply = match method {
                "PUT" => app.put(&uri, &who.auth, body).await,
                _ => app.post(&uri, &who.auth, body).await,
            };
            assert_eq!(
                reply.status,
                StatusCode::NOT_FOUND,
                "{method} {path}: {}",
                reply.body
            );
        }
    }
    let ids: Vec<i64> = [&diary, &rant]
        .iter()
        .map(|id| id.parse().unwrap())
        .collect();
    let (comments, reactions, votes, favorites, reports, views): (i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM comments WHERE target_id = ANY($1)),
                    (SELECT count(*) FROM reactions WHERE target_id = ANY($1)),
                    (SELECT count(*) FROM votes WHERE target_id = ANY($1)),
                    (SELECT count(*) FROM favorites WHERE content_id = ANY($1)),
                    (SELECT count(*) FROM reports WHERE target_id = ANY($1)),
                    (SELECT count(*) FROM view_marks WHERE content_id = ANY($1))",
        )
        .bind(&ids)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(
        (comments, reactions, votes, favorites, reports, views),
        (0, 0, 0, 0, 1, 0),
        "only Bob's report"
    );
}

/// The review queue shows moderators every item waiting for them, whatever
/// its audience, since judging an item means reading it; one whose
/// audience leaves the moderator out is recorded as read
/// (`moderation.read`), so the author's subject query shows it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_review_queue_records_reading_what_its_audience_keeps_from_moderators(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moe) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moe, "moderator").await;
    let open = post(
        &app,
        &ana,
        json!({ "title": "Open", "body_html": "<p>x</p>" }),
    )
    .await;
    let friends = post(
        &app,
        &ana,
        json!({ "title": "Diagnosis update", "body_html": "<p>x</p>", "audience": "friends" }),
    )
    .await;
    let ids: Vec<i64> = [&open, &friends]
        .iter()
        .map(|id| id.parse().unwrap())
        .collect();
    sqlx::query("UPDATE content SET moderation = 'pending' WHERE id = ANY($1)")
        .bind(&ids)
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;

    let queue = app.get("/api/v1/moderation/pending", &moe.auth).await;
    assert_eq!(queue.status, StatusCode::OK, "{}", queue.body);
    let shown: Vec<&str> = queue.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(shown, [open.as_str(), friends.as_str()]);
    assert_eq!(
        audited(&pool, "moderation.read").await,
        [(
            "moderation.read".to_owned(),
            Some(moe.account_id.get()),
            Some(ana.account_id.get()),
            Some(ids[1]),
            None
        )],
        "only the friends' item, which Moe isn't in the audience of"
    );
    // Not for a member, who has no queue.
    assert_eq!(
        app.get("/api/v1/moderation/pending", &ana.auth)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}
