//! An album taken down through a report takes its photos and videos with
//! it, as deleting it through its own route does; and changes to an album
//! at the same moment.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp, blocked, racing};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        &racing(pool),
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_timeline::TimelineModule),
            Arc::new(una_files::PhotosModule),
            Arc::new(una_files::VideosModule),
            Arc::new(una_albums::AlbumsModule),
        ],
    )
    .await
}

fn jpeg() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(32, 32, image::Rgb([10, 100, 200]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

/// Enough of an MP4 for the type sniffer.
fn mp4() -> Vec<u8> {
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypisom\0\0\x02\0isomiso2");
    bytes.extend_from_slice(&[0; 64]);
    bytes
}

/// An album's id, and the paths of its two photos.
async fn album(app: &TestApp, author: &Member) -> (String, Vec<String>) {
    album_in(app, author, None).await
}

async fn album_in(app: &TestApp, author: &Member, group: Option<&str>) -> (String, Vec<String>) {
    let mut media = Vec::new();
    for name in ["one.jpg", "two.jpg"] {
        let uploaded = app.upload(&author.auth, name, &jpeg()).await;
        uploaded.assert_status(StatusCode::CREATED);
        media.push(uploaded.body["id"].clone());
    }
    let created = app
        .post(
            "/api/v1/albums",
            &author.auth,
            json!({ "title": "Trip", "media_ids": media, "context_id": group }),
        )
        .await;
    created.assert_status(StatusCode::CREATED);
    let id = created.body["id"].as_str().unwrap().to_owned();
    let items = app
        .get(&format!("/api/v1/albums/{id}/items"), &author.auth)
        .await;
    let photos = items
        .assert_page_len(2)
        .iter()
        .map(|p| format!("/api/v1/photos/{}", p["id"].as_str().unwrap()))
        .collect();
    (id, photos)
}

/// Reports the album as `reporter`; answers the path that resolves it.
async fn report(app: &TestApp, pool: &PgPool, reporter: &Member, album: &str) -> String {
    app.post(
        &format!("/api/v1/content/{album}/report"),
        &reporter.auth,
        json!({ "reason": "spam" }),
    )
    .await
    .assert_status(StatusCode::ACCEPTED);
    let report: i64 = sqlx::query_scalar("SELECT id FROM reports WHERE target_id = $1")
        .bind(album.parse::<i64>().unwrap())
        .fetch_one(pool)
        .await
        .unwrap();
    format!("/api/v1/moderation/reports/{report}/resolve")
}

async fn statuses(app: &TestApp, paths: &[String], auth: &Auth) -> Vec<StatusCode> {
    let mut statuses = Vec::new();
    for path in paths {
        statuses.push(app.get(path, auth).await.status);
    }
    statuses
}

const SHOWN: [StatusCode; 2] = [StatusCode::OK; 2];
const GONE: [StatusCode; 2] = [StatusCode::NOT_FOUND; 2];

/// Resolves a report of an album with `action`, and answers what its
/// author and a moderator then get for its photos.
async fn taken_down(pool: &PgPool, action: &str) -> (Vec<StatusCode>, Vec<StatusCode>) {
    let app = app(pool).await;
    let (ana, bob, moderator) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moderator, "moderator").await;
    let (reported, photos) = album(&app, &ana).await;
    let (_, others) = album(&app, &ana).await;
    let resolve = report(&app, pool, &bob, &reported).await;
    let action = json!({ "action": action });

    app.post(&resolve, &bob.auth, action.clone())
        .await
        .assert_problem(StatusCode::FORBIDDEN, "permission_denied");
    assert_eq!(statuses(&app, &photos, &bob.auth).await, SHOWN);

    app.post(&resolve, &moderator.auth, action)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    for viewer in [&bob.auth, &Auth::None] {
        assert_eq!(statuses(&app, &photos, viewer).await, GONE);
        assert_eq!(statuses(&app, &others, viewer).await, SHOWN);
    }
    (
        statuses(&app, &photos, &ana.auth).await,
        statuses(&app, &photos, &moderator.auth).await,
    )
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_deleted_through_a_report_takes_its_photos_along(pool: PgPool) {
    let (author, moderator) = taken_down(&pool, "delete").await;
    assert_eq!((&author[..], &moderator[..]), (&GONE[..], &GONE[..]));
}

/// Rejected, not deleted: its author keeps the photos, and staff who see
/// what is unpublished still do.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_rejected_through_a_report_hides_its_photos(pool: PgPool) {
    let (author, moderator) = taken_down(&pool, "reject").await;
    assert_eq!((&author[..], &moderator[..]), (&SHOWN[..], &SHOWN[..]));
}

/// So with one refused in the queue, also the photo a moderator approved by
/// itself before: none waits there any longer, to be shown without its album.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_refused_in_the_queue_takes_its_photos_along(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moderator) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moderator, "moderator").await;
    hold_new_albums(&app, true).await;
    let (refused, photos) = album(&app, &ana).await;
    let (waiting, _) = album(&app, &ana).await;
    let approved = photos[1].rsplit('/').next().unwrap();
    app.post(
        &format!("/api/v1/moderation/content/{approved}"),
        &moderator.auth,
        json!({ "decision": "approve" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    app.post(
        &format!("/api/v1/moderation/content/{refused}"),
        &moderator.auth,
        json!({ "decision": "reject" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    let left: Vec<(Option<i64>, String)> = sqlx::query_as(
        "SELECT f.album_id, c.moderation::text FROM content c JOIN file_items f ON f.id = c.id
         ORDER BY c.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let of = |album: &str, moderation: &str| (Some(album.parse().unwrap()), moderation.to_owned());
    assert_eq!(
        left,
        [
            of(&refused, "rejected"),
            of(&refused, "rejected"),
            of(&waiting, "pending"),
            of(&waiting, "pending"),
        ]
    );
    let photo = photos[0].rsplit('/').next().unwrap();
    app.post(
        &format!("/api/v1/moderation/content/{photo}"),
        &moderator.auth,
        json!({ "decision": "approve" }),
    )
    .await
    .assert_problem(StatusCode::CONFLICT, "not_pending");
    assert_eq!(statuses(&app, &photos, &Auth::None).await, GONE);
    assert_eq!(statuses(&app, &photos, &ana.auth).await, SHOWN);
}

/// Whether new albums wait for a moderator.
async fn hold_new_albums(app: &TestApp, held: bool) {
    let settings = una_albums::AlbumsSettings {
        moderate_new_albums: held,
        ..una_albums::AlbumsSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
}

/// A photo its author had taken out of the album before stays as it was.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_photo_deleted_before_isnt_changed_again(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moderator) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moderator, "moderator").await;
    let (reported, photos) = album(&app, &ana).await;
    app.delete(&photos[0], &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let first: i64 = photos[0].rsplit('/').next().unwrap().parse().unwrap();
    let changed = async || -> String {
        sqlx::query_scalar("SELECT updated_at::text FROM content WHERE id = $1")
            .bind(first)
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let before = changed().await;
    let resolve = report(&app, &pool, &bob, &reported).await;
    app.post(&resolve, &moderator.auth, json!({ "action": "delete" }))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(changed().await, before);
    assert_eq!(statuses(&app, &photos, &bob.auth).await, GONE);
}

/// Photos added while a moderator takes the album down go the way of those
/// in it: the addition waits for the takedown, and then sees it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn photos_added_during_a_takedown_dont_outlive_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moderator) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moderator, "moderator").await;
    for (action, answer) in [
        ("delete", StatusCode::NOT_FOUND),
        ("reject", StatusCode::CREATED),
    ] {
        let (reported, photos) = album(&app, &ana).await;
        let resolve = report(&app, &pool, &bob, &reported).await;
        let uploaded = app.upload(&ana.auth, "late.jpg", &jpeg()).await;
        let add = json!({ "media_ids": [uploaded.body["id"]] });

        // The takedown stops at the album's first photo, with the album's
        // own row changed, until the addition waits for that row.
        let first: i64 = photos[0].rsplit('/').next().unwrap().parse().unwrap();
        let mut gate = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM content WHERE id = $1 FOR UPDATE")
            .bind(first)
            .execute(&mut *gate)
            .await
            .unwrap();
        let path = format!("/api/v1/albums/{reported}/items");
        let (taken, added) = futures::join!(
            app.post(&resolve, &moderator.auth, json!({ "action": action })),
            async {
                blocked(&mut gate, 1).await;
                let release = async {
                    blocked(&mut gate, 2).await;
                    gate.commit().await.unwrap();
                };
                futures::join!(app.post(&path, &ana.auth, add), release).0
            }
        );
        taken.assert_status(StatusCode::NO_CONTENT);
        added.assert_status(answer);
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM file_items WHERE album_id = $1")
            .bind(reported.parse::<i64>().unwrap())
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(ids.len(), if answer == StatusCode::CREATED { 3 } else { 2 });
        for id in ids {
            app.get(&format!("/api/v1/photos/{id}"), &bob.auth)
                .await
                .assert_status(StatusCode::NOT_FOUND);
        }
    }
}

/// Holds `id`'s shared row until `first` waits for it and then `second`
/// waits too, and lets both go on.
async fn overlap<A: Future, B: Future>(
    pool: &PgPool,
    id: &str,
    first: A,
    second: B,
) -> (A::Output, B::Output) {
    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM content WHERE id = $1 FOR UPDATE")
        .bind(id.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    futures::join!(first, async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(second, release).0
    })
}

/// An edit and a delete, or an addition, of one album at once take its
/// shared row first: the later waits its turn and holds nothing meanwhile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_edited_while_it_is_deleted_or_added_to_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let edit = json!({ "title": "Trip, again" });
    for added in [false, true] {
        let (id, _) = album(&app, &ana).await;
        let path = format!("/api/v1/albums/{id}");
        let edit = app.patch(&path, &ana.auth, edit.clone());
        if added {
            let uploaded = app.upload(&ana.auth, "late.jpg", &jpeg()).await;
            let items = format!("{path}/items");
            let add = app.post(
                &items,
                &ana.auth,
                json!({ "media_ids": [uploaded.body["id"]] }),
            );
            let (added, edited) = overlap(&pool, &id, add, edit).await;
            added.assert_status(StatusCode::CREATED);
            assert_eq!(edited.assert_ok()["title"], "Trip, again");
        } else {
            let (deleted, edited) = overlap(&pool, &id, app.delete(&path, &ana.auth), edit).await;
            deleted.assert_status(StatusCode::NO_CONTENT);
            edited.assert_status(StatusCode::NOT_FOUND);
        }
    }
}

/// Holds the prebuilt document of `album`, which a change to the album, or to
/// a photo in it, gives a new version, until `first` waits for it and
/// `second` waits too, and lets both go on.
async fn at_the_document<A: Future, B: Future>(
    pool: &PgPool,
    album: &str,
    first: A,
    second: B,
) -> (A::Output, B::Output) {
    let mut gate = pool.begin().await.unwrap();
    let held = sqlx::query("SELECT 1 FROM content_docs WHERE content_id = $1 FOR UPDATE")
        .bind(album.parse::<i64>().unwrap())
        .execute(&mut *gate)
        .await
        .unwrap();
    assert_eq!(held.rows_affected(), 1);
    futures::join!(first, async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(second, release).0
    })
}

/// A photo changes after its album: whatever changes one photo while the
/// album goes waits for the album, and holds nothing meanwhile.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_photo_deleted_while_its_album_is_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (id, photos) = album(&app, &ana).await;
    let path = format!("/api/v1/albums/{id}");
    let (whole, one) = at_the_document(
        &pool,
        &id,
        app.delete(&path, &ana.auth),
        app.delete(&photos[1], &ana.auth),
    )
    .await;
    assert_eq!(
        (whole.status, one.status),
        (StatusCode::NO_CONTENT, StatusCode::NO_CONTENT)
    );
    assert_eq!(statuses(&app, &photos, &ana.auth).await, GONE);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_photos_report_resolved_while_its_album_goes_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, moe) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("moe").await,
    );
    app.grant(&moe, "moderator").await;
    for action in ["reject", "delete"] {
        let (id, photos) = album(&app, &ana).await;
        let photo = photos[1].rsplit('/').next().unwrap();
        let resolve = report(&app, &pool, &bob, photo).await;
        let path = format!("/api/v1/albums/{id}");
        let (whole, one) = at_the_document(
            &pool,
            &id,
            app.delete(&path, &ana.auth),
            app.post(&resolve, &moe.auth, json!({ "action": action })),
        )
        .await;
        whole.assert_status(StatusCode::NO_CONTENT);
        // As for any photo that is gone: its report can only be dismissed.
        one.assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
        app.post(&resolve, &moe.auth, json!({ "action": "dismiss" }))
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_photo_approved_while_its_album_is_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moe, mia) = (
        app.member("ana").await,
        app.member("moe").await,
        app.member("mia").await,
    );
    for moderator in [&moe, &mia] {
        app.grant(moderator, "moderator").await;
    }
    hold_new_albums(&app, true).await;
    let (id, photos) = album(&app, &ana).await;
    let photo = photos[1].rsplit('/').next().unwrap();
    let approve = json!({ "decision": "approve" });
    let (of_album, of_photo) = (
        format!("/api/v1/moderation/content/{id}"),
        format!("/api/v1/moderation/content/{photo}"),
    );
    let (whole, one) = at_the_document(
        &pool,
        &id,
        app.post(&of_album, &moe.auth, approve.clone()),
        app.post(&of_photo, &mia.auth, approve),
    )
    .await;
    whole.assert_status(StatusCode::NO_CONTENT);
    one.assert_problem(StatusCode::CONFLICT, "not_pending");
    assert_eq!(statuses(&app, &photos, &Auth::None).await, SHOWN);
}

/// An edit the spam check holds for review changes the photo's shared row as
/// a moderator would.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_photos_edit_held_for_review_while_its_album_goes_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let settings = una_social::SpamSettings {
        blocked_words: vec!["cheap pills".into()],
        ..una_social::SpamSettings::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
    let (id, photos) = album(&app, &ana).await;
    let path = format!("/api/v1/albums/{id}");
    let (whole, edited) = at_the_document(
        &pool,
        &id,
        app.delete(&path, &ana.auth),
        app.patch(
            &photos[1],
            &ana.auth,
            json!({ "text_html": "<p>Buy cheap pills</p>" }),
        ),
    )
    .await;
    whole.assert_status(StatusCode::NO_CONTENT);
    edited.assert_status(StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_video_processed_while_its_album_goes_waits_its_turn(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for ready in [true, false] {
        let (id, _) = album(&app, &ana).await;
        let uploaded = app.upload(&ana.auth, "clip.mp4", &mp4()).await;
        let added = app
            .post(
                &format!("/api/v1/albums/{id}/items"),
                &ana.auth,
                json!({ "media_ids": [uploaded.body["id"]] }),
            )
            .await;
        added.assert_status(StatusCode::CREATED);
        let video: i64 = added.body[0]["id"].as_str().unwrap().parse().unwrap();
        // Whatever this machine makes of the clip, it is told of it now.
        app.kernel.run_pending().await.unwrap();
        sqlx::query("UPDATE content SET state = 'processing' WHERE id = $1")
            .bind(video)
            .execute(&pool)
            .await
            .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let processed = una_media::events::VideoProcessed {
            media_id: uploaded.body["id"].as_str().unwrap().parse().unwrap(),
            content_id: Some(una_core::Id::from_raw(video)),
            ready,
        };
        una_kernel::publish(&mut conn, app.state().ids(), &processed)
            .await
            .unwrap();
        drop(conn);
        let path = format!("/api/v1/albums/{id}");
        let (whole, ran) = at_the_document(
            &pool,
            &id,
            app.delete(&path, &ana.auth),
            app.kernel.run_pending(),
        )
        .await;
        whole.assert_status(StatusCode::NO_CONTENT);
        ran.unwrap();
        let failed: Vec<Option<String>> =
            sqlx::query_scalar("SELECT last_error FROM jobs WHERE last_error IS NOT NULL")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(failed, []);
        let state: String = sqlx::query_scalar("SELECT state::text FROM content WHERE id = $1")
            .bind(video)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(state, "deleted");
    }
}

/// One account adds a photo and a video to one album, and a video and a
/// photo to another: the two count against both quotas in the same order,
/// so neither waits for the other in a circle.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn photos_and_videos_added_to_two_albums_at_once_all_go_in(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let mut adds = Vec::new();
    for (at, names) in [["1.jpg", "1.mp4"], ["2.mp4", "2.jpg"], ["3.jpg", "3.mp4"]]
        .iter()
        .enumerate()
    {
        let (id, _) = album(&app, &ana).await;
        let mut media = Vec::new();
        for name in names {
            let bytes = if name.ends_with("jpg") { jpeg() } else { mp4() };
            let uploaded = app.upload(&ana.auth, &format!("{at}{name}"), &bytes).await;
            uploaded.assert_status(StatusCode::CREATED);
            media.push(uploaded.body["id"].clone());
        }
        adds.push((
            format!("/api/v1/albums/{id}/items"),
            json!({ "media_ids": media }),
        ));
    }
    let add = async |(path, body): (String, serde_json::Value)| {
        app.post(&path, &ana.auth, body).await.status
    };
    // Both quotas have been counted against before.
    assert_eq!(add(adds.pop().unwrap()).await, StatusCode::CREATED);

    let mut gate = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM permission_usage WHERE permission = 'photos.create' FOR UPDATE")
        .execute(&mut *gate)
        .await
        .unwrap();
    let second = adds.pop().unwrap();
    let both = futures::join!(add(adds.pop().unwrap()), async {
        blocked(&mut gate, 1).await;
        let release = async {
            blocked(&mut gate, 2).await;
            gate.commit().await.unwrap();
        };
        futures::join!(add(second), release).0
    });
    assert_eq!(both, (StatusCode::CREATED, StatusCode::CREATED));
}

/// The album and its photos are all being deleted, by their author's erasure
/// or with the group they are in, when the author deletes a photo, or the
/// album, by hand. One that holds a photo wants no album then, nor its
/// document while someone who has that wants the photo.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_and_its_photos_go_in_one_order_whoever_deletes_them(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for (n, (with_group, whole, held)) in [
        (false, false, 0),
        (false, false, 1),
        (false, true, 0),
        (false, true, 1),
        (true, false, 0),
        (true, false, 1),
        (true, true, 0),
        (true, true, 1),
    ]
    .into_iter()
    .enumerate()
    {
        let group = app
            .post(
                "/api/v1/groups",
                &ana.auth,
                json!({ "display_name": format!("Club {n}") }),
            )
            .await;
        group.assert_status(StatusCode::CREATED);
        let group = group.body["id"].as_str().unwrap().to_owned();
        let (id, photos) = album_in(&app, &ana, Some(&group)).await;
        app.kernel.run_pending().await.unwrap();

        // The table has the album after its photos, as it has any row changed
        // since it was written.
        sqlx::query("UPDATE content SET updated_at = now() WHERE id = $1")
            .bind(id.parse::<i64>().unwrap())
            .execute(&pool)
            .await
            .unwrap();

        // The deletion of them all stops at one photo, and whoever deletes
        // by hand comes to the other.
        let photo = |at: usize| -> i64 { photos[at].rsplit('/').next().unwrap().parse().unwrap() };
        let mut gate = pool.begin().await.unwrap();
        sqlx::query("SELECT 1 FROM content WHERE id = $1 FOR UPDATE")
            .bind(photo(held))
            .execute(&mut *gate)
            .await
            .unwrap();
        let path = if whole {
            format!("/api/v1/albums/{id}")
        } else {
            photos[1 - held].clone()
        };
        let (kind, payload) = if with_group {
            sqlx::query("UPDATE profiles SET status = 'deleted' WHERE id = $1")
                .bind(group.parse::<i64>().unwrap())
                .execute(&pool)
                .await
                .unwrap();
            ("groups.delete", json!({ "group_id": group }))
        } else {
            (
                "social.erase_profile",
                json!({ "profile_id": ana.profile_id, "content": true }),
            )
        };
        sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, $2, $3)")
            .bind(n as i64 + 1)
            .bind(kind)
            .bind(payload)
            .execute(&pool)
            .await
            .unwrap();
        let (ran, by_hand) = futures::join!(app.kernel.run_pending(), async {
            blocked(&mut gate, 1).await;
            let mut request = std::pin::pin!(app.delete(&path, &ana.auth));
            // It needn't wait for the others; if it does, all are let go on.
            let answer = tokio::select! {
                answer = &mut request => Some(answer),
                () = blocked(&mut gate, 2) => None,
            };
            gate.commit().await.unwrap();
            match answer {
                Some(answer) => answer,
                None => request.await,
            }
        });
        ran.unwrap();
        let case = (with_group, whole, held);
        assert!(
            [StatusCode::NO_CONTENT, StatusCode::NOT_FOUND].contains(&by_hand.status),
            "{case:?}: {}",
            by_hand.body
        );
        let failed: Vec<Option<String>> =
            sqlx::query_scalar("SELECT last_error FROM jobs WHERE last_error IS NOT NULL")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(failed, [], "{case:?}");
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0, "{case:?}");
    }
}

/// A change to a whole album while something else changes many of its photos,
/// which takes them in the order of their ids: it takes them in that order
/// too, whatever order it finds them in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_to_an_album_takes_its_photos_in_order(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let moderator = app.member("moe").await;
    app.grant(&moderator, "moderator").await;
    for change in ["edit", "reject", "delete", "approve", "refuse"] {
        let waits = ["approve", "refuse"].contains(&change);
        hold_new_albums(&app, waits).await;
        let (id, photos) = album(&app, &ana).await;
        let resolve = if waits {
            String::new()
        } else {
            report(&app, &pool, &bob, &id).await
        };
        let mut ids: Vec<i64> = photos
            .iter()
            .map(|p| p.rsplit('/').next().unwrap().parse().unwrap())
            .collect();
        ids.sort_unstable();
        // The table, and the album's index of its photos, have the first one
        // last, as they have any row changed since it was written.
        for moved in [
            "UPDATE content SET updated_at = now() WHERE id = $1 AND $2 > 0",
            "UPDATE file_items SET album_id = NULL WHERE id = $1 AND album_id = $2",
            "UPDATE file_items SET album_id = $2 WHERE id = $1",
        ] {
            let moved = sqlx::query(moved).bind(ids[0]);
            let moved = moved.bind(id.parse::<i64>().unwrap());
            assert_eq!(moved.execute(&pool).await.unwrap().rows_affected(), 1);
        }
        let other = async {
            let mut tx = pool.begin().await.unwrap();
            let held = una_content::hold_all(&mut tx, &ids).await;
            tx.commit().await.unwrap();
            held
        };
        let path = format!("/api/v1/albums/{id}");
        let changed = async {
            match change {
                "edit" => {
                    let edit = json!({ "audience": "members" });
                    app.patch(&path, &ana.auth, edit).await
                }
                "approve" | "refuse" => {
                    let decision = if change == "approve" {
                        "approve"
                    } else {
                        "reject"
                    };
                    let queued = format!("/api/v1/moderation/content/{id}");
                    let decided = json!({ "decision": decision });
                    app.post(&queued, &moderator.auth, decided).await
                }
                _ => {
                    let action = json!({ "action": change });
                    app.post(&resolve, &moderator.auth, action).await
                }
            }
        };
        let (other, changed) = overlap(&pool, &ids[0].to_string(), other, changed).await;
        assert!(changed.status.is_success(), "{change}: {}", changed.body);
        other.unwrap();
    }
}
