//! Video transcoding. Needs ffmpeg on the machine; without it the test
//! checks that videos are served as uploaded.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::TestApp;

fn have_ffmpeg() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

/// A two-second 1280×960 test clip with sound, made by ffmpeg.
fn clip(format: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(format!("clip.{format}"));
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi"])
        .args(["-i", "testsrc=duration=2:size=1280x960:rate=15"])
        .args(["-f", "lavfi", "-i", "sine=frequency=440:duration=2"])
        .args(["-shortest", "-y"])
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    std::fs::read(out).unwrap()
}

/// [`clip`] as a phone held another way stores it: the same frames, with a
/// display matrix that turns them. `None` where ffmpeg is older than 6.0 and
/// can't write one.
fn turned_clip(degrees: f64) -> Option<Vec<u8>> {
    let dir = tempfile::tempdir().unwrap();
    let flat = dir.path().join("flat.mp4");
    let out = dir.path().join("turned.mp4");
    std::fs::write(&flat, clip("mp4")).unwrap();
    let status = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error"])
        .args(["-display_rotation", &degrees.to_string(), "-i"])
        .arg(&flat)
        .args(["-c", "copy", "-y"])
        .arg(&out)
        .status()
        .unwrap();
    status.success().then(|| std::fs::read(out).unwrap())
}

async fn app(pool: &PgPool, transcode: bool) -> TestApp {
    TestApp::with_config(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
        ],
        |config| {
            let media = config.sections.get_mut("media").unwrap();
            media["transcode_videos"] = json!(transcode);
            media["video_max_height"] = json!(480);
        },
    )
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn videos_get_a_playable_copy_and_a_poster(pool: PgPool) {
    if !have_ffmpeg() {
        eprintln!("ffmpeg isn't installed; skipping");
        return;
    }
    let app = app(&pool, true).await;
    let ana = app.member("ana").await;
    for format in ["mp4", "webm"] {
        let uploaded = app
            .upload(&ana.auth, &format!("clip.{format}"), &clip(format))
            .await;
        assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.body);
        assert_eq!(uploaded.body["kind"], "video");
        assert_eq!(uploaded.body["state"], "processing");
        app.kernel.run_pending().await.unwrap();

        let id = uploaded.body["id"].as_str().unwrap();
        let media = app.get(&format!("/api/v1/media/{id}"), &ana.auth).await;
        assert_eq!(media.body["state"], "ready", "{format}: {}", media.body);
        assert_eq!(media.body["width"], 1280);
        assert_eq!(media.body["height"], 960);
        let duration = media.body["duration_ms"].as_i64().unwrap();
        assert!((1_900..=2_100).contains(&duration), "{duration}");
        let mp4 = &media.body["variants"]["mp4"];
        assert_eq!(
            (mp4["width"].as_i64(), mp4["height"].as_i64()),
            (Some(640), Some(480))
        );
        let (status, headers, bytes) = app.raw(mp4["url"].as_str().unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "video/mp4");
        assert_eq!(&bytes[4..8], b"ftyp");
        let poster = &media.body["variants"]["poster"];
        assert_eq!(poster["width"], 640);
        let (status, headers, _) = app.raw(poster["url"].as_str().unwrap()).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            headers["content-type"]
                .to_str()
                .unwrap()
                .starts_with("image/")
        );
    }

    // Bytes that only claim to be a video fail instead of being served.
    let mut fake = clip("mp4");
    fake.truncate(400);
    let broken = app.upload(&ana.auth, "broken.mp4", &fake).await;
    app.kernel.run_pending().await.unwrap();
    let id = broken.body["id"].as_str().unwrap();
    let media = app.get(&format!("/api/v1/media/{id}"), &ana.auth).await;
    assert_eq!(media.body["state"], "failed");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_turned_video_has_the_size_it_shows_at(pool: PgPool) {
    if !have_ffmpeg() {
        eprintln!("ffmpeg isn't installed; skipping");
        return;
    }
    let app = app(&pool, true).await;
    let ana = app.member("ana").await;
    let upright = ((960, 1280), (360, 480));
    let lying = ((1280, 960), (640, 480));
    // ffmpeg turns only by quarters: 45 degrees keeps the frame's size.
    for (degrees, (source, copy)) in [
        (90.0, upright),
        (-90.0, upright),
        (89.6, upright),
        (-89.6, upright),
        (180.0, lying),
        (45.0, lying),
        (0.0, lying),
    ] {
        let Some(bytes) = turned_clip(degrees) else {
            eprintln!("this ffmpeg can't turn a clip; skipping");
            return;
        };
        let uploaded = app.upload(&ana.auth, "turned.mp4", &bytes).await;
        assert_eq!(uploaded.status, StatusCode::CREATED, "{}", uploaded.body);
        app.kernel.run_pending().await.unwrap();

        let id = uploaded.body["id"].as_str().unwrap();
        let media = app.get(&format!("/api/v1/media/{id}"), &ana.auth).await;
        assert_eq!(media.body["state"], "ready", "{degrees}: {}", media.body);
        let size = |of: &serde_json::Value| (of["width"].clone(), of["height"].clone());
        let expected = |(width, height): (i32, i32)| (json!(width), json!(height));
        let variants = &media.body["variants"];
        assert_eq!(size(&variants["mp4"]), expected(copy), "{degrees}: mp4");
        assert_eq!(
            size(&variants["poster"]),
            expected(copy),
            "{degrees}: poster"
        );
        assert_eq!(size(&media.body), expected(source), "{degrees}: media");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_transcoding_videos_are_served_as_uploaded(pool: PgPool) {
    if !have_ffmpeg() {
        return;
    }
    let app = app(&pool, false).await;
    let ana = app.member("ana").await;
    let uploaded = app.upload(&ana.auth, "clip.mp4", &clip("mp4")).await;
    app.kernel.run_pending().await.unwrap();
    let id = uploaded.body["id"].as_str().unwrap();
    let media = app.get(&format!("/api/v1/media/{id}"), &ana.auth).await;
    assert_eq!(media.body["state"], "ready");
    assert!(media.body["variants"].as_object().unwrap().is_empty());
}
