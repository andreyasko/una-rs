//! The public image route never sends an upload's own bytes, which may say
//! where a photo was taken: before its copies are made or after, whatever
//! size is asked for.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::{HeaderMap, StatusCode};
use image::codecs::gif::GifEncoder;
use image::{DynamicImage, Frame, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

/// What a leaked upload would have in it: GPS data in its EXIF, and what
/// follows the picture, as a motion photo's video does.
const PLACE: &[u8] = b"WGS-84-UNA-SECRET-PLACE";
const TRAILER: &[u8] = b"UNA-SECRET-TRAILER";
const SIZES: [&str; 5] = [
    "",
    "?size=thumb",
    "?size=medium",
    "?size=large",
    "?size=original",
];

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
        ],
    )
    .await
}

fn encoded(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), format)
        .unwrap();
    bytes
}

/// A TIFF entry: its tag, type, count and value or offset.
fn entry(tag: u16, kind: u16, count: u32, value: [u8; 4]) -> Vec<u8> {
    let mut out = tag.to_be_bytes().to_vec();
    out.extend(kind.to_be_bytes());
    out.extend(count.to_be_bytes());
    out.extend(value);
    out
}

/// A photo as a phone makes it, with the place it was taken at in its EXIF.
fn photo(width: u32, height: u32) -> Vec<u8> {
    let image = RgbImage::from_fn(width, height, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    let plain = encoded(&image.into(), ImageFormat::Jpeg);
    // IFD0 at 8 has one entry, the GPS IFD at 26: north, 60 degrees and the
    // map's datum, whose text is at 68 after the latitude's three rationals.
    let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
    exif.extend(entry(0x8825, 4, 1, 26_u32.to_be_bytes()));
    exif.extend([0; 4]);
    exif.extend([0, 3]);
    exif.extend(entry(1, 2, 2, *b"N\0\0\0"));
    exif.extend(entry(2, 5, 3, 68_u32.to_be_bytes()));
    exif.extend(entry(0x12, 2, PLACE.len() as u32 + 1, 92_u32.to_be_bytes()));
    exif.extend([0; 4]);
    for part in [60_u32, 1, 10, 1, 15, 1] {
        exif.extend(part.to_be_bytes());
    }
    exif.extend(PLACE);
    exif.push(0);

    let mut bytes = plain[..2].to_vec();
    bytes.extend([0xff, 0xe1]);
    bytes.extend(u16::try_from(exif.len() + 2).unwrap().to_be_bytes());
    bytes.extend(exif);
    bytes.extend(&plain[2..]);
    bytes.extend(TRAILER);
    bytes
}

fn has(bytes: &[u8], what: &[u8]) -> bool {
    bytes.windows(what.len()).any(|w| w == what)
}

async fn upload(app: &TestApp, who: &Member, name: &str, bytes: &[u8]) -> String {
    let reply = app.upload(&who.auth, name, bytes).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// Uploads `bytes` as the member's avatar and answers the picture's path.
async fn avatar(app: &TestApp, who: &Member, name: &str, bytes: &[u8]) -> String {
    let media = upload(app, who, name, bytes).await;
    let set = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", who.profile_id),
            &who.auth,
            json!({ "media_id": media }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    set.body["avatar"].as_str().unwrap().to_owned()
}

/// What a guest is sent at `url`. A `404` that isn't to be kept says to ask
/// again: another test's picture is being made in this process.
async fn seen(app: &TestApp, url: &str) -> (HeaderMap, Vec<u8>) {
    for _ in 0..10 {
        let (status, headers, bytes) = app.raw_as(url, &Auth::None).await;
        if status == StatusCode::NOT_FOUND && cache(&headers) == "no-store" {
            continue;
        }
        assert_eq!(status, StatusCode::OK, "{url}");
        return (headers, bytes);
    }
    panic!("{url} wasn't made");
}

fn cache(headers: &HeaderMap) -> &str {
    headers["cache-control"].to_str().unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_picture_never_says_where_it_was_taken(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let original = photo(3_000, 1_500);
    assert!(has(&original, PLACE) && has(&original, TRAILER));
    let path = avatar(&app, &ana, "beach.jpg", &original).await;

    let mut leaks = Vec::new();
    for made in [false, true] {
        if made {
            app.kernel.run_pending().await.unwrap();
        }
        for size in SIZES {
            let (headers, bytes) = seen(&app, &format!("{path}{size}")).await;
            if has(&bytes, PLACE) || has(&bytes, b"Exif") || has(&bytes, TRAILER) {
                leaks.push(format!("copies made: {made}, `{size}`"));
                continue;
            }
            assert_eq!(headers["content-type"], "image/jpeg");
            assert_eq!(
                cache(&headers).starts_with("public"),
                made,
                "one that stands in for a copy isn't kept: {}",
                cache(&headers)
            );
            let width = image::load_from_memory(&bytes).unwrap().width();
            let expected = match size {
                "?size=thumb" => 320,
                "?size=medium" => 1_280,
                _ => 2_560,
            };
            assert_eq!(width, expected, "copies made: {made}, `{size}`");
        }
    }
    assert!(leaks.is_empty(), "the upload itself was sent: {leaks:#?}");
}

/// How far apart two pictures' pixels are at most, in any channel.
fn furthest(a: &DynamicImage, b: &DynamicImage) -> u8 {
    let (a, b) = (a.to_rgba8(), b.to_rgba8());
    assert_eq!(a.dimensions(), b.dimensions());
    a.iter()
        .zip(b.iter())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap()
}

/// A mark: a disc on nothing, half see-through at its rim.
fn mark() -> DynamicImage {
    RgbaImage::from_fn(200, 200, |x, y| {
        let from = (f64::from(x) - 100.0).hypot(f64::from(y) - 100.0);
        Rgba([
            30,
            60,
            200,
            if from < 80.0 {
                255
            } else if from < 90.0 {
                128
            } else {
                0
            },
        ])
    })
    .into()
}

/// An opaque icon of flat colours with a hard edge.
fn icon() -> DynamicImage {
    RgbImage::from_fn(512, 512, |x, _| {
        Rgb(if x < 256 {
            [37, 99, 235]
        } else {
            [250, 250, 250]
        })
    })
    .into()
}

fn animated() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut gif = GifEncoder::new(&mut bytes);
    for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
        gif.encode_frame(Frame::new(RgbaImage::from_pixel(60, 60, Rgba(color))))
            .unwrap();
    }
    drop(gif);
    bytes
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn logos_icons_and_animations_still_look_right(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (mark, icon) = (mark(), icon());
    let first = RgbaImage::from_pixel(60, 60, Rgba([255, 0, 0, 255])).into();
    for (name, bytes, expected, mime, off) in [
        (
            "mark.png",
            encoded(&mark, ImageFormat::Png),
            &mark,
            "image/png",
            0,
        ),
        (
            "mark.webp",
            encoded(&mark, ImageFormat::WebP),
            &mark,
            "image/png",
            0,
        ),
        (
            "icon.png",
            encoded(&icon, ImageFormat::Png),
            &icon,
            "image/jpeg",
            8,
        ),
        ("wave.gif", animated(), &first, "image/png", 0),
    ] {
        let path = avatar(&app, &ana, name, &bytes).await;
        let mut sent = Vec::new();
        for made in [false, true] {
            if made {
                app.kernel.run_pending().await.unwrap();
            }
            let (headers, bytes) = seen(&app, &path).await;
            assert_eq!(headers["content-type"], mime, "{name}, made: {made}");
            let shown = image::load_from_memory(&bytes).unwrap();
            let apart = furthest(&shown, expected);
            assert!(apart <= off, "{name} is {apart} off, made: {made}");
            sent.push(bytes);
        }
        assert!(sent[0] == sent[1], "{name}: what stands in is the copy");
    }
}

/// A picture that can't be read has nothing to show, and says so to no
/// cache, since its copies may still come.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_picture_that_cant_be_made_yet_is_not_found_and_not_kept(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let broken = &photo(400, 300)[..700];
    let path = avatar(&app, &ana, "broken.jpg", broken).await;
    for size in SIZES {
        let (status, headers, bytes) = app.raw(&format!("{path}{size}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{size}");
        assert_eq!(headers["content-type"], "application/problem+json");
        assert_eq!(cache(&headers), "no-store", "{size}");
        assert!(!has(&bytes, PLACE));
    }
    app.kernel.run_pending().await.unwrap();
    assert_eq!(app.raw(&path).await.0, StatusCode::NOT_FOUND);

    // Nor is an upload sent whose copies are gone from its row.
    let path = avatar(&app, &ana, "beach.jpg", &photo(400, 300)).await;
    app.kernel.run_pending().await.unwrap();
    sqlx::query("UPDATE media SET variants = '{}' WHERE state = 'ready'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(app.raw(&path).await.0, StatusCode::NOT_FOUND);
}
