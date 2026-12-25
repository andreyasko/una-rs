//! Messages as subjects of reports: reported by the conversation's
//! members, read by moderators only under an elevation, each read
//! recorded, and deleted by them leaving a tombstone.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use una_testkit::{Member, Reply, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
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

async fn conversation(app: &TestApp, who: &Member, with: &[&Member]) -> String {
    let reply = app
        .post(
            "/api/v1/conversations",
            &who.auth,
            json!({ "member_ids": with.iter().map(|m| m.profile_id).collect::<Vec<_>>() }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

async fn say(app: &TestApp, who: &Member, conversation: &str, text: &str) -> String {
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

async fn report(app: &TestApp, who: &Member, message: &str) -> Reply {
    app.post(
        "/api/v1/reports",
        &who.auth,
        json!({ "subject_type": "message", "subject_id": message, "reason": "harassment" }),
    )
    .await
}

/// The reads recorded under an elevation: (subject profile, conversation,
/// what was read, how).
async fn elevated_reads(pool: &PgPool) -> Vec<(i64, i64, Value, Option<String>)> {
    sqlx::query_as(
        "SELECT subject_profile_id, subject_item_id, details->'messages', details->>'via'
         FROM admin_audit WHERE action = 'elevation.read' ORDER BY subject_profile_id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reported_messages_are_read_only_under_an_elevation(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, cyd, mod_) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
        app.member("mod").await,
    );
    app.grant(&mod_, "moderator").await;
    let talk = conversation(&app, &ana, &[&bob]).await;
    let message = say(&app, &ana, &talk, "Send me your password or else").await;

    // Only a member reports it, and not its author; a moderator outside
    // the conversation doesn't know it.
    for who in [&cyd, &mod_] {
        assert_eq!(
            report(&app, who, &message).await.status,
            StatusCode::NOT_FOUND
        );
    }
    let own = report(&app, &ana, &message).await;
    assert_eq!(own.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(own.body["errors"][0]["code"], "own_content");
    // Bob blocks ana: what she wrote him is still his to report.
    let blocked = app
        .post(
            &format!("/api/v1/profiles/{}/block", ana.profile_id),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(blocked.status.is_success(), "{}", blocked.body);
    let sent = report(&app, &bob, &message).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.body);

    // Without an elevation the moderator is told it was reported and who
    // wrote it, never what it says, and nothing is recorded.
    let open = app
        .get(
            "/api/v1/moderation/reports?subject_type=message",
            &mod_.auth,
        )
        .await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    let one = open.body["items"][0].clone();
    assert_eq!(one["target_kind"], "message");
    assert_eq!(one["subject"]["text"], Value::Null);
    assert_eq!(one["subject"]["sealed_by"], "messages.moderate");
    assert_eq!(one["subject"]["author"]["id"], ana.profile_id.to_string());
    assert_eq!(one["actions"], json!(["dismiss", "delete"]));
    assert!(!open.body.to_string().contains("password"));
    assert!(elevated_reads(&pool).await.is_empty());
    let report_reads: i64 =
        sqlx::query_scalar("SELECT count(*) FROM admin_audit WHERE action = 'report.read'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(report_reads, 0, "a report opens no message");

    // Granted the sensitive permission and opened with a reason, the words
    // are shown, recorded for each member first.
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "moderator",
            "messages.moderate",
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    let held = app
        .get(
            "/api/v1/moderation/reports?subject_type=message",
            &mod_.auth,
        )
        .await;
    assert_eq!(
        held.body["items"][0]["subject"]["text"],
        Value::Null,
        "holding isn't using"
    );
    app.confirm(&mod_).await;
    let elevation = app
        .post(
            "/api/v1/me/elevations",
            &mod_.auth,
            json!({ "permission": "messages.moderate", "reason": "Report of a threat in a message" }),
        )
        .await;
    assert_eq!(elevation.status, StatusCode::CREATED, "{}", elevation.body);
    let read = app
        .get(
            "/api/v1/moderation/reports?subject_type=message",
            &mod_.auth,
        )
        .await;
    assert_eq!(
        read.body["items"][0]["subject"]["text"],
        "Send me your password or else"
    );
    assert_eq!(read.body["items"][0]["subject"]["sealed_by"], Value::Null);
    let conversation: i64 = talk.parse().unwrap();
    let mut members = [ana.profile_id.get(), bob.profile_id.get()];
    members.sort_unstable();
    assert_eq!(
        elevated_reads(&pool).await,
        members
            .iter()
            .map(|p| (
                *p,
                conversation,
                json!([message]),
                Some("reports".to_owned())
            ))
            .collect::<Vec<_>>()
    );

    // Deleting it leaves a tombstone, closes the report and is recorded.
    let id = one["id"].as_str().unwrap();
    let done = app
        .post(
            &format!("/api/v1/moderation/reports/{id}/resolve"),
            &mod_.auth,
            json!({ "action": "delete" }),
        )
        .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.body);
    let (text, deleted): (String, bool) =
        sqlx::query_as("SELECT body_text, deleted_at IS NOT NULL FROM messages WHERE id = $1")
            .bind(message.parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((text.as_str(), deleted), ("", true));
    let audited: (i64, i64) = sqlx::query_as(
        "SELECT subject_profile_id, subject_item_id FROM admin_audit WHERE action = 'moderation.report_delete'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, (ana.profile_id.get(), message.parse().unwrap()));
    assert_eq!(
        app.get("/api/v1/moderation/reports", &mod_.auth).await.body["items"],
        json!([])
    );
    // A deleted message is no longer reported.
    assert_eq!(
        report(&app, &bob, &message).await.status,
        StatusCode::NOT_FOUND
    );
}

/// Waits until `n` statements in this test's database wait for a row
/// another transaction holds. `conn` is the one holding it.
async fn blocked(conn: &mut PgConnection, n: i64) {
    for _ in 0..3_000 {
        // A transaction otherwise keeps seeing the activity it saw first.
        sqlx::query("SELECT pg_stat_clear_snapshot()")
            .execute(&mut *conn)
            .await
            .unwrap();
        let waiting: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM pg_stat_activity
             WHERE datname = current_database() AND wait_event_type = 'Lock'
               AND wait_event IN ('transactionid', 'tuple')",
        )
        .fetch_one(&mut *conn)
        .await
        .unwrap();
        if waiting >= n {
            return;
        }
        sqlx::query("SELECT pg_sleep(0.01)")
            .execute(&mut *conn)
            .await
            .unwrap();
    }
    panic!("{n} statements should be waiting for a row by now");
}

/// A talk that closed loses its messages a batch at a time, each with its
/// reports. A moderator deleting one of them meanwhile takes the conversation,
/// the message and its reports in the same order.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_report_resolved_while_its_talk_is_removed_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moe, "moderator").await;
    for (at, held) in [
        "SELECT 1 FROM reports WHERE target_id = $1 FOR UPDATE",
        "SELECT 1 FROM conversations WHERE last_message_id = $1 FOR UPDATE",
    ]
    .into_iter()
    .enumerate()
    {
        let friend = app.member(&format!("friend{at}")).await;
        let talk = conversation(&app, &ana, &[&bob, &friend]).await;
        let message = say(&app, &ana, &talk, "Hello").await;
        assert_eq!(
            report(&app, &bob, &message).await.status,
            StatusCode::ACCEPTED
        );
        app.kernel.run_pending().await.unwrap();
        let message: i64 = message.parse().unwrap();
        let id: i64 = sqlx::query_scalar("SELECT id FROM reports WHERE target_id = $1")
            .bind(message)
            .fetch_one(&pool)
            .await
            .unwrap();
        // The talk of a group that is gone, with nobody in it.
        for sql in [
            "UPDATE conversation_members SET left_at = now() WHERE conversation_id = $1",
            "UPDATE conversations SET group_id = created_by WHERE id = $1",
            "INSERT INTO jobs (id, kind, payload)
             VALUES ($1, 'messages.delete_talk', jsonb_build_object('conversation_id', $1::text))",
        ] {
            sqlx::query(sql)
                .bind(talk.parse::<i64>().unwrap())
                .execute(&pool)
                .await
                .unwrap();
        }
        let resolve = format!("/api/v1/moderation/reports/{id}/resolve");
        let mut gate = pool.begin().await.unwrap();
        let rows = sqlx::query(held)
            .bind(message)
            .execute(&mut *gate)
            .await
            .unwrap();
        assert_eq!(rows.rows_affected(), 1);
        let (resolved, ran) = futures::join!(
            app.post(&resolve, &moe.auth, json!({ "action": "delete" })),
            async {
                blocked(&mut gate, 1).await;
                let release = async {
                    blocked(&mut gate, 2).await;
                    gate.commit().await.unwrap();
                };
                futures::join!(app.kernel.run_pending(), release).0
            }
        );
        ran.unwrap();
        let failed: Vec<Option<String>> =
            sqlx::query_scalar("SELECT last_error FROM jobs WHERE last_error IS NOT NULL")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(failed, []);
        assert_eq!(resolved.status, StatusCode::NO_CONTENT, "{}", resolved.body);
        let left: (i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM reports), (SELECT count(*) FROM messages)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(left, (0, 0));
    }
}
