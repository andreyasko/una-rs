//! What decoding a link preview's picture may take: the page, and so its
//! picture, is anyone's.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::Method;
use image::{DynamicImage, ImageFormat};
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Answer, FakeHttp, TestApp, fake_http};

/// Serves `/page`, whose picture is a black PNG of this size.
async fn page_with_picture(width: u32, height: u32) -> FakeHttp {
    let mut png = Vec::new();
    DynamicImage::new_rgb8(width, height)
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .unwrap();
    let html = r#"<title>A page</title><meta property="og:image" content="/card.png">"#;
    let site = fake_http().await;
    site.stub(Method::GET, "/page", Answer::body("text/html", html));
    site.stub(Method::GET, "/card.png", Answer::body("image/png", png));
    site
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_picture_too_large_to_decode_is_left_out(pool: PgPool) {
    let app = TestApp::with_config(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
        ],
        |config| {
            config.sections.insert(
                "link_previews".into(),
                json!({ "fetch": true, "allow_private_networks": true }),
            );
        },
    )
    .await;
    let ana = app.member("ana").await;
    let preview = async |site: FakeHttp| {
        let page = json!({ "url": site.url("/page") });
        let reply = app.post("/api/v1/link-previews", &ana.auth, page).await;
        site.assert_called(Method::GET, "/card.png");
        reply.assert_ok().clone()
    };

    // An ordinary 24-megapixel photo's size: 72 MB decoded.
    let photo = preview(page_with_picture(6_000, 4_000).await).await;
    assert_eq!(photo["image"]["width"], 800, "{photo}");

    // 144 MB decoded, in a file well under the limit on what is fetched.
    let bomb = preview(page_with_picture(8_000, 6_000).await).await;
    assert_eq!(bomb["state"], "ready", "{bomb}");
    assert_eq!(bomb["title"], "A page");
    assert!(bomb["image"].is_null(), "{bomb}");
}
