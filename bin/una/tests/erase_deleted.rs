//! What someone deleted goes for good once the site has kept it for as many
//! days as its setting says, with its files, and not before: not while a
//! report on it is open, nor an album for as long as a photo in it stays.
//! Every job runs twice.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use std::path::Path;
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

const DAY: Duration = Duration::from_hours(24);
/// Past the job's next run, and that of the one that deletes files.
const TWO_HOURS: Duration = Duration::from_hours(2);

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_modules(pool, modules::all(), |_| {}).await
}

async fn delete(app: &TestApp, who: &Member, path: &str) {
    let reply = app.delete(&format!("/api/v1/{path}"), &who.auth).await;
    assert_eq!(
        reply.status,
        StatusCode::NO_CONTENT,
        "{path}: {}",
        reply.body
    );
}

/// Lets time pass, an hour or two at its end for what expires in it, and
/// runs what came due. Everyone stays signed in.
async fn pass(app: &TestApp, by: Duration) {
    sqlx::query("UPDATE sessions SET expires_at = expires_at + $1")
        .bind(by + TWO_HOURS)
        .execute(app.state().db().rw())
        .await
        .unwrap();
    for by in [by, TWO_HOURS] {
        app.travel(by).await;
        app.kernel.run_pending().await.unwrap();
    }
}

/// Which of `ids` still have a row.
async fn left(pool: &PgPool, ids: &[&str]) -> Vec<bool> {
    let mut found = Vec::new();
    for id in ids {
        found.push(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM content WHERE id = $1)")
                .bind(id.parse::<i64>().unwrap())
                .fetch_one(pool)
                .await
                .unwrap(),
        );
    }
    found
}

async fn uploads(pool: &PgPool, who: &Member) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM media WHERE account_id = $1")
        .bind(who.account_id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The files under the app's media folder.
fn files(at: &Path) -> usize {
    std::fs::read_dir(at).map_or(0, |entries| {
        entries
            .map(|e| e.unwrap().path())
            .map(|p| if p.is_dir() { files(&p) } else { 1 })
            .sum()
    })
}

/// Reports an item, and answers the report's id.
async fn report(app: &TestApp, pool: &PgPool, who: &Member, id: &str) -> String {
    app.post(
        "/api/v1/reports",
        &who.auth,
        json!({ "subject_type": "content", "subject_id": id, "reason": "spam" }),
    )
    .await
    .assert_ok();
    sqlx::query_scalar::<_, i64>("SELECT id FROM reports WHERE target_id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(pool)
        .await
        .unwrap()
        .to_string()
}

async fn close(app: &TestApp, moderator: &Member, report: &str) {
    app.post(
        &format!("/api/v1/moderation/reports/{report}/resolve"),
        &moderator.auth,
        json!({ "action": "dismiss" }),
    )
    .await
    .assert_ok();
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_kind_goes_with_its_files_when_its_time_is_over(pool: PgPool) {
    let app = app(&pool).await;
    let config = app.state().config();
    let stored = Path::new(config.sections["media"]["local_path"].as_str().unwrap()).to_owned();
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let kinds = [
        (
            "posts",
            app.post_by(&ana)
                .with_cover()
                .with_pictures(1)
                .create()
                .await
                .id,
        ),
        ("events", app.event_by(&ana).with_cover().create().await.id),
        ("discussions", app.discussion_by(&ana).create().await.id),
        (
            "feed-posts",
            app.feed_post_by(&ana).with_pictures(2).create().await.id,
        ),
        (
            "albums",
            app.album_by(&ana).with_pictures(2).create().await.id,
        ),
        ("photos", app.photo_by(&ana).create().await.id),
        ("files", app.file_by(&ana).create().await.id),
    ];
    let kept = app.post_by(&ana).with_cover().create().await.id;
    let comment = app.comment_by(&bob, &kinds[0].1).create().await.id;
    app.kernel.run_pending().await.unwrap();
    let before = uploads(&pool, &ana).await;
    for (path, id) in &kinds {
        delete(&app, &ana, &format!("{path}/{id}")).await;
    }
    let mut ids: Vec<&str> = kinds.iter().map(|(_, id)| id.as_str()).collect();
    ids.push(&comment);

    pass(&app, 29 * DAY).await;
    assert!(left(&pool, &ids).await.iter().all(|left| *left));
    assert_eq!(uploads(&pool, &ana).await, before);

    pass(&app, DAY).await;
    assert!(left(&pool, &ids).await.iter().all(|left| !left));
    assert_eq!(left(&pool, &[&kept]).await, [true]);
    // The cover of the post that stays, and its file or files alone.
    assert_eq!(uploads(&pool, &ana).await, 1);
    delete(&app, &ana, &format!("posts/{kept}")).await;
    assert!(files(&stored) > 0);
    pass(&app, 31 * DAY).await;
    assert_eq!(uploads(&pool, &ana).await, 0);
    assert_eq!(files(&stored), 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_setting_says_how_long(pool: PgPool) {
    // Saved by a release that had no such setting: what was chosen stays.
    sqlx::query("INSERT INTO settings (key, value) VALUES ('social', '{\"max_selected\": 7}')")
        .execute(&pool)
        .await
        .unwrap();
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let studio = una_admin::StudioSettings {
        require_two_factor: false,
        ..Default::default()
    };
    let state = app.state();
    state.settings().update(state.db(), studio).await.unwrap();
    app.grant_studio(&ana, "owner").await;
    app.confirm(&ana).await;
    let uri = "/api/v1/admin/settings/social";
    let groups = app.get("/api/v1/admin/settings", &ana.auth).await;
    let groups = groups.assert_ok().as_array().unwrap();
    let social = groups.iter().find(|g| g["key"] == "social").unwrap();
    let mut settings = social["value"].clone();
    assert_eq!(settings["max_selected"], 7);
    // Studio draws its form from this.
    assert!(
        social["schema"].to_string().contains("deleted_items_days"),
        "{social}"
    );
    assert_eq!(settings["deleted_items_days"], 30);
    for days in [0, 366] {
        settings["deleted_items_days"] = json!(days);
        let refused = app.put(uri, &ana.auth, settings.clone()).await;
        refused.assert_problem(StatusCode::UNPROCESSABLE_ENTITY, "invalid_input");
    }
    settings["deleted_items_days"] = json!(2);
    app.put(uri, &ana.auth, settings).await.assert_ok();
    let post = app.post_by(&ana).create().await.id;
    delete(&app, &ana, &format!("posts/{post}")).await;
    pass(&app, DAY).await;
    assert_eq!(left(&pool, &[&post]).await, [true]);
    pass(&app, DAY).await;
    assert_eq!(left(&pool, &[&post]).await, [false]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_open_report_keeps_it_until_it_is_closed(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("eve").await,
    );
    app.grant(&eve, "moderator").await;
    let post = app.post_by(&ana).create().await.id;
    let talked = app.post_by(&ana).create().await.id;
    let on_talked = app.comment_by(&ana, &talked).create().await.id;
    let free = app.post_by(&ana).create().await.id;
    let comment = app.comment_by(&ana, &free).create().await.id;
    let reports = [
        report(&app, &pool, &bob, &post).await,
        report(&app, &pool, &bob, &on_talked).await,
        report(&app, &pool, &bob, &comment).await,
    ];
    for path in [
        format!("posts/{post}"),
        format!("posts/{talked}"),
        format!("comments/{comment}"),
    ] {
        delete(&app, &ana, &path).await;
    }
    let ids = [&*post, &*talked, &*on_talked, &*comment];
    pass(&app, 40 * DAY).await;
    assert_eq!(left(&pool, &ids).await, [true; 4]);
    for report in &reports {
        close(&app, &eve, report).await;
    }
    pass(&app, TWO_HOURS).await;
    assert_eq!(left(&pool, &ids).await, [false; 4]);
    assert_eq!(left(&pool, &[&free]).await, [true]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_stays_while_a_photo_in_it_does(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, eve) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("eve").await,
    );
    app.grant(&eve, "moderator").await;
    let album = app.album_by(&ana).with_pictures(2).create().await.id;
    let photos: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM file_items WHERE album_id = $1 ORDER BY id")
            .bind(album.parse::<i64>().unwrap())
            .fetch_all(&pool)
            .await
            .unwrap();
    let [first, second] = [photos[0].to_string(), photos[1].to_string()];
    let open = report(&app, &pool, &bob, &first).await;
    delete(&app, &ana, &format!("albums/{album}")).await;
    pass(&app, 40 * DAY).await;
    // The photo nobody reported goes; the one reported keeps the album.
    assert_eq!(
        left(&pool, &[&album, &first, &second]).await,
        [true, true, false]
    );
    let in_album: bool =
        sqlx::query_scalar("SELECT album_id IS NOT NULL FROM file_items WHERE id = $1")
            .bind(photos[0])
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(in_album);
    close(&app, &eve, &open).await;
    pass(&app, TWO_HOURS).await;
    assert_eq!(left(&pool, &[&album, &first]).await, [false, false]);
}

/// A deleted comment goes; one that has answers stays without its words,
/// as it was, for as long as they do.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleted_comments_go_and_placeholders_stay(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let post = app.post_by(&ana).create().await.id;
    let alone = app.comment_by(&bob, &post).create().await.id;
    let answered = app.comment_by(&bob, &post).create().await.id;
    let answer = app
        .comment_by(&ana, &post)
        .in_reply_to(&answered)
        .create()
        .await
        .id;
    for id in [&alone, &answered] {
        delete(&app, &bob, &format!("comments/{id}")).await;
    }
    let shown = async || {
        let list = app
            .get(&format!("/api/v1/content/{post}/comments"), &ana.auth)
            .await;
        list.assert_ok()["items"].as_array().unwrap().len()
    };
    let before = shown().await;
    pass(&app, 40 * DAY).await;
    assert_eq!(
        left(&pool, &[&post, &alone, &answered, &answer]).await,
        [true, false, true, true]
    );
    assert_eq!(shown().await, before);
}

/// What was deleted before the database said when is kept as long from the
/// first run, and something brought back is no longer on its way out.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn earlier_deletions_are_kept_as_long(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let earlier = app.post_by(&ana).create().await.id;
    let back = app.post_by(&ana).create().await.id;
    for id in [&earlier, &back] {
        delete(&app, &ana, &format!("posts/{id}")).await;
    }
    sqlx::query("UPDATE content SET deleted_at = NULL, updated_at = now() - interval '1 year' WHERE id = $1")
        .bind(earlier.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    pass(&app, 20 * DAY).await;
    sqlx::query("UPDATE content SET state = 'published' WHERE id = $1")
        .bind(back.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    pass(&app, 9 * DAY).await;
    assert_eq!(left(&pool, &[&earlier, &back]).await, [true, true]);
    pass(&app, 22 * DAY).await;
    assert_eq!(left(&pool, &[&earlier, &back]).await, [false, true]);
}

/// A deleted message in a thread goes with its uploads and all it ever
/// said, and its place stays for the reply under it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleted_messages_go_and_their_places_stay(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let group = app.group_by(&ana).create().await.id;
    let channel = json!({ "context_id": group, "slug": "general", "name": "General" });
    let said = async |path: String, body: Value| {
        let reply = app.post(&format!("/api/v1/{path}"), &ana.auth, body).await;
        reply.assert_status(StatusCode::CREATED);
        reply.body["id"].as_str().unwrap().to_owned()
    };
    let channel = said("threads/channels".into(), channel).await;
    let picture = app.media(&ana).await.id;
    let first = said(
        format!("threads/channels/{channel}/messages"),
        json!({ "body_html": "<p>first</p>", "media_ids": [picture] }),
    )
    .await;
    let answer = said(
        format!("threads/messages/{first}/replies"),
        json!({ "body_html": "<p>answer</p>" }),
    )
    .await;
    delete(&app, &ana, &format!("threads/messages/{first}")).await;
    pass(&app, 31 * DAY).await;
    assert_eq!(left(&pool, &[&first, &answer]).await, [false, true]);
    assert_eq!(uploads(&pool, &ana).await, 0);
    let words: Vec<String> = sqlx::query_scalar("SELECT body_text FROM thread_revisions")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(words, ["answer"]);
    let list = app
        .get(
            &format!("/api/v1/threads/channels/{channel}/messages"),
            &ana.auth,
        )
        .await;
    let place = &list.assert_page_len(1)[0];
    assert_eq!(place["id"], json!(first));
    assert_eq!(
        (&place["message"], &place["replies"]),
        (&Value::Null, &json!(1))
    );
}

/// The storage limit doesn't count what is on its way out, once, and counts
/// an upload something else still shows.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleted_files_dont_count_against_the_limit(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query("UPDATE roles SET storage_files = 2 WHERE key = 'member'")
        .execute(&pool)
        .await
        .unwrap();
    app.state()
        .ext::<una_acl::Acl>()
        .reload(app.state().db())
        .await
        .unwrap();
    let (shared, alone) = (app.media(&ana).await.id, app.media(&ana).await.id);
    app.kernel.run_pending().await.unwrap();
    app.put(
        &format!("/api/v1/profiles/{}/avatar", ana.profile_id),
        &ana.auth,
        json!({ "media_id": shared }),
    )
    .await
    .assert_ok();
    let post = app
        .post_by(&ana)
        .attach(&shared)
        .attach(&alone)
        .create()
        .await
        .id;
    let upload = async || {
        let reply = app.upload(&ana.auth, "more.pdf", b"%PDF-1.4 more").await;
        (reply.status, reply.code().map(str::to_owned))
    };
    let full = (StatusCode::FORBIDDEN, Some("storage_full".to_owned()));
    assert_eq!(upload().await, full);
    delete(&app, &ana, &format!("posts/{post}")).await;
    // Room for the one file that went; the avatar still counts.
    assert_eq!(upload().await, (StatusCode::CREATED, None));
    assert_eq!(upload().await, full);
    // Erasing it makes no room a second time.
    let files = async || -> i32 {
        sqlx::query_scalar("SELECT files FROM account_storage WHERE account_id = $1")
            .bind(ana.account_id.get())
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    assert_eq!(files().await, 3);
    sqlx::query("UPDATE media SET expires_at = NULL WHERE account_id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    pass(&app, 40 * DAY).await;
    assert_eq!(files().await, 2);
    assert_eq!(upload().await, full);
}

/// An event's talk is deleted before the event is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_event_goes_after_its_talk(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let event = app.event_by(&ana).create().await.id;
    app.put(
        &format!("/api/v1/events/{event}/conversation"),
        &ana.auth,
        json!({}),
    )
    .await
    .assert_ok();
    delete(&app, &ana, &format!("events/{event}")).await;
    pass(&app, 40 * DAY).await;
    pass(&app, TWO_HOURS).await;
    assert_eq!(left(&pool, &[&event]).await, [false]);
    let talks: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversations WHERE event_id IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(talks, 0);
}
