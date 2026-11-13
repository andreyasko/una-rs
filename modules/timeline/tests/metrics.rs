//! What fan-out records: how far inboxes run behind activities, and the
//! rows it wrote.
//!
//! One test, alone in its binary: the recorder is the process's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::TestApp;

/// The value of the one sample line that starts with `series`; 0 before
/// anything was recorded under it.
fn value(text: &str, series: &str) -> f64 {
    let found: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix(series))
        .filter_map(|rest| rest.strip_prefix(' '))
        .collect();
    assert!(found.len() <= 1, "{series} in:\n{text}");
    found.first().map_or(0.0, |v| v.parse().unwrap())
}

const LAG_COUNT: &str = "una_timeline_fan_out_lag_seconds_count";
const LAG_SUM: &str = "una_timeline_fan_out_lag_seconds_sum";

fn rows(text: &str, reason: &str) -> f64 {
    value(
        text,
        &format!(r#"una_timeline_inbox_rows_total{{reason="{reason}"}}"#),
    )
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fan_out_records_its_lag_and_the_rows_it_wrote(pool: PgPool) {
    let handle = una_kernel::telemetry::install_metrics().unwrap();
    // The recorder is the process's, so the app needn't be given it.
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    for follower in [&bob, &cyd] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/follow", ana.profile_id),
                &follower.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    app.kernel.run_pending().await.unwrap();
    let before = handle.render();
    assert_eq!(value(&before, LAG_COUNT), 0.0, "{before}");
    assert_eq!(rows(&before, "self") + rows(&before, "followed"), 0.0);

    // A followed profile posts.
    let posted = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Hello</p>" }),
        )
        .await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    app.kernel.run_pending().await.unwrap();
    let after = handle.render();
    // Once a run, and `run_pending` delivers the job twice; the rows are
    // counted once, since the second run wrote none.
    assert_eq!(value(&after, LAG_COUNT), 2.0, "{after}");
    assert_eq!(rows(&after, "self"), 1.0);
    assert_eq!(rows(&after, "followed"), 2.0);
    assert_eq!(rows(&after, "context"), 0.0);
    let inbox: i64 = sqlx::query_scalar("SELECT count(*) FROM feed_inbox")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(inbox, 3);

    // The lag is counted from the activity, not from when its job began:
    // a repost's activity is written by the request, so it can be made
    // ten minutes old before anything fans it out.
    let id = posted.body["id"].as_str().unwrap();
    let shared = app
        .post(
            &format!("/api/v1/activities/{id}/repost"),
            &bob.auth,
            json!({}),
        )
        .await;
    assert_eq!(shared.status, StatusCode::CREATED, "{}", shared.body);
    let aged = sqlx::query(
        "UPDATE activities SET created_at = now() - interval '10 minutes' WHERE verb = 'reposted'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(aged.rows_affected(), 1);
    app.sync().await;
    app.kernel.run_pending().await.unwrap();
    let last = handle.render();
    assert_eq!(value(&last, LAG_COUNT), 4.0, "{last}");
    let grew = value(&last, LAG_SUM) - value(&after, LAG_SUM);
    assert!(grew >= 1_200.0, "{grew}");
    // Past five minutes and within an hour, in buckets that reach there.
    let bucket = |le: &str| {
        value(
            &last,
            &format!(r#"una_timeline_fan_out_lag_seconds_bucket{{le="{le}"}}"#),
        )
    };
    assert_eq!(bucket("300"), 2.0, "{last}");
    assert_eq!(bucket("3600"), 4.0, "{last}");
    // Bob's own row; nobody follows him.
    assert_eq!(rows(&last, "self"), 2.0);
    assert_eq!(rows(&last, "followed"), 2.0);
}
