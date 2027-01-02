//! Imports a real UNA database when `UNA_IMPORT_SOURCE` names one, for
//! example the UNA docker stack's `mysql://una:una@localhost:3306/una`.
//! Without it these tests pass without doing anything.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;
use std::sync::Arc;

use axum::http::StatusCode;
use sqlx::PgPool;
use una_importer::map::Entity;
use una_importer::{Counts, Options, Report};
use una_testkit::{Auth, TestApp};

fn source() -> Option<String> {
    std::env::var("UNA_IMPORT_SOURCE")
        .ok()
        .filter(|s| !s.is_empty())
}

async fn app(pool: &PgPool) -> TestApp {
    // Its kind of notification has no in-app channel.
    app_with(pool, Arc::new(una_messages::MessagesModule)).await
}

/// The test app with `messages` as its messages module.
async fn app_with(pool: &PgPool, messages: Arc<dyn una_kernel::Module>) -> TestApp {
    TestApp::new(pool, modules(messages)).await
}

/// The modules of the test app.
fn modules(messages: Arc<dyn una_kernel::Module>) -> Vec<Arc<dyn una_kernel::Module>> {
    vec![
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_fields::FieldsModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_search::SearchModule),
        Arc::new(una_groups::GroupsModule),
        Arc::new(una_posts::PostsModule),
        Arc::new(una_discussions::DiscussionsModule),
        Arc::new(una_timeline::TimelineModule),
        Arc::new(una_files::PhotosModule),
        Arc::new(una_files::VideosModule),
        Arc::new(una_files::FilesModule),
        Arc::new(una_albums::AlbumsModule),
        Arc::new(una_events::EventsModule),
        messages,
        // The profile forms are served by layout, which needs admin.
        Arc::new(una_admin::AdminModule),
        Arc::new(una_layout::LayoutModule),
    ]
}

async fn import(app: &TestApp, source: &str, full: bool) -> Report {
    let options = Options {
        source: source.to_owned(),
        full,
        files: std::env::var_os("UNA_IMPORT_FILES").map(Into::into),
    };
    una_importer::run(app.state(), &options).await.unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_row_is_imported_or_explained(pool: PgPool) {
    let Some(source) = source() else {
        eprintln!("UNA_IMPORT_SOURCE not set; skipping");
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;
    eprintln!("{report}");
    if std::env::var("UNA_IMPORT_FIXTURE").as_deref() == Ok("1") {
        // tests/fixture has rows for everything but these: it has no
        // invitations module.
        let mut empty = vec!["invite", "invite_request"];
        if std::env::var_os("UNA_IMPORT_FILES").is_none() {
            // Without storage/ the uploaded files, and so their items, are
            // skipped. The video is an embed and needs no file.
            empty.extend([
                "photo",
                "file",
                "album_media",
                "photo_activity",
                "file_activity",
                "photo_comment",
                "file_comment",
                "album_media_comment",
                // The files of profiles and items come when it is given.
                "profile_picture",
                "profile_cover",
                "post_cover",
                "post_attachment",
                "discussion_attachment",
                "feed_post_attachment",
                "embedded_picture",
                "event_cover",
                "event_picture",
                "message_file",
                "convo_file",
            ]);
        }
        for (name, counts) in &report.entities {
            if empty.contains(name) {
                assert_eq!(counts.imported, 0, "{name} should be empty: {counts:?}");
            } else {
                assert!(counts.imported > 0, "{name} imported nothing: {counts:?}");
            }
        }
        assert!(!report.skipped_events.is_empty(), "{report}");
    }
    for (name, counts) in &report.entities {
        if counts.source_total == 0 {
            continue;
        }
        let skipped: u64 = counts.skipped.values().sum();
        assert_eq!(
            counts.imported_total + skipped as i64,
            counts.source_total,
            "{name}: {counts:?}"
        );
    }
    // No notification or email goes out for imported content.
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
    assert!(app.emails().await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn running_again_changes_nothing(pool: PgPool) {
    let Some(source) = source() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let snapshot = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT (SELECT count(*) FROM accounts) || '/' || (SELECT count(*) FROM profiles) || '/' ||
                    (SELECT count(*) FROM content) || '/' || (SELECT count(*) FROM activities) || '/' ||
                    (SELECT count(*) FROM follows) || '/' || (SELECT count(*) FROM reactions) || '/' ||
                    (SELECT coalesce(sum(comments), 0) FROM content_stats)",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let first = snapshot().await;
    import(&app, &source, false).await;
    assert_eq!(snapshot().await, first);
    let full = import(&app, &source, true).await;
    assert_eq!(snapshot().await, first);
    assert!(full.entities.values().all(|c| c.removed == 0), "{full:?}");
}

/// UNA names a profile's page by the row of the module's table
/// (`view-persons-profile&id=<bx_persons_data.id>`), not by its profile: the
/// importer keeps that id beside the profile, under
/// `una_web::profile_url_entity`, so the old address redirects. A second run
/// writes none of them again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unas_profile_page_ids_are_kept_for_redirects(pool: PgPool) {
    let Some(source) = source() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let mysql = sqlx::MySqlPool::connect(&source).await.unwrap();
    let expected: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT type, CAST(content_id AS SIGNED), CAST(id AS SIGNED) FROM sys_profiles
         WHERE type IN ('bx_persons', 'bx_organizations', 'bx_groups') ORDER BY type, content_id",
    )
    .fetch_all(&mysql)
    .await
    .unwrap();
    assert!(!expected.is_empty());
    let kept = || async {
        sqlx::query_as::<_, (String, i64, i64, String)>(
            "SELECT u.entity, u.legacy_id, p.legacy_id, u.xmin::text FROM import_ids u
             JOIN import_ids p ON p.entity = 'profile' AND p.id = u.id
             WHERE u.entity LIKE 'profile\\_url:%' ORDER BY u.entity, u.legacy_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let first = kept().await;
    let found: Vec<(String, i64, i64)> = first
        .iter()
        .map(|(entity, content, profile, _)| {
            (
                entity.trim_start_matches("profile_url:").to_owned(),
                *content,
                *profile,
            )
        })
        .collect();
    // Every person, organization and group that was imported (one person
    // of the fixture has no account, and isn't).
    let imported: Vec<i64> =
        sqlx::query_scalar("SELECT legacy_id FROM import_ids WHERE entity = 'profile'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let expected: Vec<(String, i64, i64)> = expected
        .into_iter()
        .filter(|(_, _, profile)| imported.contains(profile))
        .collect();
    assert!(expected.len() >= 10, "{expected:?}");
    assert_eq!(found, expected);
    assert_eq!(
        una_web::profile_url_entity("bx_persons"),
        "profile_url:bx_persons"
    );
    import(&app, &source, false).await;
    assert_eq!(kept().await, first, "a second run rewrote them");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_see_what_unas_guests_saw(pool: PgPool) {
    let Some(source) = source() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let mysql = sqlx::MySqlPool::connect(&source).await.unwrap();
    let public: Vec<String> = sqlx::query_scalar(
        "SELECT p.title FROM bx_posts_posts p JOIN sys_profiles a ON a.id = ABS(p.author)
         WHERE p.status = 'active' AND p.status_admin = 'active' AND p.allow_view_to = '3'
         ORDER BY p.title",
    )
    .fetch_all(&mysql)
    .await
    .unwrap();
    let reply = app.get("/api/v1/posts?limit=100", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let mut seen: Vec<String> = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["title"].as_str().unwrap().to_owned())
        .collect();
    seen.sort();
    assert_eq!(seen, public);
}

/// With `UNA_IMPORT_FILES` set too: every imported photo, video, file and
/// album media item serves its file, and album media are in their album.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn media_items_bring_their_files(pool: PgPool) {
    let (Some(source), Some(_)) = (source(), std::env::var_os("UNA_IMPORT_FILES")) else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;
    let rows: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
        "SELECT f.id, c.kind, f.album_id FROM file_items f JOIN content c ON c.id = f.id
         WHERE f.media_id IS NOT NULL ORDER BY f.id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let imported: i64 = ["photo", "video", "file", "album_media"]
        .iter()
        .filter_map(|e| report.entities.get(e))
        .map(|c| c.imported as i64)
        .sum();
    assert!(imported > 0, "nothing imported: {report}");
    for (id, kind, album) in &rows {
        let item: (String,) = sqlx::query_as("SELECT storage_key FROM media WHERE content_id = $1")
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(item.0, format!("m/{id}/original"));
        if album.is_some() {
            assert!(matches!(kind.as_str(), "photo" | "video"), "{kind}");
        }
    }
    // Processing the files makes their copies.
    app.kernel.run_pending().await.unwrap();
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media m JOIN file_items f ON f.media_id = m.id WHERE m.kind = 'image' AND m.state <> 'ready'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(pending, 0);
}

/// The fixture's profile fields: `UNA_IMPORT_FIXTURE=1` only, since the
/// counts are the fixture's.
fn fixture() -> Option<String> {
    source().filter(|_| std::env::var("UNA_IMPORT_FIXTURE").as_deref() == Ok("1"))
}

fn counts<'a>(report: &'a Report, entity: &str) -> &'a Counts {
    report
        .entities
        .get(entity)
        .unwrap_or_else(|| panic!("no {entity} in {report}"))
}

fn skipped(counts: &Counts) -> Vec<(&str, u64)> {
    counts.skipped.iter().map(|(r, n)| (*r, *n)).collect()
}

/// A una-rs profile id of a fixture profile.
fn profile(legacy: i64, added: i64) -> i64 {
    Entity::Profile.id(legacy, added).get()
}

/// `(type, list, displays, visible_to, audience_choosable, rules, unique, module)` of a field.
async fn definition(
    pool: &PgPool,
    form: &str,
    name: &str,
) -> (
    String,
    Option<String>,
    Vec<String>,
    Vec<String>,
    bool,
    serde_json::Value,
    bool,
    String,
) {
    sqlx::query_as(
        "SELECT type::text, list_key, displays, visible_to, audience_choosable, rules, unique_values, module
         FROM field_defs WHERE form = $1 AND name = $2 AND deleted_at IS NULL",
    )
    .bind(form)
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap_or_else(|e| panic!("{form}.{name}: {e}"))
}

/// One stored row of a value: `(t, n, d, b, audience)`.
type ValueRow = (
    Option<String>,
    Option<f64>,
    Option<chrono::NaiveDate>,
    Option<bool>,
    String,
);

/// A profile's values of a field: `(t, n, d, b, audience)` by `ord`.
async fn field_values(pool: &PgPool, profile: i64, name: &str) -> Vec<ValueRow> {
    sqlx::query_as(
        "SELECT v.t, v.n, v.d, v.b, v.audience::text FROM profile_field_values v
         JOIN field_defs f ON f.id = v.field_id
         WHERE v.profile_id = $1 AND f.name = $2 ORDER BY v.ord",
    )
    .bind(profile)
    .bind(name)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Everything the fields step writes, for comparing runs.
async fn fields_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', id, form, name, type, list_key, rules::text, required, unique_values,
                                          displays::text, visible_to::text, audience_default, audience_choosable,
                                          position, module, updated_at, deleted_at), ';' ORDER BY id) FROM field_defs),
            (SELECT string_agg(concat_ws(',', profile_id, field_id, ord, t, n, d, ts, b, audience), ';'
                               ORDER BY profile_id, field_id, ord) FROM profile_field_values),
            (SELECT string_agg(concat_ws(',', field_id, profile_id), ';' ORDER BY field_id, profile_id) FROM field_unique_values),
            (SELECT string_agg(concat_ws(',', list_key, value, position), ';' ORDER BY list_key, value) FROM field_list_values),
            (SELECT string_agg(concat_ws(',', key, module), ';' ORDER BY key) FROM field_lists),
            (SELECT string_agg(concat_ws(',', locale, key, message, source, updated_at), ';' ORDER BY locale, key) FROM i18n_messages),
            (SELECT string_agg(concat_ws(',', entity, legacy_id, id, imported_at), ';' ORDER BY entity, legacy_id)
               FROM import_ids WHERE entity LIKE 'field%'))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// UNA's person and organization fields map onto una-rs's standard
/// definitions or become custom ones, with their lists, displays, role
/// limits, privacy, labels in the languages una-rs serves and values; what
/// can't come is counted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_fields_map_as_una_had_them(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;

    let fields = counts(&report, "field");
    assert_eq!((fields.read, fields.imported), (37, 24), "{fields:?}");
    assert_eq!(
        skipped(fields),
        [
            ("layout", 1),
            ("no_list", 1),
            ("system", 8),
            ("unsupported_type", 3)
        ]
    );
    assert_eq!((fields.source_total, fields.imported_total), (37, 24));
    assert_eq!(fields.notes.get("standard"), Some(&5));
    assert_eq!(fields.notes.get("renamed_org"), Some(&1));
    assert_eq!(fields.notes.get("staff_only_form"), Some(&1));
    let lists = counts(&report, "field_list");
    assert_eq!((lists.read, lists.imported), (5, 4), "{lists:?}");
    assert_eq!(skipped(lists), [("invalid_key", 1)]);
    assert_eq!(lists.notes.get("standard"), Some(&3));
    let list_values = counts(&report, "field_list_value");
    assert_eq!((list_values.read, list_values.imported), (10, 4));
    // Of the restricted ones, two are the closed and the secret
    // organization's only values (asking to approve members, on by
    // default), which their privacy keeps out.
    let values = counts(&report, "field_value");
    assert_eq!((values.read, values.imported), (37, 29), "{values:?}");
    assert_eq!(
        skipped(values),
        [
            ("age_out_of_range", 1),
            ("not_a_choice", 1),
            ("profile_restricted", 5),
            ("taken", 1)
        ]
    );
    assert_eq!(values.notes.get("privacy_private"), Some(&1));
    assert_eq!(values.notes.get("profile_privacy"), Some(&1));
    assert_eq!(values.notes.get("unknown_choice"), Some(&1));
    // In English and in Russian, which came with the site's languages; the
    // one German caption is of a language UNA has switched off. Ten of the
    // Russian ones are word for word what una-rs's Russian catalog says
    // (it uses UNA's words), as eleven of the English ones are the
    // English catalog's: those need no row.
    let labels = counts(&report, "field_label");
    assert_eq!(labels.imported, 49, "{labels:?}");
    assert_eq!(
        skipped(labels),
        [("built_in", 21), ("unserved_locale", 1)],
        "{labels:?}"
    );

    // Standard fields are una-rs's seeded ones, with UNA's displays.
    let gender = definition(&pool, "person", "gender").await;
    assert_eq!(
        (gender.0.as_str(), gender.1.as_deref(), gender.7.as_str()),
        ("select", Some("Sex"), "identity")
    );
    assert_eq!(gender.2, ["signup", "edit", "info"]);
    assert!(definition(&pool, "person", "last_name").await.2.is_empty());
    // UNA's order, which the seeded standard fields already have.
    let positions: Vec<(String, i32)> = sqlx::query_as(
        "SELECT name, position FROM field_defs WHERE module = 'identity' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        positions,
        [
            ("gender".into(), 2),
            ("birthday".into(), 3),
            ("last_name".into(), 5),
            ("org_cat".into(), 4),
            ("join_confirmation".into(), 7)
        ]
    );
    // A set, choosable by its owner, from a list of the site's own.
    let hobbies = definition(&pool, "person", "hobbies").await;
    assert_eq!(
        (
            hobbies.0.as_str(),
            hobbies.1.as_deref(),
            hobbies.4,
            hobbies.7.as_str()
        ),
        ("checkboxes", Some("Hobbies"), true, "custom")
    );
    let hobby_list: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM field_list_values WHERE list_key = 'Hobbies' ORDER BY position",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(hobby_list, ["1", "2", "3", "4"]);
    let since = definition(&pool, "person", "sailing_since").await;
    assert_eq!(
        (since.0.as_str(), since.2.clone()),
        ("date", vec!["edit".into(), "info".into()])
    );
    let notes = definition(&pool, "person", "staff_notes").await;
    assert_eq!(notes.0, "textarea");
    assert_eq!(notes.3, ["admin", "moderator"]);
    // Edited by staff only in UNA: not in members' forms.
    assert_eq!(definition(&pool, "person", "club_rank").await.2, ["info"]);
    // The organization's motto beside the person's.
    assert_eq!(
        definition(&pool, "organization", "motto_org").await.0,
        "text"
    );
    let no_org_motto: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM field_defs WHERE form = 'organization' AND name = 'motto'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(no_org_motto, 0);
    assert_eq!(
        definition(&pool, "person", "last_regatta").await.0,
        "datetime"
    );
    assert_eq!(definition(&pool, "person", "wind_range").await.0, "range");
    assert!(definition(&pool, "person", "sail_number").await.6);
    assert_eq!(definition(&pool, "person", "story").await.0, "rich_text");
    let motto = definition(&pool, "person", "motto").await;
    assert_eq!(
        (
            motto.5["min_length"].as_u64(),
            motto.5["max_length"].as_u64()
        ),
        (Some(2), Some(60))
    );
    assert_eq!(
        definition(&pool, "person", "boat_length").await.5["integer"],
        true
    );
    assert!(definition(&pool, "organization", "website").await.6);
    assert_eq!(
        definition(&pool, "organization", "newsletter").await.0,
        "boolean"
    );
    assert!(
        definition(&pool, "organization", "join_confirmation")
            .await
            .2
            .is_empty()
    );
    for skipped in [
        "home_port",
        "logbook",
        "crew",
        "about_boat",
        "hull",
        "fullname",
        "picture",
    ] {
        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM field_defs WHERE name = $1")
            .bind(skipped)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(n, 0, "{skipped}");
    }

    let (ada, brook) = (profile(1, 1_750_000_000), profile(2, 1_750_000_200));
    let org = profile(7, 1_750_001_000);
    let date = |y, m, d| chrono::NaiveDate::from_ymd_opt(y, m, d);
    // Bits 1 and 2, for friends; bits 3 and 4 for selected friends, private here.
    let ada_hobbies = field_values(&pool, ada, "hobbies").await;
    assert_eq!(
        ada_hobbies
            .iter()
            .map(|v| (v.0.as_deref().unwrap(), v.4.as_str()))
            .collect::<Vec<_>>(),
        [("1", "friends"), ("2", "friends")]
    );
    let brook_hobbies = field_values(&pool, brook, "hobbies").await;
    assert_eq!(
        brook_hobbies
            .iter()
            .map(|v| (v.0.as_deref().unwrap(), v.4.as_str()))
            .collect::<Vec<_>>(),
        [("3", "private"), ("4", "private")]
    );
    assert_eq!(
        field_values(&pool, ada, "sailing_since").await[0].2,
        date(2015, 6, 1)
    );
    assert_eq!(
        field_values(&pool, ada, "birthday").await[0].2,
        date(1990, 4, 12)
    );
    assert_eq!(
        field_values(&pool, ada, "gender").await[0].0.as_deref(),
        Some("2")
    );
    assert_eq!(
        field_values(&pool, ada, "home_country").await[0]
            .0
            .as_deref(),
        Some("NZ")
    );
    assert_eq!(
        field_values(&pool, ada, "boat_length").await[0].1,
        Some(9.0)
    );
    // Brook's profile is for friends: fields public to all aren't his.
    assert!(field_values(&pool, brook, "gender").await.is_empty());
    assert!(field_values(&pool, brook, "birthday").await.is_empty());
    // Eli's is private: his motto (public to all) stays out, and his hobby,
    // his to choose, is private.
    let eli = profile(5, 1_750_000_500);
    assert!(field_values(&pool, eli, "motto").await.is_empty());
    let eli_hobbies = field_values(&pool, eli, "hobbies").await;
    assert_eq!(eli_hobbies.len(), 1);
    assert_eq!(
        (eli_hobbies[0].0.as_deref(), eli_hobbies[0].4.as_str()),
        (Some("1"), "private")
    );
    // Cyrus: the hobby the list has (bit 6 is dropped), no sail number (Ada
    // has it), a wind range from below zero.
    let cyrus = profile(3, 1_750_000_300);
    let cyrus_hobbies = field_values(&pool, cyrus, "hobbies").await;
    assert_eq!(cyrus_hobbies.len(), 1);
    assert_eq!(cyrus_hobbies[0].0.as_deref(), Some("1"));
    assert!(field_values(&pool, cyrus, "sail_number").await.is_empty());
    let ends = |rows: Vec<ValueRow>| rows.iter().map(|v| v.1).collect::<Vec<_>>();
    assert_eq!(
        ends(field_values(&pool, cyrus, "wind_range").await),
        [Some(-5.0), Some(10.0)]
    );
    assert_eq!(
        ends(field_values(&pool, ada, "wind_range").await),
        [Some(12.0), Some(25.0)]
    );
    assert_eq!(
        field_values(&pool, ada, "sail_number").await[0]
            .0
            .as_deref(),
        Some("NZL 42")
    );
    assert_eq!(field_values(&pool, ada, "dues").await[0].1, Some(12.5));
    // `DateUtc`: UTC's midnight of 29 February 2020, exactly.
    assert_eq!(
        field_values(&pool, ada, "joined_club").await[0].2,
        date(2020, 2, 29)
    );
    let regatta: Option<chrono::DateTime<chrono::Utc>> = sqlx::query_scalar(
        "SELECT v.ts FROM profile_field_values v JOIN field_defs f ON f.id = v.field_id
         WHERE v.profile_id = $1 AND f.name = 'last_regatta'",
    )
    .bind(ada)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(regatta, chrono::DateTime::from_timestamp(1_700_000_000, 0));
    assert_eq!(
        field_values(&pool, org, "motto_org").await[0].0.as_deref(),
        Some("Charts for all")
    );
    assert!(
        field_values(&pool, ada, "story").await[0]
            .0
            .as_deref()
            .is_some_and(|h| h.contains("<b>dinghy</b>"))
    );
    assert!(
        field_values(&pool, brook, "favorite_hobby")
            .await
            .is_empty()
    );
    assert!(
        field_values(&pool, profile(10, 1_750_000_700), "birthday")
            .await
            .is_empty()
    );
    assert_eq!(
        field_values(&pool, org, "founded").await[0].2,
        date(2001, 3, 15)
    );
    assert_eq!(field_values(&pool, org, "fleet_size").await[0].4, "members");
    assert_eq!(
        field_values(&pool, org, "newsletter").await[0].3,
        Some(true)
    );
    assert_eq!(
        field_values(&pool, org, "org_cat").await[0].0.as_deref(),
        Some("2")
    );
    let claims: i64 = sqlx::query_scalar("SELECT count(*) FROM field_unique_values")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(claims, 2, "the website and Ada's sail number");

    // Labels in the languages the site serves, the importer's; none where
    // the built-in catalog says the same.
    let words: Vec<(String, String, String, String)> =
        sqlx::query_as(
            "SELECT locale, key, message, source FROM i18n_messages WHERE key NOT LIKE 'custom.%' ORDER BY key",
        )
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        words
            .iter()
            .all(|w| (w.0 == "en" || w.0 == "ru") && w.3 == "import"),
        "{words:?}"
    );
    let russian = |key: &str| {
        words
            .iter()
            .find(|w| w.0 == "ru" && w.1 == key)
            .map(|w| w.2.as_str())
    };
    assert_eq!(russian("form.fields.hobbies"), Some("Увлечения"));
    assert_eq!(russian("form.fields.hobbies.help"), Some("Выберите любые."));
    assert_eq!(russian("list.Hobbies.3"), Some("Шахматы"));
    // The built-in Russian catalog words these as UNA does: no row, and
    // the catalog answers.
    assert_eq!(russian("form.fields.gender"), None);
    assert_eq!(russian("list.Sex.1"), None);
    let i18n = app.state().i18n();
    assert_eq!(
        i18n.message("ru", "form.fields.gender").as_deref(),
        Some("Пол")
    );
    assert_eq!(i18n.message("ru", "list.Sex.1").as_deref(), Some("Мужчина"));
    let word = |key: &str| {
        words
            .iter()
            .find(|w| w.0 == "en" && w.1 == key)
            .map(|w| w.2.as_str())
    };
    assert_eq!(word("form.fields.hobbies"), Some("Hobbies"));
    assert_eq!(word("form.fields.hobbies.help"), Some("Pick any."));
    assert_eq!(word("list.Hobbies.3"), Some("Chess"));
    assert_eq!(word("form.fields.gender"), None);
    assert_eq!(word("list.Sex.1"), None);
    assert_eq!(word("form.fields.motto_org"), Some("Company motto"));
    assert_eq!(word("form.fields.motto"), Some("Motto"));

    // A guest sees what UNA showed a guest: not Ada's hobbies (friends)
    // nor the staff notes (moderators and administrators).
    let reply = app
        .get(&format!("/api/v1/profiles/{ada}/info"), &Auth::None)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    let shown: Vec<&str> = reply.body["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(
        shown.contains(&"motto") && shown.contains(&"gender"),
        "{shown:?}"
    );
    assert!(
        !shown.contains(&"hobbies") && !shown.contains(&"staff_notes"),
        "{shown:?}"
    );
}

/// Running the fields step again changes nothing; a full run removes a
/// value of an imported field the source doesn't have, and only those.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_fields_import_again_unchanged_and_full_removes_only_imported(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let first = fields_snapshot(&pool).await;
    let again = import(&app, &source, false).await;
    assert_eq!(fields_snapshot(&pool).await, first);
    assert_eq!(counts(&again, "field_value").imported, 0);
    assert_eq!(counts(&again, "field_label").imported, 0);
    assert_eq!(counts(&again, "field_list_value").imported, 0);
    assert_eq!(counts(&again, "field").imported, 24);
    // Mapped since the first run: nothing to rename again.
    assert_eq!(counts(&again, "field").notes.get("renamed_org"), None);

    // Cyrus has no boat length in UNA; una-rs is given one, and an admin's
    // field with a value of his.
    let cyrus = profile(3, 1_750_000_300);
    sqlx::query(
        "INSERT INTO profile_field_values (profile_id, field_id, ord, n, audience)
         SELECT $1, id, 0, 12, 'public' FROM field_defs WHERE name = 'boat_length'",
    )
    .bind(cyrus)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, displays, module) VALUES (900001, 'person', 'nickname', 'text', '{edit,info}', 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO profile_field_values (profile_id, field_id, ord, t, audience) VALUES ($1, 900001, 0, 'Cy', 'public')",
    )
    .bind(cyrus)
    .execute(&pool)
    .await
    .unwrap();
    // Values from before: Brook's gender, which his friends-only profile
    // now keeps out, and Flo's birthday, which UNA has but which no longer
    // passes the age check.
    let (brook, flo) = (profile(2, 1_750_000_200), profile(10, 1_750_000_700));
    sqlx::query(
        "INSERT INTO profile_field_values (profile_id, field_id, ord, t, audience)
         SELECT $1, id, 0, '1', 'public' FROM field_defs WHERE name = 'gender'",
    )
    .bind(brook)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO profile_field_values (profile_id, field_id, ord, d, audience)
         SELECT $1, id, 0, '2016-01-01', 'public' FROM field_defs WHERE name = 'birthday'",
    )
    .bind(flo)
    .execute(&pool)
    .await
    .unwrap();
    let incremental = import(&app, &source, false).await;
    assert_eq!(
        field_values(&pool, cyrus, "boat_length").await.len(),
        1,
        "kept by an incremental run"
    );
    assert!(
        field_values(&pool, brook, "gender").await.is_empty(),
        "removed by any run"
    );
    assert_eq!(counts(&incremental, "field_value").removed, 1);
    let full = import(&app, &source, true).await;
    assert_eq!(counts(&full, "field_value").removed, 1);
    assert_eq!(
        field_values(&pool, flo, "birthday").await.len(),
        1,
        "UNA has it: a full run doesn't remove it for failing a check"
    );
    sqlx::query("DELETE FROM profile_field_values WHERE profile_id = $1")
        .bind(flo)
        .execute(&pool)
        .await
        .unwrap();
    assert!(field_values(&pool, cyrus, "boat_length").await.is_empty());
    assert_eq!(
        field_values(&pool, cyrus, "nickname").await.len(),
        1,
        "an admin's field"
    );
    assert_eq!(field_values(&pool, cyrus, "motto").await.len(), 1);
    assert_eq!(counts(&full, "field").removed, 0);
    // Back to the first run's, but for the admin's field.
    sqlx::query("DELETE FROM field_defs WHERE id = 900001")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(fields_snapshot(&pool).await, first);
}

/// Definitions an admin made are never changed or removed, a name one has
/// is skipped, and an imported definition an admin changed or deleted
/// stays as they left it while its values still come.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admin_fields_and_changes_survive_the_import(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, rules, displays, module)
         VALUES (900002, 'person', 'motto', 'textarea', '{\"max_length\": 5}', '{info}', 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let report = import(&app, &source, false).await;
    assert_eq!(counts(&report, "field").skipped.get("name_taken"), Some(&1));
    let motto = definition(&pool, "person", "motto").await;
    assert_eq!(
        (motto.0.as_str(), motto.2.clone()),
        ("textarea", vec!["info".into()])
    );
    let values: i64 =
        sqlx::query_scalar("SELECT count(*) FROM profile_field_values WHERE field_id = 900002")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(values, 0, "no values go into an admin's field");

    // An admin hides the boat length from sign-up's and info, rewords the
    // website and deletes the story.
    sqlx::query(
        "UPDATE field_defs SET displays = '{edit}', updated_at = now() WHERE name = 'boat_length'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE i18n_messages SET message = 'Web address', source = 'admin' WHERE locale = 'en' AND key = 'form.fields.website'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE field_defs SET deleted_at = now(), updated_at = now() WHERE name = 'story'",
    )
    .execute(&pool)
    .await
    .unwrap();
    // Reorders the sail number, deletes a hobby and a hobby's wording.
    sqlx::query(
        "UPDATE field_defs SET position = 99, updated_at = now() WHERE name = 'sail_number'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM field_list_values WHERE list_key = 'Hobbies' AND value = '4'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM i18n_messages WHERE key = 'list.Hobbies.3'")
        .execute(&pool)
        .await
        .unwrap();
    let again = import(&app, &source, true).await;
    assert_eq!(
        counts(&again, "field").notes.get("kept_admin_order"),
        Some(&1)
    );
    let sail: i32 =
        sqlx::query_scalar("SELECT position FROM field_defs WHERE name = 'sail_number'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(sail, 99, "the admin's order");
    assert_eq!(
        counts(&again, "field_list_value")
            .skipped
            .get("deleted_in_una_rs"),
        Some(&1)
    );
    let hobbies: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM field_list_values WHERE list_key = 'Hobbies' ORDER BY value",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(hobbies, ["1", "2", "3"]);
    assert_eq!(
        counts(&again, "field_label")
            .skipped
            .get("removed_in_una_rs"),
        Some(&2),
        "in English and in Russian"
    );
    let chess: i64 =
        sqlx::query_scalar("SELECT count(*) FROM i18n_messages WHERE key = 'list.Hobbies.3'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(chess, 0);
    let fields = counts(&again, "field");
    assert_eq!(
        fields.skipped.get("deleted_in_una_rs"),
        Some(&1),
        "{fields:?}"
    );
    assert_eq!(
        fields.notes.get("kept_admin_changes"),
        Some(&1),
        "{fields:?}"
    );
    assert_eq!(definition(&pool, "person", "boat_length").await.2, ["edit"]);
    let ada = profile(1, 1_750_000_000);
    assert_eq!(
        field_values(&pool, ada, "boat_length").await[0].1,
        Some(9.0)
    );
    let story: i64 = sqlx::query_scalar("SELECT count(*) FROM field_defs WHERE name = 'story'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(story, 1, "the tombstone, not a new field");
    let website: (String, String) = sqlx::query_as(
        "SELECT message, source FROM i18n_messages WHERE locale = 'en' AND key = 'form.fields.website'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(website, ("Web address".into(), "admin".into()));
    assert_eq!(
        counts(&again, "field_label").skipped.get("admin_label"),
        Some(&1)
    );
    assert_eq!(definition(&pool, "person", "motto").await.0, "textarea");
}

/// A field UNA no longer has goes on a full run, its values purged by the
/// fields module's job; the next run brings it back as a new field.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_field_the_source_dropped_is_deleted_on_a_full_run(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let old: i64 = sqlx::query_scalar("SELECT id FROM field_defs WHERE name = 'boat_length'")
        .fetch_one(&pool)
        .await
        .unwrap();
    // As if UNA's input 15 were gone and another had come in its place.
    sqlx::query("UPDATE import_ids SET legacy_id = 9999 WHERE entity = 'field' AND legacy_id = 15")
        .execute(&pool)
        .await
        .unwrap();
    let incremental = import(&app, &source, false).await;
    assert_eq!(
        counts(&incremental, "field").removed,
        0,
        "only a full run deletes"
    );
    let full = import(&app, &source, true).await;
    assert_eq!(counts(&full, "field").removed, 1);
    // The tombstone holds the name until its values are purged.
    assert_eq!(counts(&full, "field").skipped.get("name_taken"), Some(&1));
    let deleted: bool =
        sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM field_defs WHERE id = $1")
            .bind(old)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(deleted);
    let queued: i64 =
        sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'fields.purge_field'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(queued, 1);
    app.kernel.run_pending().await.unwrap();
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM field_defs WHERE id = $1)
                + (SELECT count(*) FROM profile_field_values WHERE field_id = $1)",
    )
    .bind(old)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    import(&app, &source, false).await;
    let ada = profile(1, 1_750_000_000);
    assert_eq!(
        field_values(&pool, ada, "boat_length").await[0].1,
        Some(9.0)
    );
}

/// A field UNA showed to moderators and administrators only reaches staff,
/// not its owner: they neither read it, nor are offered it, nor write it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_only_fields_reach_staff_not_their_owner(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    // Ada is an administrator in UNA; here a member like any other.
    let account = Entity::Account.id(1, 1_750_000_000).get();
    sqlx::query("DELETE FROM account_roles WHERE account_id = $1")
        .bind(account)
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            serde_json::json!({ "email": "ada@example.test", "password": "correct horse", "client": "native" }),
        )
        .await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.body);
    let ada = Auth::Bearer(login.body["session"]["token"].as_str().unwrap().to_owned());
    let profile_id = profile(1, 1_750_000_000);
    let shown = |body: &serde_json::Value| -> Vec<String> {
        body["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap().to_owned())
            .collect()
    };
    let offered = |body: &serde_json::Value| -> Vec<String> {
        body["fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["field"].as_str().map(str::to_owned))
            .collect()
    };
    let info = format!("/api/v1/profiles/{profile_id}/info");
    let edit = format!("/api/v1/forms/identity.profile?id={profile_id}");

    let own = app.get(&info, &ada).await;
    assert_eq!(own.status, StatusCode::OK, "{}", own.body);
    let own = shown(&own.body);
    assert!(!own.contains(&"staff_notes".to_owned()), "{own:?}");
    assert!(own.contains(&"club_rank".to_owned()), "{own:?}");
    let form = app.get(&edit, &ada).await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    let hints = offered(&form.body);
    assert!(hints.contains(&"fields.motto".to_owned()), "{hints:?}");
    assert!(
        !hints.contains(&"fields.staff_notes".to_owned()),
        "{hints:?}"
    );
    assert!(!hints.contains(&"fields.club_rank".to_owned()), "{hints:?}");
    let write = app
        .patch(
            &format!("/api/v1/profiles/{profile_id}"),
            &ada,
            serde_json::json!({ "fields": [{ "field": "staff_notes", "value": { "type": "textarea", "value": "Paid." } }] }),
        )
        .await;
    assert_eq!(
        write.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        write.body
    );

    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    let theirs = app.get(&info, &boss.auth).await;
    assert!(
        shown(&theirs.body).contains(&"staff_notes".to_owned()),
        "{}",
        theirs.body
    );
    let form = app.get(&edit, &boss.auth).await;
    assert_eq!(form.status, StatusCode::OK, "{}", form.body);
    assert!(
        offered(&form.body).contains(&"fields.staff_notes".to_owned()),
        "{}",
        form.body
    );
    assert_eq!(
        form.body["values"]["fields.staff_notes"],
        "Paid dues in cash."
    );
}

/// `kind/channel/enabled/allowed` of the site's defaults, in order.
async fn site_defaults(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT concat_ws('/', kind, channel, enabled::text, allowed::text) FROM notification_defaults
         ORDER BY kind, channel",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// `kind/channel/enabled` of a profile's own choices, in order.
async fn choices(pool: &PgPool, profile: i64) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT concat_ws('/', kind, channel, enabled::text) FROM notification_prefs WHERE profile_id = $1
         ORDER BY kind, channel",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Everything the notification settings step writes, and the accounts'
/// switches with what the importer remembers of them, with each row's
/// `xmin`: a write that changes nothing shows.
async fn notify_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', kind, channel, enabled, allowed, updated_at, xmin::text), ';'
                               ORDER BY kind, channel) FROM notification_defaults),
            (SELECT string_agg(concat_ws(',', profile_id, kind, channel, enabled, xmin::text), ';'
                               ORDER BY profile_id, kind, channel) FROM notification_prefs),
            (SELECT string_agg(concat_ws(',', entity, legacy_id, id, imported_at, written::text, xmin::text), ';'
                               ORDER BY entity, legacy_id)
               FROM import_ids WHERE entity LIKE 'notification%' OR entity = 'account'),
            (SELECT string_agg(concat_ws(',', id, email_notifications, email_news, xmin::text), ';' ORDER BY id)
               FROM accounts))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The channels a profile gets `kind` on, as the delivery path asks.
async fn channels_of(app: &TestApp, kind: &str, profile: i64) -> i16 {
    app.sync().await;
    let profile = una_core::Id::from_raw(profile);
    una_notify::prefs::resolve(app.state(), kind, &[profile])
        .await
        .unwrap()
        .get(&profile)
        .copied()
        .unwrap_or(0)
}

const IN_APP: i16 = 1;
const EMAIL: i16 = 2;

/// The step's counts of an entity, and that they add up: every kind's
/// channel the source has an answer for is either a row the importer
/// holds (counted in the database, not tallied) or skipped with a reason.
fn accounted<'a>(report: &'a Report, entity: &str) -> &'a Counts {
    let counts = counts(report, entity);
    let skipped: u64 = counts.skipped.values().sum();
    assert_eq!(
        counts.source_total, counts.read as i64,
        "{entity}: {counts:?}"
    );
    assert_eq!(
        counts.imported_total + skipped as i64,
        counts.source_total,
        "{entity}: {counts:?}"
    );
    counts
}

fn notes(counts: &Counts) -> Vec<(&str, u64)> {
    counts.notes.iter().map(|(r, n)| (*r, *n)).collect()
}

fn left_out(reasons: &std::collections::BTreeMap<&'static str, u64>) -> Vec<(&'static str, u64)> {
    reasons.iter().map(|(r, n)| (*r, *n)).collect()
}

/// A copy of the fixture in a database of its own, for a test that changes
/// the source or needs one without some of its tables. The fixture's user
/// may not create a database, so it is made as the MariaDB's root (with the
/// password docker-compose.yml and CI give it), read by the importer as
/// root too, so that no grant is left behind, and dropped when this goes,
/// also when the test panics.
struct Scratch {
    /// The server as root, without a database.
    root: String,
    name: String,
    pool: sqlx::MySqlPool,
}

impl Scratch {
    /// Copies every table of `source` whose name doesn't start with
    /// `without`.
    async fn new(source: &str, test: &str, without: Option<&str>) -> Self {
        Self::without(source, test, without.as_slice()).await
    }

    /// Copies every table of `source` whose name starts with none of
    /// `prefixes`.
    async fn without(source: &str, test: &str, prefixes: &[&str]) -> Self {
        let (_, rest) = source
            .strip_prefix("mysql://")
            .and_then(|s| s.split_once('@'))
            .expect("mysql://user:password@host/database");
        let (host, database) = rest.split_once('/').expect("a database in the source");
        let root = format!("mysql://root:root@{host}");
        let name = format!("una_scratch_{}_{test}", std::process::id());
        let server = sqlx::MySqlPool::connect(&root)
            .await
            .expect("the fixture's MariaDB as root");
        let run = |sql: String| {
            let server = &server;
            async move {
                sqlx::raw_sql(sqlx::AssertSqlSafe(sql.clone()))
                    .execute(server)
                    .await
                    .unwrap_or_else(|e| panic!("{sql}: {e}"));
            }
        };
        run(format!("DROP DATABASE IF EXISTS `{name}`")).await;
        run(format!("CREATE DATABASE `{name}`")).await;
        let pool = sqlx::MySqlPool::connect(&format!("{root}/{name}"))
            .await
            .unwrap();
        // From here the database is dropped whatever happens.
        let scratch = Self { root, name, pool };
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT CAST(table_name AS CHAR) FROM information_schema.tables WHERE table_schema = ?",
        )
        .bind(database)
        .fetch_all(&server)
        .await
        .unwrap();
        assert!(tables.iter().any(|t| t == "bx_notifications_settings"));
        for table in tables
            .iter()
            .filter(|t| !prefixes.iter().any(|prefix| t.starts_with(prefix)))
        {
            let name = &scratch.name;
            run(format!(
                "CREATE TABLE `{name}`.`{table}` LIKE `{database}`.`{table}`"
            ))
            .await;
            run(format!(
                "INSERT INTO `{name}`.`{table}` SELECT * FROM `{database}`.`{table}`"
            ))
            .await;
        }
        server.close().await;
        scratch
    }

    /// What the importer reads it by.
    fn url(&self) -> String {
        format!("{}/{}", self.root, self.name)
    }

    /// Adds a page of the site's own, with its blocks, as another of them
    /// is but for one column.
    async fn copy_page(&self, object: &str, column: &str, value: &str) {
        self.alter(&format!(
            "CREATE TEMPORARY TABLE a_page AS
                 SELECT p.* FROM sys_objects_page p JOIN sys_pages_blocks b ON b.object = p.object
                 WHERE p.module = 'custom' ORDER BY p.id LIMIT 1;
             CREATE TEMPORARY TABLE its_blocks AS
                 SELECT b.* FROM sys_pages_blocks b JOIN a_page p ON p.object = b.object;
             UPDATE a_page SET id = 9001, uri = '{object}', object = '{object}', {column} = {value};
             UPDATE its_blocks SET id = id + 90000, object = '{object}';
             INSERT INTO sys_objects_page SELECT * FROM a_page;
             INSERT INTO sys_pages_blocks SELECT * FROM its_blocks;
             DROP TEMPORARY TABLE a_page, its_blocks"
        ))
        .await;
    }

    /// Changes the source's schema, which changes no rows.
    async fn alter(&self, sql: &str) {
        sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&self.pool)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }

    /// Changes the source.
    async fn run(&self, sql: &str) {
        let done = sqlx::raw_sql(sqlx::AssertSqlSafe(sql.to_owned()))
            .execute(&self.pool)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
        assert!(done.rows_affected() > 0, "changed nothing: {sql}");
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let (root, name) = (self.root.clone(), self.name.clone());
        // On a thread and a runtime of its own: this one may be unwinding
        // inside the test's.
        let dropped = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .ok()?;
            runtime.block_on(async {
                let server = sqlx::MySqlPool::connect(&root).await.ok()?;
                sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
                    "DROP DATABASE IF EXISTS `{name}`"
                )))
                .execute(&server)
                .await
                .ok()?;
                server.close().await;
                Some(())
            })
        })
        .join();
        if !matches!(dropped, Ok(Some(()))) {
            eprintln!("could not drop the scratch database {}", self.name);
        }
    }
}

const ADA: i64 = 1;
const BROOK: i64 = 2;
const CYRUS: i64 = 3;
const DANA: i64 = 4;
const ELI: i64 = 5;
const ORG: i64 = 7;

/// The una-rs profile of one of the fixture's.
fn member(legacy: i64) -> i64 {
    let added = match legacy {
        ADA => 1_750_000_000,
        BROOK => 1_750_000_200,
        CYRUS => 1_750_000_300,
        DANA => 1_750_000_400,
        ELI => 1_750_000_500,
        ORG => 1_750_001_000,
        other => panic!("no fixture profile {other}"),
    };
    profile(legacy, added)
}

/// Signs in with a UNA password.
async fn sign_in(app: &TestApp, email: &str, password: &str) -> Auth {
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            serde_json::json!({ "email": email, "password": password, "client": "native" }),
        )
        .await;
    assert_eq!(login.status, StatusCode::OK, "{}", login.body);
    Auth::Bearer(login.body["session"]["token"].as_str().unwrap().to_owned())
}

/// What the fixture's notification settings become.
const FIXTURE_DEFAULTS: [&str; 8] = [
    // "Events to hide" for push names the friendship handler, which is two
    // kinds here.
    "graph.befriended/push/true/false",
    "graph.friend_requested/push/true/false",
    // A new member of a group one follows, by email: `value = 0`.
    "groups.approved/email/false/true",
    // Comments on posts email by default, on timeline posts don't: email is
    // off if any is.
    "social.comment/email/false/true",
    // In the app comments on posts are switched off for everyone and on
    // timeline posts off by default: allowed (one is), and off, since
    // neither was shown. Merged column by column it would be on.
    "social.comment/in_app/false/true",
    // `active = 0`.
    "social.mentioned/email/true/false",
    // Push about reactions is switched off, about likes not: off if any is.
    "social.reacted/push/true/false",
    // `value = 0`.
    "timeline.reposted/push/false/true",
];

/// UNA's notification settings become the site's defaults and members'
/// choices, merged where several of UNA's mean one kind; the accounts'
/// email switches come with the accounts; what una-rs has no kind for, and
/// the wording an admin made, is counted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notification_settings_come_as_una_had_them(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;

    // The site's defaults: only where UNA's differ from what the kinds
    // declare (everything on, everything allowed).
    assert_eq!(site_defaults(&pool).await, FIXTURE_DEFAULTS);
    let defaults = accounted(&report, "notification_default");
    // 35 kinds' channels have settings in UNA; 27 say what the kind does.
    assert_eq!(
        (defaults.read, defaults.imported, defaults.removed),
        (35, 8, 0)
    );
    assert_eq!(skipped(defaults), [("as_declared", 27)]);
    assert_eq!((defaults.source_total, defaults.imported_total), (35, 8));
    // Comments in the app and by email, reactions by push.
    assert_eq!(notes(defaults), [("mixed", 3)]);

    assert_eq!(
        choices(&pool, member(ADA)).await,
        // No email about followers; and none about likes, though reactions
        // (the same kind here) were on. In the app likes were off and
        // reactions on: on, UNA's default, so no row.
        ["graph.followed/email/false", "social.reacted/email/false"]
    );
    // Push about reposts, which UNA has off by default. His choice about
    // the messenger's site setting has no channel here.
    assert_eq!(
        choices(&pool, member(BROOK)).await,
        ["timeline.reposted/push/true"]
    );
    // Email about comments on both kinds of his items, and comments on his
    // timeline posts in the app: both on over UNA's "off".
    assert_eq!(
        choices(&pool, member(CYRUS)).await,
        ["social.comment/email/true", "social.comment/in_app/true"]
    );
    // Rows the settings page wrote her, each its setting's default. By
    // email: on for posts and no row for timeline posts, whose default is
    // off, so off (a missing row is the setting's `value`, not "on"). In
    // the app: her "on" is for the setting switched off for everyone, and
    // the other is off, so off. Both are written though they are what the
    // site's defaults say. Her "on" for followers isn't: it is UNA's
    // default, a snapshot and not a choice.
    assert_eq!(
        choices(&pool, member(DANA)).await,
        ["social.comment/email/false", "social.comment/in_app/false"]
    );
    // His "off" for comments is the default's and kept all the same; his
    // "off" for mentions is kept beside the admin's switch for everyone.
    assert_eq!(
        choices(&pool, member(ELI)).await,
        ["social.comment/email/false", "social.mentioned/email/false"]
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM notification_prefs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 9);
    let prefs = accounted(&report, "notification_pref");
    assert_eq!((prefs.read, prefs.imported, prefs.removed), (11, 9, 0));
    // Ada's reactions in the app and Dana's followers by email.
    assert_eq!(skipped(prefs), [("as_una_default", 2)]);
    assert_eq!((prefs.source_total, prefs.imported_total), (11, 9));
    assert_eq!(notes(prefs), [("mixed", 5)]);

    // What was read of UNA's tables, and what una-rs has no place for.
    let notify = &report.notification_settings;
    assert!(!notify.not_installed);
    assert_eq!(notify.settings_read, 66);
    assert_eq!(
        left_out(&notify.settings_left_out),
        [("channel_not_offered", 1), ("unmapped", 27)]
    );
    assert_eq!(notify.choices_read, 17);
    assert_eq!(
        left_out(&notify.choices_left_out),
        [
            ("channel_not_offered", 1),
            ("no_setting", 1),
            ("profile_not_imported", 1),
            ("unmapped", 1)
        ]
    );
    let unmapped: Vec<(&str, u64, u64)> = notify
        .unmapped
        .iter()
        .map(|(name, n)| (name.as_str(), n.settings, n.overrides))
        .collect();
    assert_eq!(
        unmapped,
        [
            ("bx_groups/fan_added/follow_member", 3, 0),
            ("bx_groups/join_request/follow_member", 3, 0),
            ("bx_market/added/follow_member", 3, 0),
            ("bx_posts/added/follow_context", 3, 0),
            ("bx_posts/added/follow_member", 3, 1),
            ("bx_posts/commentPost/follow_context", 3, 0),
            ("bx_posts/commentPost/follow_member", 3, 0),
            ("bx_posts/doVote/follow_member", 3, 0),
            ("comment/added/personal", 3, 0),
        ]
    );
    // The welcome email edited in Studio, and the module's own template.
    assert_eq!(
        (notify.edited_email_templates, notify.notification_templates),
        (1, 1)
    );
    let printed = report.to_string();
    for line in [
        "UNA's notification settings: 66 read, left out: channel_not_offered: 1, unmapped: 27; \
         members' choices: 17 read, left out: channel_not_offered: 1, no_setting: 1, \
         profile_not_imported: 1, unmapped: 1",
        "bx_posts/added/follow_member: 3 (1)",
        "1 edited in Studio, 1 of the notifications module",
    ] {
        assert!(printed.contains(line), "{line}\n{printed}");
    }

    // The accounts' switches: Brook takes no notification emails, Ada takes
    // the news; the rest are UNA's defaults, which are una-rs's.
    let switches: Vec<(String, bool, bool)> = sqlx::query_as(
        "SELECT email::text, email_notifications, email_news FROM accounts ORDER BY email",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for (email, notifications, news) in &switches {
        assert_eq!(*notifications, email != "brook@example.test", "{email}");
        assert_eq!(*news, email == "ada@example.test", "{email}");
    }
    assert_eq!(switches.len(), 6);
}

/// The acceptance check: what a member or the admin switched off in UNA
/// doesn't go out from una-rs, by the resolver the delivery path asks and
/// by what the mail transport is handed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_was_switched_off_in_una_is_not_sent(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let (ada, brook, eli, org) = (member(ADA), member(BROOK), member(ELI), member(ORG));
    // Ada switched emails about followers off; her organization, a profile
    // of the same account, didn't. Nobody has a device, so no push.
    assert_eq!(channels_of(&app, "graph.followed", ada).await, IN_APP);
    assert_eq!(
        channels_of(&app, "graph.followed", org).await,
        IN_APP | EMAIL
    );
    // Her other kinds: reactions by email are off too (likes were), friend
    // requests are as the site has them.
    assert_eq!(channels_of(&app, "social.reacted", ada).await, IN_APP);
    assert_eq!(
        channels_of(&app, "graph.friend_requested", ada).await,
        IN_APP | EMAIL
    );
    // Comments are off for the site in the app and by email. Cyrus has
    // them in the app (his email isn't confirmed); Dana, whose only "on" in
    // the app is for the setting the admin switched off, has nothing.
    assert_eq!(channels_of(&app, "social.comment", ada).await, 0);
    assert_eq!(
        channels_of(&app, "social.comment", member(CYRUS)).await,
        IN_APP
    );
    assert_eq!(channels_of(&app, "social.comment", member(DANA)).await, 0);
    // Being approved to join a group ("a new member" of a group one follows
    // in UNA): no email by default.
    assert_eq!(channels_of(&app, "groups.approved", ada).await, IN_APP);
    assert_eq!(
        channels_of(&app, "groups.invited", ada).await,
        IN_APP | EMAIL
    );
    // Brook's account takes no notification emails, whatever the kind.
    for kind in ["graph.followed", "graph.friend_requested", "social.reply"] {
        assert_eq!(channels_of(&app, kind, brook).await, IN_APP, "{kind}");
    }
    // Emails about mentions are off for everyone, also for Eli.
    assert_eq!(channels_of(&app, "social.mentioned", eli).await, IN_APP);
    assert_eq!(channels_of(&app, "social.mentioned", org).await, IN_APP);
    assert_eq!(channels_of(&app, "social.reply", eli).await, IN_APP | EMAIL);

    // The delivery path itself: a newcomer follows Ada and Brook.
    let fan = app.member("fan").await;
    let follow = |profile: i64| {
        let (app, auth) = (&app, &fan.auth);
        async move {
            let reply = app
                .post(
                    &format!("/api/v1/profiles/{profile}/follow"),
                    auth,
                    serde_json::json!({}),
                )
                .await;
            assert!(reply.status.is_success(), "{}", reply.body);
            app.kernel.run_pending().await.unwrap();
            // As if the hold before a notification email had passed.
            sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'notify.email'")
                .execute(app.state().db().rw())
                .await
                .unwrap();
            app.kernel.run_pending().await.unwrap();
        }
    };
    let sent = || async {
        app.emails()
            .await
            .into_iter()
            .filter(|e| e.to.ends_with("@example.test"))
            .map(|e| e.to)
            .collect::<Vec<_>>()
    };
    follow(ada).await;
    follow(brook).await;
    let told: Vec<(i64, i16)> = sqlx::query_as(
        "SELECT recipient_id, channels FROM notifications WHERE kind = 'graph.followed' ORDER BY recipient_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(told, [(ada, IN_APP), (brook, IN_APP)], "in the app only");
    assert!(sent().await.is_empty(), "{:?}", sent().await);
    // And her organization, which gets the email: the path does send.
    follow(org).await;
    assert_eq!(sent().await, ["ada@example.test"]);
}

/// A member's "off" holds when an admin later changes the site's default
/// in una-rs, also where it was the default when imported; an "on" that
/// was UNA's default is the settings page's snapshot, not a choice, and
/// isn't written, not even once una-rs's default has moved away from it.
/// In the app, one setting's switch doesn't stand in for another's answer.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_off_is_kept_and_a_default_on_is_not_a_choice(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "choices", None).await;
    // Comments on timeline posts in the app are on by default here (and
    // allowed), on posts switched off for everyone. Ada switches the first
    // off: UNA shows her neither.
    source
        .run("UPDATE bx_notifications_settings SET value = 1 WHERE id = 40")
        .await;
    source
        .run("INSERT INTO bx_notifications_settings2users (user_id, setting_id, active) VALUES (1, 40, 0)")
        .await;
    // Cyrus opened the settings page: email about followers, on as it is
    // by default.
    source
        .run("INSERT INTO bx_notifications_settings2users (user_id, setting_id, active) VALUES (3, 8, 1)")
        .await;
    let app = app(&pool).await;
    let first = import(&app, &source.url(), false).await;
    let (ada, cyrus, dana, eli, org) = (
        member(ADA),
        member(CYRUS),
        member(DANA),
        member(ELI),
        member(ORG),
    );

    // In the app: allowed and on for the site (the timeline's setting is),
    // which is what the kind declares, so no row; off for Ada.
    let defaults = site_defaults(&pool).await;
    assert!(
        !defaults
            .iter()
            .any(|d| d.starts_with("social.comment/in_app")),
        "{defaults:?}"
    );
    assert!(
        choices(&pool, ada)
            .await
            .contains(&"social.comment/in_app/false".to_owned())
    );
    assert_eq!(channels_of(&app, "social.comment", ada).await & IN_APP, 0);
    assert_eq!(channels_of(&app, "social.comment", org).await, IN_APP);
    // Cyrus's "on" in the app is now UNA's default: not a choice.
    assert_eq!(choices(&pool, cyrus).await, ["social.comment/email/true"]);
    accounted(&first, "notification_default");
    accounted(&first, "notification_pref");

    // Eli's "off" for comments by email was the site's default too. The
    // admin, in una-rs, turns the default on: Eli still gets none, others do.
    assert_eq!(channels_of(&app, "social.comment", eli).await, IN_APP);
    assert_eq!(channels_of(&app, "social.comment", org).await, IN_APP);
    sqlx::query(
        "UPDATE notification_defaults SET enabled = true, updated_at = now()
         WHERE kind = 'social.comment' AND channel = 'email'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(channels_of(&app, "social.comment", eli).await, IN_APP);
    assert_eq!(
        channels_of(&app, "social.comment", org).await,
        IN_APP | EMAIL
    );
    // And emails about followers off by default: Cyrus's and Dana's "on"
    // from UNA's settings page differ from una-rs's default now, and still
    // aren't choices.
    sqlx::query(
        "INSERT INTO notification_defaults (kind, channel, enabled, allowed)
         VALUES ('graph.followed', 'email', false, true)",
    )
    .execute(&pool)
    .await
    .unwrap();
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        let prefs = accounted(&again, "notification_pref");
        assert_eq!((prefs.imported, prefs.removed), (0, 0), "{prefs:?}");
        for profile in [cyrus, dana] {
            let own = choices(&pool, profile).await;
            assert!(
                !own.iter().any(|c| c.starts_with("graph.followed")),
                "{own:?}"
            );
        }
        assert_eq!(
            choices(&pool, eli).await,
            ["social.comment/email/false", "social.mentioned/email/false"]
        );
        assert_eq!(channels_of(&app, "social.comment", eli).await, IN_APP);
        assert_eq!(channels_of(&app, "graph.followed", org).await, IN_APP);
    }
}

/// A second run with the same source writes nothing: not the defaults, the
/// choices, what the importer remembers of them, nor an account. A full
/// run neither.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notification_settings_import_again_unchanged(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let first = notify_snapshot(&pool).await;
    for full in [false, true] {
        let again = import(&app, &source, full).await;
        assert_eq!(notify_snapshot(&pool).await, first, "full: {full}");
        for entity in ["notification_default", "notification_pref"] {
            let counts = accounted(&again, entity);
            assert_eq!((counts.imported, counts.removed), (0, 0), "{entity}");
            assert!(
                !counts.notes.contains_key("changed_in_una_rs"),
                "{counts:?}"
            );
        }
        assert_eq!(
            skipped(counts(&again, "notification_default")),
            [("as_declared", 27)]
        );
        assert_eq!(
            skipped(counts(&again, "notification_pref")),
            [("as_una_default", 2)]
        );
        assert_eq!(again.notification_settings.settings_read, 66);
        assert_eq!(again.notification_settings.choices_read, 17);
    }
}

/// What a member or an admin changed in una-rs after the import stays: a
/// choice changed or taken back, a default changed or put back to what the
/// kind declares, and rows they made that the importer never wrote. When
/// the source's answers change afterwards, the rows that still are what the
/// importer wrote follow, and the others stay.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notification_changes_made_in_una_rs_survive_the_import(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "changes", None).await;
    let app = app(&pool).await;
    // Before the first import the admin switched push about reposts off
    // for everyone, where UNA has it allowed and off by default.
    sqlx::query(
        "INSERT INTO notification_defaults (kind, channel, enabled, allowed)
         VALUES ('timeline.reposted', 'push', true, false)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let first = import(&app, &source.url(), false).await;
    assert!(
        site_defaults(&pool)
            .await
            .contains(&"timeline.reposted/push/true/false".to_owned()),
        "a default the admin set before the import is theirs"
    );
    assert_eq!(
        skipped(accounted(&first, "notification_default")),
        [("as_declared", 27), ("set_in_una_rs", 1)]
    );

    // Ada signs in and changes her mind: emails about followers on again,
    // reactions back to the site's default, and a choice UNA knows nothing
    // of. Brook makes one too.
    let (ada, brook, cyrus, eli) = (member(ADA), member(BROOK), member(CYRUS), member(ELI));
    let ada_auth = sign_in(&app, "ada@example.test", "correct horse").await;
    let change = app
        .put(
            "/api/v1/me/notification-settings",
            &ada_auth,
            serde_json::json!({ "changes": [
                { "kind": "graph.followed", "channel": "email", "enabled": true },
                { "kind": "social.reacted", "channel": "email", "enabled": null },
                { "kind": "social.reply", "channel": "push", "enabled": false },
            ] }),
        )
        .await;
    assert_eq!(change.status, StatusCode::OK, "{}", change.body);
    sqlx::query(
        "INSERT INTO notification_prefs (profile_id, kind, channel, enabled) VALUES ($1, 'social.reply', 'email', true)",
    )
    .bind(brook)
    .execute(&pool)
    .await
    .unwrap();
    // The admin allows emails about mentions again and puts comments by
    // email back to what the kind declares, which removes the row.
    sqlx::query(
        "UPDATE notification_defaults SET allowed = true, updated_at = now()
         WHERE kind = 'social.mentioned' AND channel = 'email'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "DELETE FROM notification_defaults WHERE kind = 'social.comment' AND channel = 'email'",
    )
    .execute(&pool)
    .await
    .unwrap();

    let expected_defaults = [
        "graph.befriended/push/true/false",
        "graph.friend_requested/push/true/false",
        "groups.approved/email/false/true",
        "social.comment/in_app/false/true",
        "social.mentioned/email/true/true",
        "social.reacted/push/true/false",
        "timeline.reposted/push/true/false",
    ];
    let expected_ada = ["graph.followed/email/true", "social.reply/push/false"];
    let expected_brook = ["social.reply/email/true", "timeline.reposted/push/true"];
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        assert_eq!(
            site_defaults(&pool).await,
            expected_defaults,
            "full: {full}"
        );
        assert_eq!(choices(&pool, ada).await, expected_ada, "full: {full}");
        assert_eq!(choices(&pool, brook).await, expected_brook, "full: {full}");
        let defaults = accounted(&again, "notification_default");
        assert_eq!(
            (defaults.imported, defaults.removed),
            (0, 0),
            "{defaults:?}"
        );
        // The admin's own row from before the import, each run.
        assert_eq!(defaults.skipped.get("set_in_una_rs"), Some(&1));
        let prefs = accounted(&again, "notification_pref");
        assert_eq!((prefs.imported, prefs.removed), (0, 0), "{prefs:?}");
    }
    assert_eq!(
        channels_of(&app, "graph.followed", ada).await,
        IN_APP | EMAIL,
        "her later choice is what counts"
    );

    // Then UNA's answers change.
    for change in [
        // Ada has email about likes on again: all on, UNA's default, so no
        // row is called for. She took the row back herself; it stays out.
        "UPDATE bx_notifications_settings2users SET active = 1 WHERE user_id = 1 AND setting_id = 32",
        // Eli has email about mentions on again, as the default: his row,
        // still as written, goes.
        "UPDATE bx_notifications_settings2users SET active = 1 WHERE user_id = 5 AND setting_id = 2",
        // Cyrus switches email about comments on timeline posts off: his
        // row, still as written, follows.
        "UPDATE bx_notifications_settings2users SET active = 0 WHERE user_id = 3 AND setting_id = 41",
        // Brook switches email about replies off in UNA. In una-rs he has a
        // row of his own, which the importer never wrote: it stays.
        "INSERT INTO bx_notifications_settings2users (user_id, setting_id, active) VALUES (2, 29, 0)",
        // Mentions by email are allowed again in UNA. The admin changed
        // that row in una-rs meanwhile: it stays theirs.
        "UPDATE bx_notifications_settings SET active = 1 WHERE id = 2",
        // Friendship is no longer hidden from push, and off by default: both
        // kinds' rows, still as written, follow.
        "UPDATE sys_options SET value = '' WHERE name = 'bx_notifications_events_hide_push'",
        "UPDATE bx_notifications_settings SET value = 0 WHERE id = 6",
        // A new member of a group by email is on again, as the kind
        // declares: the row, still as written, goes.
        "UPDATE bx_notifications_settings SET value = 1 WHERE id = 65",
    ] {
        source.run(change).await;
    }
    let expected_defaults = [
        "graph.befriended/push/false/true",
        "graph.friend_requested/push/false/true",
        "social.comment/in_app/false/true",
        "social.mentioned/email/true/true",
        "social.reacted/push/true/false",
        "timeline.reposted/push/true/false",
    ];
    let expected_cyrus = ["social.comment/email/false", "social.comment/in_app/true"];
    let after = import(&app, &source.url(), false).await;
    assert_eq!(site_defaults(&pool).await, expected_defaults);
    let defaults = accounted(&after, "notification_default");
    assert_eq!(
        (defaults.imported, defaults.removed),
        (2, 1),
        "{defaults:?}"
    );
    assert_eq!(notes(defaults), [("changed_in_una_rs", 1), ("mixed", 3)]);
    assert_eq!(
        skipped(defaults),
        [("as_declared", 28), ("set_in_una_rs", 1)]
    );
    assert_eq!(choices(&pool, ada).await, expected_ada);
    assert_eq!(choices(&pool, brook).await, expected_brook);
    assert_eq!(choices(&pool, cyrus).await, expected_cyrus);
    assert_eq!(choices(&pool, eli).await, ["social.comment/email/false"]);
    let prefs = accounted(&after, "notification_pref");
    assert_eq!((prefs.imported, prefs.removed), (1, 1), "{prefs:?}");
    assert_eq!(prefs.notes.get("changed_in_una_rs"), Some(&1));
    // Dana's followers and Ada's reactions in the app as before, and now
    // Eli's mentions; Brook's replies are his own.
    assert_eq!(
        skipped(prefs),
        [("as_una_default", 3), ("set_in_una_rs", 1)]
    );
    // And that is where it rests.
    let settled = import(&app, &source.url(), true).await;
    for entity in ["notification_default", "notification_pref"] {
        let counts = accounted(&settled, entity);
        assert_eq!((counts.imported, counts.removed), (0, 0), "{entity}");
    }
    assert_eq!(site_defaults(&pool).await, expected_defaults);
    assert_eq!(choices(&pool, ada).await, expected_ada);
    assert_eq!(choices(&pool, brook).await, expected_brook);
    assert_eq!(choices(&pool, cyrus).await, expected_cyrus);
}

/// Rows whose settings or choices the source no longer has go on the next
/// run, full or not, while they are what the importer wrote; one changed
/// in una-rs since stays and is no longer the importer's. Choices of a
/// profile a full run finds gone from UNA go with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn notification_rows_the_source_lost_go_on_the_next_run(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "lost", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let (ada, brook, cyrus, eli) = (member(ADA), member(BROOK), member(CYRUS), member(ELI));
    // In una-rs meanwhile: Ada has emails about followers on again, and the
    // admin allows emails about mentions.
    sqlx::query(
        "UPDATE notification_prefs SET enabled = true WHERE profile_id = $1 AND kind = 'graph.followed'",
    )
    .bind(ada)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE notification_defaults SET allowed = true, updated_at = now()
         WHERE kind = 'social.mentioned' AND channel = 'email'",
    )
    .execute(&pool)
    .await
    .unwrap();
    for loss in [
        // Brook's and Ada's rows about reposts and followers.
        "DELETE FROM bx_notifications_settings2users WHERE user_id = 2 AND setting_id = 45",
        "DELETE FROM bx_notifications_settings2users WHERE user_id = 1 AND setting_id = 8",
        // The handlers of new group members and of mentions, with their
        // settings: Eli's row about mentions now names a setting UNA
        // doesn't have.
        "DELETE FROM bx_notifications_settings WHERE handler_id IN (2, 17)",
        "DELETE FROM bx_notifications_handlers WHERE id IN (2, 17)",
    ] {
        source.run(loss).await;
    }

    let next = import(&app, &source.url(), false).await;
    let defaults = accounted(&next, "notification_default");
    // Of the 35, the three channels each of mentions and new members.
    assert_eq!(
        (defaults.read, defaults.imported, defaults.removed),
        (29, 0, 1)
    );
    let site = site_defaults(&pool).await;
    assert!(
        !site.iter().any(|d| d.starts_with("groups.approved")),
        "as written, so gone: {site:?}"
    );
    assert!(
        site.contains(&"social.mentioned/email/true/true".to_owned()),
        "changed by the admin since, so kept: {site:?}"
    );
    let prefs = accounted(&next, "notification_pref");
    assert_eq!((prefs.imported, prefs.removed), (0, 2), "{prefs:?}");
    assert!(choices(&pool, brook).await.is_empty(), "as written");
    assert_eq!(choices(&pool, eli).await, ["social.comment/email/false"]);
    assert_eq!(
        choices(&pool, ada).await,
        ["graph.followed/email/true", "social.reacted/email/false"],
        "changed by Ada since"
    );
    assert_eq!(
        next.notification_settings
            .choices_left_out
            .get("no_setting"),
        Some(&2)
    );
    // None of the five is the importer's any more.
    let remembered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM import_ids WHERE entity LIKE 'notification%'
           AND (written->>'kind' IN ('groups.approved', 'social.mentioned', 'timeline.reposted')
                OR (written->>'kind' = 'graph.followed' AND id = $1))
           AND NOT (entity = 'notification_default' AND written->>'kind' = 'timeline.reposted')",
    )
    .bind(ada)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remembered, 0);
    // So the row Ada changed is hers for good: UNA's "off", back again,
    // finds a row the importer never wrote.
    source
        .run("INSERT INTO bx_notifications_settings2users (user_id, setting_id, active) VALUES (1, 8, 0)")
        .await;
    let back = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&back, "notification_pref")
            .skipped
            .get("set_in_una_rs"),
        Some(&1)
    );
    assert!(
        choices(&pool, ada)
            .await
            .contains(&"graph.followed/email/true".to_owned())
    );

    // Cyrus's profile goes from UNA. A full run finds it gone, and his
    // choices with it; an incremental one doesn't look.
    source.run("DELETE FROM sys_profiles WHERE id = 3").await;
    let incremental = import(&app, &source.url(), false).await;
    assert_eq!(counts(&incremental, "notification_pref").removed, 0);
    assert_eq!(choices(&pool, cyrus).await.len(), 2);
    let full = import(&app, &source.url(), true).await;
    let prefs = accounted(&full, "notification_pref");
    assert_eq!(prefs.removed, 2, "{prefs:?}");
    assert!(choices(&pool, cyrus).await.is_empty());
    let remembered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM import_ids WHERE entity = 'notification_pref' AND id = $1",
    )
    .bind(cyrus)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remembered, 0);
}

/// An account's email switches follow UNA while they are as the importer
/// left them; one a member changed in una-rs (an unsubscribe) stays, on
/// incremental and full runs, whatever UNA says. An account imported before
/// the switches were follows UNA where the switch still is the column's
/// default.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn account_switches_follow_una_until_changed_in_una_rs(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "switches", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    // `(email_notifications, email_news)` of an account.
    let switches = |email: &'static str| {
        let pool = &pool;
        async move {
            sqlx::query_as::<_, (bool, bool)>(
                "SELECT email_notifications, email_news FROM accounts WHERE email = $1::text::citext",
            )
            .bind(email)
            .fetch_one(pool)
            .await
            .unwrap()
        }
    };
    let (ada, brook, cyrus, eli) = (
        "ada@example.test",
        "brook@example.test",
        "cyrus@example.test",
        "eli@example.test",
    );
    assert_eq!(switches(ada).await, (true, true));
    assert_eq!(switches(brook).await, (false, false));

    // Ada unsubscribes from notification emails in una-rs; Brook, who had
    // them off in UNA, switches them on.
    for (email, password, on) in [
        (ada, "correct horse", false),
        (brook, "battery staple", true),
    ] {
        let auth = sign_in(&app, email, password).await;
        let change = app
            .patch(
                "/api/v1/me",
                &auth,
                serde_json::json!({ "email_notifications": on }),
            )
            .await;
        assert_eq!(change.status, StatusCode::OK, "{}", change.body);
    }
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(switches(ada).await, (false, true), "full: {full}");
        assert_eq!(switches(brook).await, (true, false), "full: {full}");
    }

    // UNA changes. Eli, untouched in una-rs, takes no notification emails
    // any more. Ada drops the news and Brook takes it, which bumps their
    // accounts' `changed` so that the next run reads them; the switches
    // they changed in una-rs differ from UNA's all the same. Cyrus's news
    // changes without a bump, as some of UNA's own code paths do.
    for change in [
        "UPDATE sys_accounts SET receive_updates = 0, changed = changed + 1000 WHERE id = 5",
        "UPDATE sys_accounts SET receive_news = 0, changed = changed + 1000 WHERE id = 1",
        "UPDATE sys_accounts SET receive_news = 1, changed = changed + 1000 WHERE id = 2",
        "UPDATE sys_accounts SET receive_news = 1 WHERE id = 3",
    ] {
        source.run(change).await;
    }
    import(&app, &source.url(), false).await;
    assert_eq!(switches(eli).await, (false, false), "follows UNA");
    assert_eq!(
        switches(ada).await,
        (false, false),
        "her own, and UNA's news"
    );
    assert_eq!(
        switches(brook).await,
        (true, true),
        "his own, and UNA's news"
    );
    assert_eq!(switches(cyrus).await, (true, false), "not read yet");
    import(&app, &source.url(), true).await;
    assert_eq!(switches(eli).await, (false, false));
    assert_eq!(switches(ada).await, (false, false));
    assert_eq!(switches(brook).await, (true, true));
    assert_eq!(switches(cyrus).await, (true, true), "a full run reads all");
    // UNA's notification emails for Ada: off, then on again. Her switch in
    // una-rs was never the importer's to move.
    for receive in [0, 1] {
        sqlx::query(
            "UPDATE sys_accounts SET receive_updates = ?, changed = changed + 1000 WHERE id = 1",
        )
        .bind(receive)
        .execute(&source.pool)
        .await
        .unwrap();
        import(&app, &source.url(), false).await;
        assert_eq!(switches(ada).await, (false, false), "UNA: {receive}");
    }
    // Settled: a further run, full or not, writes no account and nothing it
    // remembers of one.
    let settled = notify_snapshot(&pool).await;
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(notify_snapshot(&pool).await, settled, "full: {full}");
    }

    // Accounts as a version before this one imported them: nothing
    // remembered, the switches at the columns' defaults unless a member
    // changed one since. Brook's is at the default, so UNA's "off" comes;
    // Ada's isn't, so it stays hers; Eli's is at the default and UNA's "off"
    // comes.
    sqlx::query("UPDATE import_ids SET written = NULL WHERE entity = 'account'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE accounts SET email_notifications = true WHERE email = 'eli@example.test'")
        .execute(&pool)
        .await
        .unwrap();
    import(&app, &source.url(), true).await;
    assert_eq!(switches(brook).await, (false, true));
    assert_eq!(switches(ada).await, (false, false));
    assert_eq!(switches(eli).await, (false, false));
    // Remembered from here on: Brook switches them on again, and it holds.
    sqlx::query(
        "UPDATE accounts SET email_notifications = true WHERE email = 'brook@example.test'",
    )
    .execute(&pool)
    .await
    .unwrap();
    import(&app, &source.url(), true).await;
    assert_eq!(switches(brook).await, (true, true));
}

/// A stand-in for the messages module whose kind is off by default by
/// email and by push, as none of the real kinds is.
struct QuietMessages;

impl una_kernel::Module for QuietMessages {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "messages",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.notification(
            una_kernel::NotificationSpec::new::<una_kernel::NoData>(
                "messages.message",
                "Someone sent the recipient a private message.",
            )
            .channel(una_kernel::Channel::InApp, None)
            .email(false)
            .push(false),
        );
        r.translations(
            "en",
            r#"{
                "messages.notification.message.label": "A message",
                "messages.notification.message.email.subject": "{actor} wrote to you",
                "messages.notification.message.email.body": "{actor} wrote to you on {site}: {link}",
                "messages.notification.message.push.title": "{actor}",
                "messages.notification.message.push.body": "wrote to you"
            }"#,
        );
    }
}

/// A default is written where UNA's differs from what the kind declares,
/// not from "on": a kind that is off by default gets a row for UNA's "on"
/// and none for UNA's "off".
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_default_is_compared_with_what_the_kind_declares(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "declared", None).await;
    // The messenger's notifications: by email on by default (as installed),
    // by push off.
    source
        .run("UPDATE bx_notifications_settings SET value = 0 WHERE id = 48")
        .await;
    let app = app_with(&pool, Arc::new(QuietMessages)).await;
    let report = import(&app, &source.url(), false).await;
    let messages: Vec<String> = site_defaults(&pool)
        .await
        .into_iter()
        .filter(|d| d.starts_with("messages."))
        .collect();
    assert_eq!(messages, ["messages.message/email/true/true"]);
    let defaults = accounted(&report, "notification_default");
    assert_eq!((defaults.read, defaults.imported), (35, 9));
}

/// A UNA site without the notifications module: the step says so and
/// writes nothing, and the rest of the import runs as ever, the accounts'
/// email switches included. A site that has lost the module since an
/// earlier run keeps what that run brought.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_source_without_the_notifications_module_is_skipped(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let bare = Scratch::new(&fixture, "bare", Some("bx_notifications_")).await;
    let app = app(&pool).await;
    let report = import(&app, &bare.url(), false).await;

    assert!(report.notification_settings.not_installed);
    assert!(report.notification_settings.unmapped.is_empty());
    assert_eq!(report.notification_settings.settings_read, 0);
    assert!(!report.entities.contains_key("notification_default"));
    assert!(!report.entities.contains_key("notification_pref"));
    assert!(
        report
            .to_string()
            .contains("the source has no notifications module"),
        "{report}"
    );
    let rows = || async {
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM notification_defaults), (SELECT count(*) FROM notification_prefs),
                    (SELECT count(*) FROM import_ids WHERE entity LIKE 'notification%')",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert_eq!(rows().await, (0, 0, 0));
    // The rest came: the accounts with their switches, the edited template
    // counted (the module's own table isn't there to count).
    assert_eq!(counts(&report, "account").imported, 6);
    let off: Vec<String> =
        sqlx::query_scalar("SELECT email::text FROM accounts WHERE NOT email_notifications")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(off, ["brook@example.test"]);
    assert_eq!(
        (
            report.notification_settings.edited_email_templates,
            report.notification_settings.notification_templates
        ),
        (1, 0)
    );

    // With the module, and then without it again: nothing goes, also on a
    // full run.
    import(&app, &fixture, false).await;
    assert_eq!(rows().await, (8, 9, 17));
    let after = import(&app, &bare.url(), true).await;
    assert!(after.notification_settings.not_installed);
    assert_eq!(rows().await, (8, 9, 17));
}

/// `(visible_to, contactable_by)` of a profile.
async fn privacy(pool: &PgPool, profile: i64) -> (String, String) {
    sqlx::query_as("SELECT visible_to::text, contactable_by::text FROM profiles WHERE id = $1")
        .bind(profile)
        .fetch_one(pool)
        .await
        .unwrap()
}

const BAKERY: i64 = 11;
const SOCIETY: i64 = 12;
const FLO: i64 = 10;

/// The una-rs profile of a fixture person or organization.
fn of(legacy: i64) -> i64 {
    match legacy {
        BAKERY => profile(BAKERY, 1_750_001_100),
        SOCIETY => profile(SOCIETY, 1_750_001_200),
        FLO => profile(FLO, 1_750_000_700),
        other => member(other),
    }
}

/// The profiles' privacy and what the importer remembers of it, with each
/// row's `xmin`: a write that changes nothing shows.
async fn privacy_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', id, kind, visible_to, contactable_by, updated_at, xmin::text), ';'
                               ORDER BY id) FROM profiles),
            (SELECT string_agg(concat_ws(',', legacy_id, id, imported_at, written::text, xmin::text), ';'
                               ORDER BY legacy_id) FROM import_ids WHERE entity = 'profile'))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Who may see a person or an organization and who may contact it come as
/// UNA had them, or narrower where una-rs has no such audience, never
/// wider; what was narrowed is counted. Groups keep their own privacy.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_privacy_comes_as_una_had_it_or_narrower(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;
    for (who, legacy, visible_to, contactable_by) in [
        ("Ada: UNA's defaults", ADA, "public", "public"),
        ("Brook: friends, both", BROOK, "friends", "friends"),
        (
            "Cyrus: public, contacted by himself",
            CYRUS,
            "public",
            "private",
        ),
        (
            "Dana: selected friends and levels, which una-rs has not",
            DANA,
            "private",
            "private",
        ),
        ("Eli: me only", ELI, "private", "public"),
        ("Flo: members", FLO, "members", "public"),
        ("Ada's organization", ORG, "public", "public"),
        (
            "the closed organization: its fans",
            BAKERY,
            "friends",
            "public",
        ),
        (
            "the secret organization, contacted by its fans",
            SOCIETY,
            "private",
            "friends",
        ),
    ] {
        assert_eq!(
            privacy(&pool, of(legacy)).await,
            (visible_to.to_owned(), contactable_by.to_owned()),
            "{who}"
        );
    }
    // Dana's two and the society's secret; the bakery's and the society's
    // fans.
    let profiles = counts(&report, "profile");
    assert_eq!(
        profiles.notes.get("privacy_made_private"),
        Some(&3),
        "{profiles:?}"
    );
    assert_eq!(
        profiles.notes.get("closed_made_friends"),
        Some(&2),
        "{profiles:?}"
    );

    // A group's privacy is its `visibility`; it has no audiences of its
    // own, and nothing is remembered of them.
    let groups: Vec<(String, String, Option<serde_json::Value>)> = sqlx::query_as(
        "SELECT p.visible_to::text, p.contactable_by::text, i.written
         FROM profiles p JOIN import_ids i ON i.entity = 'profile' AND i.id = p.id
         WHERE p.kind = 'group'",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(groups.len(), 2);
    for group in &groups {
        assert_eq!(group, &("public".to_owned(), "public".to_owned(), None));
    }
    // What was written is remembered, for the runs to come.
    let written: serde_json::Value = sqlx::query_scalar(
        "SELECT written FROM import_ids WHERE entity = 'profile' AND legacy_id = $1",
    )
    .bind(BROOK)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        written,
        serde_json::json!({ "visible_to": "friends", "contactable_by": "friends" })
    );

    // And it holds: a guest gets Brook by name alone, and may not read
    // his connections; Ada's profile is open.
    let brook = app
        .get(&format!("/api/v1/profiles/{}", of(BROOK)), &Auth::None)
        .await;
    assert_eq!(brook.status, StatusCode::OK, "{}", brook.body);
    assert_eq!(
        (
            &brook.body["restricted"],
            &brook.body["about"],
            &brook.body["display_name"]
        ),
        (
            &serde_json::json!(true),
            &serde_json::json!(""),
            &serde_json::json!("Brook Ferrier")
        )
    );
    let ada = app
        .get(&format!("/api/v1/profiles/{}", of(ADA)), &Auth::None)
        .await;
    assert_eq!(ada.body["restricted"], false, "{}", ada.body);
    assert!(!ada.body["about"].as_str().unwrap().is_empty());
}

/// A second run over the same source writes no profile and nothing it
/// remembers of one, incremental or full.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_privacy_imports_again_unchanged(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    let first = privacy_snapshot(&pool).await;
    assert!(first.contains("friends"), "{first}");
    // Among them a profile whose source row has no time of change (the
    // society's `changed` is 0), so it has the time it was imported at:
    // that isn't taken for a change on the runs to come.
    let mysql = sqlx::MySqlPool::connect(&source).await.unwrap();
    let untimed: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM bx_organizations_data WHERE id = 3 AND changed = 0",
    )
    .fetch_one(&mysql)
    .await
    .unwrap();
    assert_eq!(untimed, 1, "the fixture's row without a time of change");
    let imported_at: bool = sqlx::query_scalar(
        "SELECT updated_at > now() - interval '1 hour' FROM profiles WHERE id = $1",
    )
    .bind(of(SOCIETY))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(imported_at, "it got the time it was imported at");
    for full in [false, true] {
        import(&app, &source, full).await;
        assert_eq!(privacy_snapshot(&pool).await, first, "full: {full}");
    }
}

/// The two settings are read whatever their columns hold. A number column
/// reads as its decimal text; a NULL, an empty value and anything else
/// that isn't a setting UNA knows are private, as UNA refuses them, and
/// counted; only a table without the column, which has no such setting,
/// leaves a profile open.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_privacy_reads_whatever_the_column_holds(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "privacy_types", None).await;
    for change in [
        // Who may see a person, as a number that may be missing: Brook's 5
        // and Dana's 6 stay, Ada's goes.
        "ALTER TABLE bx_persons_data MODIFY allow_view_to INT NULL",
        "UPDATE bx_persons_data SET allow_view_to = NULL WHERE id = 1",
        // Who may contact one, as text that may be missing or empty: Ada's
        // is NULL, Flo's empty.
        "ALTER TABLE bx_persons_data MODIFY allow_contact_to VARCHAR(16) NULL",
        "UPDATE bx_persons_data SET allow_contact_to = NULL WHERE id = 1",
        "UPDATE bx_persons_data SET allow_contact_to = '' WHERE id = 7",
        // An older UNA: organizations have no such column at all.
        "ALTER TABLE bx_organizations_data DROP COLUMN allow_contact_to",
    ] {
        sqlx::raw_sql(change)
            .execute(&source.pool)
            .await
            .unwrap_or_else(|e| panic!("{change}: {e}"));
    }
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let both =
        |visible_to: &str, contactable_by: &str| (visible_to.to_owned(), contactable_by.to_owned());
    for (who, legacy, expected) in [
        ("Ada: NULL, both", ADA, both("private", "private")),
        ("Brook: the number 5", BROOK, both("friends", "friends")),
        ("Cyrus: the number 3", CYRUS, both("public", "private")),
        ("Dana: the number 6", DANA, both("private", "private")),
        ("Eli: the number 2", ELI, both("private", "public")),
        (
            "Flo: the number 4, and an empty contact",
            FLO,
            both("members", "private"),
        ),
        (
            "Ada's organization: no contact column",
            ORG,
            both("public", "public"),
        ),
        (
            "the bakery: no contact column",
            BAKERY,
            both("friends", "public"),
        ),
        (
            "the society: no contact column",
            SOCIETY,
            both("private", "public"),
        ),
    ] {
        assert_eq!(privacy(&pool, of(legacy)).await, expected, "{who}");
    }
    // Ada's two, Dana's two, Flo's empty one and the society's secret; the
    // bakery's fans. A missing column is no setting, and isn't counted.
    let profiles = counts(&report, "profile");
    assert_eq!(
        profiles.notes.get("privacy_made_private"),
        Some(&6),
        "{profiles:?}"
    );
    assert_eq!(
        profiles.notes.get("closed_made_friends"),
        Some(&1),
        "{profiles:?}"
    );
    // A guest finds Ada by name alone, though UNA's column had nothing.
    let ada = app
        .get(&format!("/api/v1/profiles/{}", of(ADA)), &Auth::None)
        .await;
    assert_eq!(ada.body["restricted"], true, "{}", ada.body);
}

/// Each audience follows UNA while it still is what the importer wrote.
/// One a member changed in una-rs stays theirs, whatever UNA says later;
/// one they left alone follows a change made in UNA. A profile imported
/// before audiences were follows UNA where it still has the column's
/// `public`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profile_privacy_follows_una_until_changed_in_una_rs(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "privacy", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let both =
        |visible_to: &str, contactable_by: &str| (visible_to.to_owned(), contactable_by.to_owned());

    // Ada, public in UNA, keeps her profile to her friends in una-rs;
    // Brook, for friends in UNA, opens his, and who may write to him.
    for (email, password, legacy, changes) in [
        (
            "ada@example.test",
            "correct horse",
            ADA,
            serde_json::json!({ "visible_to": "friends" }),
        ),
        (
            "brook@example.test",
            "battery staple",
            BROOK,
            serde_json::json!({ "visible_to": "public", "contactable_by": "members" }),
        ),
    ] {
        let auth = sign_in(&app, email, password).await;
        let change = app
            .patch(&format!("/api/v1/profiles/{}", of(legacy)), &auth, changes)
            .await;
        assert_eq!(change.status, StatusCode::OK, "{}", change.body);
    }
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(
            privacy(&pool, of(ADA)).await,
            both("friends", "public"),
            "full: {full}"
        );
        assert_eq!(
            privacy(&pool, of(BROOK)).await,
            both("public", "members"),
            "full: {full}"
        );
    }

    // UNA changes. Cyrus and Flo, untouched in una-rs, follow. Ada's
    // profile goes to "me only" in UNA and stays her friends' here, while
    // who may contact her, which she left alone, follows. Brook's go to
    // members and to no one in UNA and stay as he set them.
    for change in [
        "UPDATE bx_persons_data SET allow_view_to = '5', allow_contact_to = '3' WHERE id = 3",
        "UPDATE bx_persons_data SET allow_view_to = '3' WHERE id = 7",
        "UPDATE bx_persons_data SET allow_view_to = '2', allow_contact_to = '5' WHERE id = 1",
        "UPDATE bx_persons_data SET allow_view_to = '4', allow_contact_to = '2' WHERE id = 2",
        "UPDATE bx_organizations_data SET allow_view_to = '3' WHERE id = 2",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(
            privacy(&pool, of(CYRUS)).await,
            both("friends", "public"),
            "follows UNA"
        );
        assert_eq!(
            privacy(&pool, of(FLO)).await,
            both("public", "public"),
            "follows UNA"
        );
        assert_eq!(
            privacy(&pool, of(BAKERY)).await,
            both("public", "public"),
            "follows UNA"
        );
        assert_eq!(
            privacy(&pool, of(ADA)).await,
            both("friends", "friends"),
            "hers, and UNA's contact"
        );
        assert_eq!(
            privacy(&pool, of(BROOK)).await,
            both("public", "members"),
            "his own"
        );
    }
    // Settled: a further run writes nothing.
    let settled = privacy_snapshot(&pool).await;
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(privacy_snapshot(&pool).await, settled, "full: {full}");
    }

    // Profiles as a version before this one imported them: nothing
    // remembered, and both audiences at the columns' `public` unless a
    // member changed one since, as Ada did her profile's. What is at the
    // default takes UNA's; hers stays.
    sqlx::query("UPDATE import_ids SET written = NULL WHERE entity = 'profile'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET contactable_by = 'public'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE profiles SET visible_to = 'public' WHERE id <> $1")
        .bind(of(ADA))
        .execute(&pool)
        .await
        .unwrap();
    import(&app, &source.url(), false).await;
    assert_eq!(privacy(&pool, of(ADA)).await, both("friends", "friends"));
    assert_eq!(privacy(&pool, of(BROOK)).await, both("members", "private"));
    assert_eq!(privacy(&pool, of(CYRUS)).await, both("friends", "public"));
    assert_eq!(privacy(&pool, of(DANA)).await, both("private", "private"));
    assert_eq!(
        privacy(&pool, of(SOCIETY)).await,
        both("private", "friends")
    );
    // Remembered from here on: Brook opens his profile again, and it holds.
    sqlx::query("UPDATE profiles SET visible_to = 'public' WHERE id = $1")
        .bind(of(BROOK))
        .execute(&pool)
        .await
        .unwrap();
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(
            privacy(&pool, of(BROOK)).await,
            both("public", "private"),
            "full: {full}"
        );
    }
}

/// `(locale, title, direction, enabled)` of every stored language.
async fn languages(pool: &PgPool) -> Vec<(String, String, String, bool)> {
    sqlx::query_as(
        "SELECT locale, title, direction, enabled FROM i18n_languages ORDER BY position, locale",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

async fn locale_of(pool: &PgPool, email: &str) -> String {
    sqlx::query_scalar("SELECT locale FROM accounts WHERE email = $1::text::citext")
        .bind(email)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Everything the languages step writes, and the accounts, for comparing
/// runs.
async fn languages_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', locale, title, direction, enabled, position, updated_at, xmin::text), ';'
                               ORDER BY locale) FROM i18n_languages),
            (SELECT string_agg(concat_ws(',', legacy_id, imported_at, written::text, xmin::text), ';' ORDER BY legacy_id)
               FROM import_ids WHERE entity = 'language'),
            (SELECT string_agg(concat_ws(',', id, locale, xmin::text), ';' ORDER BY id)
               FROM accounts))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// UNA's enabled languages that una-rs doesn't serve come as the site's
/// own, before the accounts and labels that are in them: Hebrew, which
/// una-rs has no catalog for, and Russian, which it ships one for and
/// offers; the row switches it on, as UNA had it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_sites_languages_come_with_it(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;

    // English is built in; German is switched off in UNA.
    let found = counts(&report, "language");
    assert_eq!((found.read, found.imported), (4, 2), "{found:?}");
    assert_eq!(skipped(found), [("disabled", 1), ("served", 1)]);
    assert_eq!((found.source_total, found.imported_total), (4, 2));
    let row = |l: &str, t: &str, d: &str| (l.to_owned(), t.to_owned(), d.to_owned(), true);
    assert_eq!(
        languages(&pool).await,
        [row("ru", "Русский", "ltr"), row("he", "עברית", "rtl")]
    );
    // UNA's default language is for an admin to choose here.
    assert_eq!(report.default_language_differs.as_deref(), Some("ru"));
    assert!(
        report.to_string().contains("default_language_differs: ru"),
        "{report}"
    );

    // The site serves them, on this server too.
    app.sync().await;
    let served = app.get("/api/v1/i18n", &Auth::None).await.body;
    assert_eq!(
        served,
        serde_json::json!({ "default": "en", "languages": [
            { "locale": "en", "title": "English", "direction": "ltr" },
            { "locale": "ru", "title": "Русский", "direction": "ltr" },
            { "locale": "he", "title": "עברית", "direction": "rtl" },
        ] })
    );

    // Accounts keep a language the site serves; German's and nobody's
    // become the default.
    for (email, locale) in [
        ("ada@example.test", "en"),
        ("brook@example.test", "ru"),
        ("eli@example.test", "he"),
        ("flo@example.test", "en"),
        ("cyrus@example.test", "en"),
    ] {
        assert_eq!(locale_of(&pool, email).await, locale, "{email}");
    }

    // And the labels of profile fields come in Russian, where a run before
    // languages were imported skipped them all as `unserved_locale`.
    let labels = counts(&report, "field_label");
    assert_eq!(labels.skipped.get("unserved_locale"), Some(&1), "German's");
    // The site's own wording is stored; what UNA says as the built-in
    // Russian catalog does needs no row.
    let in_russian: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM i18n_messages WHERE locale = 'ru' AND source = 'import' AND key NOT LIKE 'custom.%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(in_russian, 25);
    let catalog = app.get("/api/v1/i18n/ru-RU", &Auth::None).await.body;
    assert_eq!(
        (
            &catalog["messages"]["form.fields.hobbies"],
            &catalog["messages"]["list.Hobbies.2"],
            &catalog["direction"]
        ),
        (
            &serde_json::json!("Увлечения"),
            &serde_json::json!("Парусный спорт"),
            &serde_json::json!("ltr")
        )
    );
    // Under the site's labels is the catalog una-rs ships: the rest of
    // the site reads in Russian too, with nothing borrowed from English.
    assert_eq!(
        (
            &catalog["locale"],
            &catalog["messages"]["form.fields.birthday"],
            &catalog["messages"]["menu.settings"],
            &catalog["messages"]["problem.unauthenticated"],
            &catalog["plurals"],
        ),
        (
            &serde_json::json!("ru"),
            &serde_json::json!("День рождения"),
            &serde_json::json!("Настройки"),
            &serde_json::json!("Войдите, чтобы продолжить."),
            &serde_json::json!({}),
        )
    );
    // And a label the site worded its own way wins over the catalog's.
    let (ours, theirs): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT (SELECT message FROM i18n_messages WHERE locale = 'ru' AND key = 'form.fields.gender'),
                (SELECT message FROM i18n_messages WHERE locale = 'ru' AND key = 'form.fields.hobbies')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ours, None, "as the catalog words it: no row");
    assert_eq!(theirs.as_deref(), Some("Увлечения"));
    sqlx::query(
        "UPDATE i18n_messages SET message = 'Занятия' WHERE locale = 'ru' AND key = 'form.fields.hobbies'",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let catalog = app.get("/api/v1/i18n/ru", &Auth::None).await.body;
    assert_eq!(catalog["messages"]["form.fields.hobbies"], "Занятия");
    let german: i64 =
        sqlx::query_scalar("SELECT count(*) FROM i18n_messages WHERE locale NOT IN ('en', 'ru')")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(german, 0);
    // Brook reads the site in Russian.
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let me = app.get("/api/v1/me", &brook).await.body;
    assert_eq!(me["account"]["locale"], "ru");

    // With Russian as una-rs's default too, there is nothing to say.
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_kernel::SiteSettings {
                name: "UNA".into(),
                default_locale: "ru".into(),
            },
        )
        .await
        .unwrap();
    let again = import(&app, &source, false).await;
    assert_eq!(again.default_language_differs, None);
}

/// A run over an unchanged source writes no language and no account; what
/// an admin or a member changed in una-rs since stays; a language UNA
/// switches off later is not taken away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn languages_follow_una_until_changed_in_una_rs(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "languages", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let first = languages_snapshot(&pool).await;
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        assert_eq!(languages_snapshot(&pool).await, first, "full: {full}");
        let found = counts(&again, "language");
        assert_eq!((found.read, found.imported), (4, 0), "{found:?}");
        assert_eq!((found.source_total, found.imported_total), (4, 2));
        assert_eq!(skipped(found), [("disabled", 1), ("served", 1)]);
    }

    // UNA renames one: it follows, being as the importer wrote it.
    source
        .run("UPDATE sys_localization_languages SET Title = 'Русский язык' WHERE ID = 2")
        .await;
    let renamed = import(&app, &source.url(), false).await;
    assert_eq!(counts(&renamed, "language").imported, 1);
    assert_eq!(languages(&pool).await[0].1, "Русский язык");

    // An admin names Russian their way and switches Hebrew off; a member
    // chooses English. UNA renames both languages and touches the account.
    app.sync().await;
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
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
    for (locale, change) in [
        ("ru", serde_json::json!({ "title": "По-русски" })),
        ("he", serde_json::json!({ "enabled": false })),
    ] {
        let changed = app
            .patch(
                &format!("/api/v1/admin/i18n/languages/{locale}"),
                &boss.auth,
                change,
            )
            .await;
        assert_eq!(changed.status, StatusCode::OK, "{}", changed.body);
    }
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let chosen = app
        .patch("/api/v1/me", &brook, serde_json::json!({ "locale": "en" }))
        .await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.body);
    for change in [
        "UPDATE sys_localization_languages SET Title = 'Russian' WHERE ID = 2",
        "UPDATE sys_localization_languages SET Title = 'Hebrew' WHERE ID = 4",
        "UPDATE sys_accounts SET changed = changed + 1000 WHERE id IN (2, 5)",
    ] {
        source.run(change).await;
    }
    let row = |l: &str, t: &str, d: &str, on: bool| (l.to_owned(), t.to_owned(), d.to_owned(), on);
    for full in [false, true] {
        let kept = import(&app, &source.url(), full).await;
        assert_eq!(
            languages(&pool).await,
            [
                row("ru", "По-русски", "ltr", true),
                row("he", "עברית", "rtl", false)
            ],
            "full: {full}"
        );
        let found = counts(&kept, "language");
        assert_eq!(found.imported, 0, "{found:?}");
        assert_eq!(found.notes.get("changed_in_una_rs"), Some(&2), "{found:?}");
        assert_eq!(found.skipped.get("switched_off_in_una_rs"), None);
        // Brook's choice stays his. Eli's Hebrew, which the site no longer
        // serves, is the default now, as for anyone who registers.
        assert_eq!(locale_of(&pool, "brook@example.test").await, "en");
        assert_eq!(locale_of(&pool, "eli@example.test").await, "en");
    }

    // The admin deletes Hebrew: it doesn't come back.
    let deleted = app
        .delete("/api/v1/admin/i18n/languages/he", &boss.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let gone = import(&app, &source.url(), true).await;
    let found = counts(&gone, "language");
    assert_eq!(
        skipped(found),
        [("disabled", 1), ("removed_in_una_rs", 1), ("served", 1)]
    );
    assert_eq!((found.source_total, found.imported_total), (4, 1));
    assert_eq!(
        languages(&pool).await,
        [row("ru", "По-русски", "ltr", true)]
    );

    // UNA switches German on: it comes, after the others. Then UNA renames
    // it, and it follows; then switches it off again, and it stays, with
    // what the site worded in it.
    source
        .run("UPDATE sys_localization_languages SET Enabled = 1 WHERE ID = 3")
        .await;
    let german = import(&app, &source.url(), false).await;
    assert_eq!(counts(&german, "language").imported, 1);
    assert_eq!(languages(&pool).await[1], row("de", "Deutsch", "ltr", true));
    // Its one caption comes with it.
    let caption: String = sqlx::query_scalar(
        "SELECT message FROM i18n_messages WHERE locale = 'de' AND key = 'form.fields.hobbies'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(caption, "Hobbys");
    source
        .run("UPDATE sys_localization_languages SET Title = 'Deutsch (DE)', Direction = 'RTL' WHERE ID = 3")
        .await;
    import(&app, &source.url(), false).await;
    assert_eq!(
        languages(&pool).await[1],
        row("de", "Deutsch (DE)", "rtl", true)
    );
    source
        .run("UPDATE sys_localization_languages SET Enabled = 0 WHERE ID = 3")
        .await;
    for full in [false, true] {
        let off = import(&app, &source.url(), full).await;
        let found = counts(&off, "language");
        assert_eq!(found.notes.get("disabled_in_una"), Some(&1), "{found:?}");
        assert_eq!(
            languages(&pool).await[1],
            row("de", "Deutsch (DE)", "rtl", true),
            "full: {full}"
        );
    }
    // Or drops it altogether.
    source
        .run("DELETE FROM sys_localization_languages WHERE ID = 3")
        .await;
    let dropped = import(&app, &source.url(), true).await;
    assert_eq!(
        counts(&dropped, "language").notes.get("dropped_in_una"),
        Some(&1)
    );
    assert_eq!(languages(&pool).await.len(), 2);

    // Settled: nothing more is written.
    let settled = languages_snapshot(&pool).await;
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(languages_snapshot(&pool).await, settled, "full: {full}");
    }
}

/// A language una-rs has already, switched off by its admin, is not
/// switched on by an import, and one its admin deletes afterwards is not
/// imported in its place: it never was the importer's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn languages_una_rs_has_are_left_alone(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, enabled, position) VALUES
            ('ru', 'Русский (наш)', false, 1), ('he', 'Ivrit', true, 2)",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let report = import(&app, &source, false).await;
    let found = counts(&report, "language");
    assert_eq!(found.imported, 0, "{found:?}");
    assert_eq!(
        skipped(found),
        [
            ("disabled", 1),
            ("served", 2),
            ("switched_off_in_una_rs", 1)
        ]
    );
    let row = |l: &str, t: &str, on: bool| (l.to_owned(), t.to_owned(), "ltr".to_owned(), on);
    assert_eq!(
        languages(&pool).await,
        [row("ru", "Русский (наш)", false), row("he", "Ivrit", true)]
    );
    // Brook's Russian isn't served: the default. Eli's Hebrew is.
    assert_eq!(locale_of(&pool, "brook@example.test").await, "en");
    assert_eq!(locale_of(&pool, "eli@example.test").await, "he");
    // Russian is one of the site's languages all the same, and its
    // labels come, for when it is switched on: those the built-in
    // catalog doesn't word the same way.
    let in_russian: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM i18n_messages WHERE locale = 'ru' AND key NOT LIKE 'custom.%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(in_russian, 25);

    // The admin deletes both. They were met as una-rs's own, so no later
    // run brings UNA's in their place.
    sqlx::query("DELETE FROM i18n_languages")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    for full in [false, true] {
        let again = import(&app, &source, full).await;
        let found = counts(&again, "language");
        assert_eq!(found.imported, 0, "full: {full}: {found:?}");
        assert_eq!(
            skipped(found),
            [("disabled", 1), ("removed_in_una_rs", 2), ("served", 1)],
            "full: {full}"
        );
        assert_eq!((found.source_total, found.imported_total), (4, 0));
        assert!(languages(&pool).await.is_empty(), "full: {full}");
    }
}

/// Putting the site's languages in order before an import takes nothing:
/// Russian, which the list named, has no row and is still the importer's
/// to bring switched on, not one "switched off in una-rs".
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reorder_leaves_russian_for_the_import(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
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
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    let ordered = app
        .put(
            "/api/v1/admin/i18n/languages/order",
            &boss.auth,
            serde_json::json!({ "locales": ["ru", "en"] }),
        )
        .await;
    assert_eq!(ordered.status, StatusCode::OK, "{}", ordered.body);
    let row = |l: &str, t: &str, d: &str| (l.to_owned(), t.to_owned(), d.to_owned(), true);
    assert_eq!(languages(&pool).await, [row("en", "English", "ltr")]);

    let report = import(&app, &source, false).await;
    let found = counts(&report, "language");
    assert_eq!((found.read, found.imported), (4, 2), "{found:?}");
    assert_eq!(skipped(found), [("disabled", 1), ("served", 1)]);
    assert_eq!(
        languages(&pool).await,
        [
            row("en", "English", "ltr"),
            row("ru", "Русский", "ltr"),
            row("he", "עברית", "rtl")
        ]
    );
    assert_eq!(locale_of(&pool, "brook@example.test").await, "ru");
}

/// The messages module with a German catalog beside its own: a language
/// the server ships and the site is only offered.
struct GermanMessages;

impl una_kernel::Module for GermanMessages {
    fn manifest(&self) -> una_kernel::Manifest {
        una_messages::MessagesModule.manifest()
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        una_messages::MessagesModule.register(r);
        r.translations(
            "de",
            r#"{"messages.notification.message.label": "Jemand schreibt dir"}"#,
        );
    }
}

/// A default language that is a built-in one without a row (the setting
/// was written past the API) is served only while it is the default. An
/// import gives it its row, switched on, whatever UNA says of that
/// language, so that it stays when the default moves.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_default_without_a_row_is_given_one(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app_with(&pool, Arc::new(GermanMessages)).await;
    let set_default = |locale: &'static str| {
        let app = &app;
        async move {
            app.state()
                .settings()
                .update(
                    app.state().db(),
                    una_kernel::SiteSettings {
                        name: "UNA".into(),
                        default_locale: locale.into(),
                    },
                )
                .await
                .unwrap();
            app.sync().await;
        }
    };
    set_default("de").await;
    assert_eq!(app.state().i18n().locales("de"), ["de", "en"]);
    assert!(languages(&pool).await.is_empty());

    // German is switched off in UNA: the importer brings no German of
    // UNA's, and gives the site's default its row.
    let report = import(&app, &source, false).await;
    let found = counts(&report, "language");
    assert_eq!((found.read, found.imported), (4, 2), "{found:?}");
    assert_eq!(skipped(found), [("disabled", 1), ("served", 1)]);
    assert_eq!(found.notes.get("default_given_its_row"), Some(&1));
    let german: (String, bool) =
        sqlx::query_as("SELECT title, enabled FROM i18n_languages WHERE locale = 'de'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(german, ("Deutsch".to_owned(), true));
    assert_eq!(languages(&pool).await.len(), 3, "Russian, Hebrew, German");
    // Once: a second run finds the row and writes nothing.
    let first = languages_snapshot(&pool).await;
    let again = import(&app, &source, false).await;
    assert_eq!(
        counts(&again, "language")
            .notes
            .get("default_given_its_row"),
        None
    );
    assert_eq!(languages_snapshot(&pool).await, first);
    // The default moves: German was taken, and is still served.
    set_default("en").await;
    assert_eq!(app.state().i18n().locales("en"), ["en", "ru", "he", "de"]);
}

/// `una import` runs in a process without the change listener: nothing
/// tells it of the languages it wrote but its own re-read, on which the
/// accounts and labels that follow depend.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_command_serves_the_languages_it_just_imported(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    // As `una import` builds it: the server's modules, and no `spawn`.
    let registry = una_kernel::Registry::build(&una_server::standard_modules()).unwrap();
    let kernel = una_kernel::Kernel::new(
        una_kernel::Config::for_tests(),
        registry,
        una_db::Db::from_pool(pool.clone()),
        una_kernel::KernelOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(kernel.state().i18n().locales("en"), ["en"]);
    let options = Options {
        source,
        full: false,
        files: std::env::var_os("UNA_IMPORT_FILES").map(Into::into),
    };
    let report = una_importer::run(kernel.state(), &options).await.unwrap();
    assert_eq!(counts(&report, "language").imported, 2);
    assert_eq!(kernel.state().i18n().locales("en"), ["en", "ru", "he"]);
    // In the same run: accounts keep the languages that came with them...
    assert_eq!(locale_of(&pool, "brook@example.test").await, "ru");
    assert_eq!(locale_of(&pool, "eli@example.test").await, "he");
    // ...and the labels come in them.
    let labels = counts(&report, "field_label");
    assert_eq!(
        skipped(labels),
        [("built_in", 21), ("unserved_locale", 1)],
        "{labels:?}"
    );
    let in_russian: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM i18n_messages WHERE locale = 'ru' AND key NOT LIKE 'custom.%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(in_russian, 25);
}

/// An account whose UNA language una-rs doesn't serve, or that has none,
/// gets the site's default language, whichever that is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn accounts_without_a_served_language_get_the_sites_default(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    // The site's own Russian, and its default.
    sqlx::query("INSERT INTO i18n_languages (locale, title, position) VALUES ('ru', 'Русский', 1)")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_kernel::SiteSettings {
                name: "UNA".into(),
                default_locale: "ru".into(),
            },
        )
        .await
        .unwrap();
    let report = import(&app, &source, false).await;
    assert_eq!(
        report.default_language_differs, None,
        "UNA's is Russian too"
    );
    for (email, locale) in [
        // German, which UNA has switched off, and no language at all.
        ("flo@example.test", "ru"),
        ("cyrus@example.test", "ru"),
        // Languages the site serves stay.
        ("ada@example.test", "en"),
        ("brook@example.test", "ru"),
        ("eli@example.test", "he"),
    ] {
        assert_eq!(locale_of(&pool, email).await, locale, "{email}");
    }
}

/// A site holds 50 languages of its own: an import brings what fits,
/// counts the rest, and brings them once there is room. Russian, which
/// una-rs ships a catalog for, takes none of it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_import_keeps_to_the_languages_a_site_holds(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    // 50 of the site's own, `aa` to `bx`: no room for another.
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, position)
         SELECT chr(97 + n / 26) || chr(97 + n % 26), 'Language ' || n, n + 1
         FROM generate_series(0, 49) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let stored = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM i18n_languages")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    for full in [false, true] {
        let report = import(&app, &source, full).await;
        let found = counts(&report, "language");
        assert_eq!(
            skipped(found),
            [("disabled", 1), ("language_limit", 1), ("served", 1)],
            "full: {full}: {found:?}"
        );
        assert_eq!((found.source_total, found.imported_total), (4, 1));
        assert_eq!(stored().await, 51, "full: {full}");
    }
    let held: Vec<String> =
        sqlx::query_scalar("SELECT locale FROM i18n_languages WHERE locale IN ('ru', 'he')")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(held, ["ru"], "built in: its row isn't one the site added");
    assert_eq!(locale_of(&pool, "eli@example.test").await, "en");
    // Room is made: Hebrew comes.
    sqlx::query("DELETE FROM i18n_languages WHERE locale = 'aa'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let report = import(&app, &source, false).await;
    assert_eq!(counts(&report, "language").imported, 1);
    assert_eq!(stored().await, 51);
    assert_eq!(languages(&pool).await.last().unwrap().0, "he");
}

/// UNA's names that are one tag in una-rs are one language; a title or a
/// direction it can't use is the tag's own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn odd_languages_come_as_what_their_tags_say(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "odd_languages", None).await;
    // UNA's own connection has no strict mode: an enum it doesn't know is
    // stored empty.
    sqlx::raw_sql(
        "SET SESSION sql_mode = '';
         INSERT INTO sys_localization_languages (ID, Name, Flag, Title, Direction, LanguageCountry, Enabled) VALUES
           (5, 'pt_BR', 'br', 'Português (Brasil)', 'LTR', 'pt-BR', 1),
           (6, 'pt-br', 'br', 'Brasileiro', 'RTL', 'pt-BR', 1),
           (7, 'ar', '', '', '', 'ar-SA', 1),
           (8, 'fa', 'ir', 'Farsi\u{202E}', 'LTR', 'fa-IR', 1),
           (9, 'ur', 'pk', 'اردو', 'sideways', 'ur-PK', 1)",
    )
    .execute(&source.pool)
    .await
    .unwrap();
    let odd: Vec<(String, String)> = sqlx::query_as(
        "SELECT Name, CAST(Direction AS CHAR) FROM sys_localization_languages WHERE ID IN (7, 9) ORDER BY ID",
    )
    .fetch_all(&source.pool)
    .await
    .unwrap();
    assert_eq!(
        odd,
        [
            ("ar".to_owned(), String::new()),
            ("ur".to_owned(), String::new())
        ],
        "the source holds no direction for them"
    );

    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let found = counts(&report, "language");
    assert_eq!((found.read, found.imported), (9, 6), "{found:?}");
    assert_eq!(
        skipped(found),
        [("disabled", 1), ("duplicate", 1), ("served", 1)]
    );
    assert_eq!((found.source_total, found.imported_total), (9, 6));
    let row = |l: &str, t: &str, d: &str| (l.to_owned(), t.to_owned(), d.to_owned(), true);
    assert_eq!(
        languages(&pool).await,
        [
            row("ru", "Русский", "ltr"),
            row("he", "עברית", "rtl"),
            // The first of the two names; the second is counted.
            row("pt-br", "Português (Brasil)", "ltr"),
            // No title and no direction: the tag's.
            row("ar", "العربية", "rtl"),
            // A title that would reorder the list: the tag's. UNA's
            // direction, which it does name.
            row("fa", "فارسی", "ltr"),
            row("ur", "اردو", "rtl"),
        ]
    );
    // Again, nothing is written.
    let first = languages_snapshot(&pool).await;
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        assert_eq!(counts(&again, "language").imported, 0);
        assert_eq!(languages_snapshot(&pool).await, first, "full: {full}");
    }
}

/// Accounts imported before their language was remembered: a member's
/// later choice in una-rs is told apart from what the importer stored,
/// and stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_language_chosen_after_an_older_import_stays(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "older_locale", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    // As a version before languages were imported left it: nothing
    // remembered of the language, and UNA's name of it as it was. Dana's
    // was English.
    sqlx::query("UPDATE import_ids SET written = written - 'locale' WHERE entity = 'account'")
        .execute(&pool)
        .await
        .unwrap();
    // Brook chooses Hebrew in una-rs; Dana, English in UNA, Russian.
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let chosen = app
        .patch("/api/v1/me", &brook, serde_json::json!({ "locale": "he" }))
        .await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.body);
    sqlx::query("UPDATE accounts SET locale = 'ru' WHERE email = 'dana@example.test'")
        .execute(&pool)
        .await
        .unwrap();
    // UNA touches every account, and gives Cyrus, who had no language,
    // Russian.
    source
        .run("UPDATE sys_accounts SET changed = changed + 1000")
        .await;
    source
        .run("UPDATE sys_accounts SET lang_id = 2 WHERE id = 3")
        .await;
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        // Chosen in una-rs: neither what the older importer stored nor
        // what this one would.
        assert_eq!(
            locale_of(&pool, "brook@example.test").await,
            "he",
            "full: {full}"
        );
        assert_eq!(locale_of(&pool, "dana@example.test").await, "ru");
        // As the older import left them: the importer's still.
        assert_eq!(locale_of(&pool, "eli@example.test").await, "he");
        assert_eq!(locale_of(&pool, "ada@example.test").await, "en");
        // Changed in UNA since the older import, with nothing remembered
        // to tell that from a choice made here: left as it is.
        assert_eq!(locale_of(&pool, "cyrus@example.test").await, "en");
    }
    // Eli's is remembered now: UNA moves him to Russian, and he follows;
    // he then chooses English here, and that stays.
    source
        .run("UPDATE sys_accounts SET lang_id = 2, changed = changed + 1000 WHERE id = 5")
        .await;
    import(&app, &source.url(), false).await;
    assert_eq!(locale_of(&pool, "eli@example.test").await, "ru");
    sqlx::query("UPDATE accounts SET locale = 'en' WHERE email = 'eli@example.test'")
        .execute(&pool)
        .await
        .unwrap();
    source
        .run("UPDATE sys_accounts SET changed = changed + 1000 WHERE id = 5")
        .await;
    import(&app, &source.url(), false).await;
    assert_eq!(locale_of(&pool, "eli@example.test").await, "en");
}

/// The report's rows of the files of profiles, posts, discussions and
/// timeline posts. What was brought is remembered as one entity's rows.
const FILES: [&str; 7] = [
    "profile_picture",
    "profile_cover",
    "post_cover",
    "post_attachment",
    "discussion_attachment",
    "feed_post_attachment",
    "embedded_picture",
];

/// The fixture with its storage directory: `UNA_IMPORT_FILES` too.
fn fixture_files() -> Option<(String, std::path::PathBuf)> {
    Some((fixture()?, std::env::var_os("UNA_IMPORT_FILES")?.into()))
}

async fn import_from(
    app: &TestApp,
    source: &str,
    full: bool,
    files: Option<&std::path::Path>,
) -> Report {
    let options = Options {
        source: source.to_owned(),
        full,
        files: files.map(Into::into),
    };
    una_importer::run(app.state(), &options).await.unwrap()
}

/// The una-rs ids of the fixture's posts, discussions and timeline posts.
fn post(legacy: i64) -> i64 {
    Entity::Post
        .id(legacy, 1_750_000_000 + legacy * 10_000)
        .get()
}

fn discussion(legacy: i64) -> i64 {
    Entity::Discussion
        .id(legacy, 1_750_190_000 + legacy * 10_000)
        .get()
}

fn feed_post(legacy: i64) -> i64 {
    let date = match legacy {
        4 => 1_750_400_000,
        9 => 1_750_450_000,
        20 => 1_750_510_000,
        21 => 1_750_515_000,
        22 => 1_750_520_000,
        other => panic!("no fixture timeline post {other}"),
    };
    Entity::FeedPost.id(legacy, date).get()
}

/// The fixture's groups.
const WALKERS: i64 = 8;
const BAKERS: i64 = 9;

fn group(legacy: i64) -> i64 {
    match legacy {
        WALKERS => profile(WALKERS, 1_750_002_000),
        BAKERS => profile(BAKERS, 1_750_002_100),
        other => panic!("no fixture group {other}"),
    }
}

/// The names of a list of media as the API answers it, in order.
fn names(media: &serde_json::Value) -> Vec<String> {
    media
        .as_array()
        .unwrap_or_else(|| panic!("no list of media: {media}"))
        .iter()
        .map(|m| m["original_name"].as_str().unwrap().to_owned())
        .collect()
}

/// The names of the files an item holds, as its page answers them.
async fn media_of(app: &TestApp, path: &str, auth: &Auth) -> Vec<String> {
    let reply = app.get(path, auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.body);
    let item = if path.contains("/feed-posts/") {
        &reply.body["object"]
    } else {
        &reply.body
    };
    names(&item["media"])
}

/// The name of the file that is a profile's avatar or cover.
async fn picture_of(pool: &PgPool, profile: i64, column: &str) -> Option<String> {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT m.original_name FROM profiles p JOIN media m ON m.id = p.{column} WHERE p.id = $1"
    )))
    .bind(profile)
    .fetch_optional(pool)
    .await
    .unwrap()
}

/// The imported files and what holds them, with each row's `xmin`: a
/// write that changes nothing shows, and so does a file stored again.
async fn files_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', m.id, m.content_id, m.position, m.state, m.expires_at, m.size,
                                         m.xmin::text), ';' ORDER BY m.id)
             FROM media m WHERE m.id IN (SELECT id FROM import_ids WHERE entity = 'upload')),
            (SELECT count(*) FROM media),
            (SELECT string_agg(concat_ws(',', id, avatar_media_id, cover_media_id, xmin::text), ';' ORDER BY id)
             FROM profiles),
            (SELECT string_agg(concat_ws(',', id, cover_media_id), ';' ORDER BY id) FROM posts),
            (SELECT string_agg(concat_ws(',', entity, legacy_id, id, imported_at, xmin::text), ';'
                               ORDER BY entity, legacy_id) FROM import_ids WHERE entity = 'upload'),
            (SELECT count(*) FROM jobs WHERE kind LIKE 'media.%'))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Copies a directory with what is in it.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Profiles come with their pictures and covers, posts with their cover
/// and attachments, discussions and timeline posts with their
/// attachments, and a picture UNA's editor put into a text as an
/// attachment of the item. Each is shown to who may see what it belongs
/// to and to nobody else; what can't be brought is counted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profiles_and_items_bring_their_files(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    let report = import_from(&app, &source, false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();

    // Every file UNA ties to a profile or an item is brought or explained.
    type Expected = (&'static str, i64, u64, &'static [(&'static str, u64)]);
    let expected: [Expected; 7] = [
        (
            "profile_picture",
            9,
            4,
            &[
                // Cyrus's isn't in storage, Eli's path leaves it, Ghost
                // wasn't imported, Flo's has no storage row, Dana's is a
                // PDF.
                ("file_missing", 1),
                ("invalid_path", 1),
                ("no_profile", 1),
                ("no_stored_file", 1),
                ("not_an_image", 1),
            ],
        ),
        ("profile_cover", 4, 4, &[]),
        ("post_cover", 3, 2, &[("no_item", 1)]),
        (
            "post_attachment",
            // Cyrus's upload that names Ada's post isn't one of them.
            10,
            7,
            &[
                // The video's file is missing; a text file is no upload.
                ("file_missing", 1),
                ("no_item", 1),
                ("unsupported_type", 1),
            ],
        ),
        ("discussion_attachment", 5, 4, &[("no_item", 1)]),
        (
            "feed_post_attachment",
            8,
            6,
            &[("file_missing", 1), ("no_item", 1)],
        ),
        (
            "embedded_picture",
            0,
            5,
            // Ada's first editor picture is her post 1's and shown again
            // by her timeline post; one picture is another site's; and
            // Cyrus's post names a picture of Brook's.
            &[
                ("in_another_item", 1),
                ("not_una_storage", 1),
                ("other_member", 1),
            ],
        ),
    ];
    for (entity, source_total, imported, reasons) in expected {
        let counts = counts(&report, entity);
        assert_eq!(counts.source_total, source_total, "{entity}: {counts:?}");
        assert_eq!(counts.imported, imported, "{entity}: {counts:?}");
        assert_eq!(counts.imported_total, imported as i64, "{entity}");
        assert_eq!(skipped(counts), reasons, "{entity}");
    }
    // A post of a photo and no text is one here too; the one whose only
    // file is missing has nothing to show, like the one that had nothing.
    assert_eq!(
        skipped(counts(&report, "feed_post")),
        [("empty", 2), ("no_author", 1)]
    );
    let processing: i64 =
        sqlx::query_scalar("SELECT count(*) FROM media WHERE kind = 'image' AND state <> 'ready'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(processing, 0, "the worker made the pictures' copies");
    // Quiet: nobody is told of an imported file.
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
    assert!(app.emails().await.is_empty());

    let guest = Auth::None;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let stored = |path: &str| std::fs::read(files.join(path)).unwrap();

    // Profiles. Ada's are public: the file UNA kept is stored as it was, and
    // what anyone is sent is a copy made of it.
    let seen = app
        .get(&format!("/api/v1/profiles/{}", member(ADA)), &guest)
        .await;
    assert_eq!(seen.status, StatusCode::OK, "{}", seen.body);
    for (field, file) in [
        ("avatar", "bx_persons_pictures/a/b/ada-picture.png"),
        ("cover", "bx_persons_pictures/a/b/ada-cover.png"),
    ] {
        let url = seen.body[field]
            .as_str()
            .unwrap_or_else(|| panic!("Ada has no {field}: {}", seen.body));
        let (status, headers, _) = app.raw(url).await;
        assert_eq!(status, StatusCode::OK, "{url}");
        assert_eq!(headers["content-type"], "image/jpeg");
        let kept: (String, i64) = sqlx::query_as("SELECT mime, size FROM media WHERE id = $1")
            .bind(url.rsplit('/').next().unwrap().parse::<i64>().unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            kept,
            ("image/png".to_owned(), stored(file).len() as i64),
            "{field}"
        );
    }
    // Brook's profile is his friends': a guest gets his name and picture
    // and no cover, a friend the cover too.
    let brooks = format!("/api/v1/profiles/{}", member(BROOK));
    let stub = app.get(&brooks, &guest).await;
    assert_eq!(stub.body["restricted"], true, "{}", stub.body);
    assert!(stub.body["avatar"].is_string(), "{}", stub.body);
    assert!(stub.body["cover"].is_null(), "{}", stub.body);
    let whole = app.get(&brooks, &ada).await;
    assert_eq!(whole.body["restricted"], false, "{}", whole.body);
    assert!(whole.body["cover"].is_string(), "{}", whole.body);
    // An organization's and the groups'.
    for (id, column, name) in [
        (member(ORG), "avatar_media_id", "quill.jpg"),
        (member(ORG), "cover_media_id", "charts.jpg"),
        (group(WALKERS), "avatar_media_id", "walkers.jpg"),
        (group(BAKERS), "cover_media_id", "loaves.jpg"),
    ] {
        assert_eq!(
            picture_of(&pool, id, column).await.as_deref(),
            Some(name),
            "{id} {column}"
        );
    }
    // What wasn't brought leaves the profile without a picture, and Eli's
    // path out of the storage directory brought nothing in.
    for legacy in [CYRUS, DANA, ELI] {
        assert_eq!(
            picture_of(&pool, member(legacy), "avatar_media_id").await,
            None,
            "{legacy}"
        );
    }

    // Post 1: its cover, then its attachments in UNA's order (photos, the
    // later upload first, the sound, the file), then the editor's picture,
    // which the text no longer holds.
    let one = app.get(&format!("/api/v1/posts/{}", post(1)), &guest).await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert_eq!(one.body["cover"]["original_name"], "north-pier.png");
    assert_eq!(
        names(&one.body["media"]),
        [
            "lighthouse-door.png",
            "planks.png",
            "gulls.mp3",
            "ferry-timetable.pdf",
            "sketch.png"
        ]
    );
    let kinds: Vec<&str> = one.body["media"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["image", "image", "audio", "file", "image"]);
    assert!(!one.body["body_html"].as_str().unwrap().contains("img"));
    let (status, _, bytes) = app.raw(one.body["media"][3]["url"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(bytes, stored("bx_posts_files/a/b/timetable.pdf"));
    // Post 2 is for members, and so is its photo.
    let members_only = format!("/api/v1/posts/{}", post(2));
    assert_eq!(
        app.get(&members_only, &guest).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(media_of(&app, &members_only, &ada).await, ["rye.png"]);
    let photo: i64 = sqlx::query_scalar("SELECT id FROM media WHERE original_name = 'rye.png'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let direct = format!("/api/v1/media/{photo}");
    assert_eq!(app.get(&direct, &guest).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get(&direct, &ada).await.status, StatusCode::OK);
    // Post 3 is in the closed group: its members see the cover.
    let in_group = format!("/api/v1/posts/{}", post(3));
    assert_eq!(
        app.get(&in_group, &guest).await.status,
        StatusCode::NOT_FOUND
    );
    let theirs = app.get(&in_group, &brook).await;
    assert_eq!(theirs.body["cover"]["original_name"], "starter.png");

    // Post 6 was left without a name: its owner's upload is its photo.
    let unnamed = format!("/api/v1/posts/{}", post(6));
    assert_eq!(
        media_of(&app, &unnamed, &guest).await,
        ["shells-on-the-bench.png"]
    );
    // Post 9 is for Brook's friends, and so is the picture in its text,
    // whose `alt` holds a `>`. Cyrus's public post names that picture by
    // its id, which UNA serves only with its signature: it stays Brook's.
    let friends = format!("/api/v1/posts/{}", post(9));
    assert_eq!(
        app.get(&friends, &guest).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(media_of(&app, &friends, &ada).await, ["kitchen-plan.png"]);
    let plan: Vec<(i64, i64)> =
        sqlx::query_as("SELECT id, content_id FROM media WHERE original_name = 'kitchen-plan.png'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(plan.len(), 1, "stored once");
    assert_eq!(plan[0].1, post(9));
    let direct = format!("/api/v1/media/{}", plan[0].0);
    assert_eq!(app.get(&direct, &guest).await.status, StatusCode::NOT_FOUND);

    // Discussions: UNA's cover first, then the photo and the file, then
    // the picture in the text, which Ada uploaded as her organization;
    // lists carry no files.
    let first = format!("/api/v1/discussions/{}", discussion(1));
    assert_eq!(
        media_of(&app, &first, &guest).await,
        [
            "harbour-cafe.png",
            "map.png",
            "meeting-points.pdf",
            "compass.png"
        ]
    );
    let listed = app.get("/api/v1/discussions?limit=50", &guest).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    for item in listed.body["items"].as_array().unwrap() {
        assert_eq!(item["media"], serde_json::json!([]));
    }
    // The picture in discussion 2's text. Its category is the staff's.
    let second = format!("/api/v1/discussions/{}", discussion(2));
    assert_eq!(app.get(&second, &guest).await.status, StatusCode::NOT_FOUND);
    assert_eq!(media_of(&app, &second, &ada).await, ["chalkboard.png"]);
    // Discussion 3 is in the closed group.
    let closed = format!("/api/v1/discussions/{}", discussion(3));
    assert_ne!(app.get(&closed, &guest).await.status, StatusCode::OK);
    assert_eq!(media_of(&app, &closed, &brook).await, ["flour.png"]);

    // Timeline posts: photos, the video, the file.
    let fog = format!("/api/v1/feed-posts/{}", feed_post(4));
    assert_eq!(
        media_of(&app, &fog, &guest).await,
        ["fog-1.png", "fog-2.png", "tide.mp4", "fog-report.pdf"]
    );
    let shells = format!("/api/v1/feed-posts/{}", feed_post(20));
    assert_eq!(media_of(&app, &shells, &guest).await, ["shells.png"]);
    let knot = format!("/api/v1/feed-posts/{}", feed_post(22));
    assert_eq!(media_of(&app, &knot, &guest).await, ["knot.png"]);
    let dough = format!("/api/v1/feed-posts/{}", feed_post(9));
    assert_ne!(app.get(&dough, &guest).await.status, StatusCode::OK);
    assert_eq!(media_of(&app, &dough, &ada).await, ["dough.png"]);
    let nothing: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE id = $1")
        .bind(feed_post(21))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(nothing, 0, "a post of one missing file");
    // The feed shows an item's files with it.
    let feed = app.get("/api/v1/feeds/public?limit=50", &guest).await;
    assert_eq!(feed.status, StatusCode::OK, "{}", feed.body);
    let in_feed = feed.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["object"]["id"].as_str() == Some(feed_post(4).to_string().as_str()))
        .unwrap_or_else(|| panic!("the fog post isn't in the feed: {}", feed.body));
    assert_eq!(names(&in_feed["object"]["media"]).len(), 4);

    // Not brought: a reply's file, an upload never saved with a post, the
    // files of what wasn't imported, a type uploads don't take, and an
    // upload that names a post of someone else's.
    let stray: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM media
         WHERE original_name IN ('reply-scan.pdf', 'unsaved.png', 'ghost.png', 'ghost.jpg', 'notes.txt', 'eli.jpg',
                                 'intruder.png')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stray, 0);
}

/// A second run brings nothing and writes nothing, incremental or full,
/// and reads no file it has: with the storage directory emptied it finds
/// nothing missing that it didn't miss before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn files_import_again_unchanged_and_are_read_once(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    import_from(&app, &source, false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let first = files_snapshot(&pool).await;
    assert!(first.contains("upload"), "{first}");
    // UNA's storage directory with no file in it.
    let emptied = tempfile::tempdir().unwrap();
    for storage in std::fs::read_dir(&files).unwrap() {
        std::fs::create_dir(emptied.path().join(storage.unwrap().file_name())).unwrap();
    }
    for full in [false, true] {
        let again = import_from(&app, &source, full, Some(&files)).await;
        assert_eq!(files_snapshot(&pool).await, first, "full: {full}");
        let blind = import_from(&app, &source, full, Some(emptied.path())).await;
        assert_eq!(files_snapshot(&pool).await, first, "full: {full}, emptied");
        // A picture two items show is said to be the first one's on every
        // run that reads the second: a full one, timeline posts being read
        // once.
        assert_eq!(
            counts(&again, "embedded_picture")
                .skipped
                .get("in_another_item")
                .copied(),
            full.then_some(1),
            "full: {full}: {again}"
        );
        for entity in FILES {
            let (with, without) = (counts(&again, entity), counts(&blind, entity));
            assert_eq!(with.imported + with.removed, 0, "{entity}: {with:?}");
            assert_eq!(without.imported + without.removed, 0, "{entity}");
            // A file it went to read again would be missing now.
            assert_eq!(
                without.skipped.values().sum::<u64>(),
                with.skipped.values().sum::<u64>(),
                "{entity}, full: {full}: {without:?} and {with:?}"
            );
        }
    }
}

/// What a member changes in una-rs stays: a picture they replaced or
/// removed, a post whose cover or attachments they edited. What they left
/// alone follows UNA: another picture replaces the one imported, a new
/// attachment joins the others, and a full run removes what UNA dropped.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn files_follow_una_until_changed_in_una_rs(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "files", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let png = std::fs::read(files.join("bx_photos_photos/a/b/lighthouse.png")).unwrap();

    // Ada puts up a picture of her own and takes her cover down.
    let mine = app.upload(&ada, "mine.png", &png).await;
    assert_eq!(mine.status, StatusCode::CREATED, "{}", mine.body);
    let avatar = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", member(ADA)),
            &ada,
            serde_json::json!({ "media_id": mine.body["id"] }),
        )
        .await;
    assert_eq!(avatar.status, StatusCode::OK, "{}", avatar.body);
    let cover = app
        .delete(&format!("/api/v1/profiles/{}/cover", member(ADA)), &ada)
        .await;
    assert_eq!(cover.status, StatusCode::OK, "{}", cover.body);
    // And edits post 1: no cover, one of its photos and one of her own.
    let post_one = format!("/api/v1/posts/{}", post(1));
    let planks: i64 = sqlx::query_scalar("SELECT id FROM media WHERE original_name = 'planks.png'")
        .fetch_one(&pool)
        .await
        .unwrap();
    let added = app.upload(&ada, "added.png", &png).await;
    let edited = app
        .patch(
            &post_one,
            &ada,
            serde_json::json!({
                "cover_media_id": null,
                "media_ids": [planks.to_string(), added.body["id"]],
            }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    let hers = async |app: &TestApp| {
        assert_eq!(
            picture_of(&pool, member(ADA), "avatar_media_id")
                .await
                .as_deref(),
            Some("mine.png")
        );
        assert_eq!(picture_of(&pool, member(ADA), "cover_media_id").await, None);
        let one = app.get(&post_one, &Auth::None).await;
        assert!(one.body["cover"].is_null(), "{}", one.body);
        assert_eq!(names(&one.body["media"]), ["planks.png", "added.png"]);
    };
    for full in [false, true] {
        import_from(&app, &source.url(), full, Some(&files)).await;
        hers(&app).await;
        assert_eq!(
            picture_of(&pool, member(BROOK), "avatar_media_id")
                .await
                .as_deref(),
            Some("brook.jpg"),
            "full: {full}"
        );
    }

    // UNA changes. Ada and Brook both have new pictures there: hers stays
    // the one she put up here, his follows. Posts 1 and 2 get a photo each:
    // post 1's files are Ada's now, post 2 takes its. Post 3 has another
    // cover, and there is a new timeline post with a photo.
    for change in [
        "INSERT INTO bx_persons_pictures (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (10, 1, 'personpic0010', 'a/b/brook-cover.png', 'ada-new.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1751000010, 1751000010, 0),
           (11, 2, 'personpic0011', 'a/b/ada-cover.png', 'brook-new.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1751000020, 1751000020, 0)",
        "UPDATE bx_persons_data SET picture = 10 WHERE id = 1",
        "UPDATE bx_persons_data SET picture = 11 WHERE id = 2",
        "INSERT INTO bx_posts_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (6, 1, 'postphoto0006', 'a/b/rye.png', 'late-1.png', 'image/png', 'png', 90, '12x12', 1751000030, 1751000030, 0),
           (7, 2, 'postphoto0007', 'a/b/planks.png', 'late-2.png', 'image/png', 'png', 90, '14x10', 1751000040, 1751000040, 0)",
        "INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`) VALUES
           (6, 1, 'bx_posts_photos', 1, 1751000030, 0), (7, 2, 'bx_posts_photos', 2, 1751000040, 0)",
        "INSERT INTO bx_posts_covers (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (4, 1, 'postcover0004', 'a/b/pier-cover.png', 'starter-2.png', 'image/png', 'png', 100, '32x18', 1751000050, 1751000050, 0)",
        "UPDATE bx_posts_posts SET thumb = 4 WHERE id = 3",
        "UPDATE bx_posts_posts SET changed = 1751000050 WHERE id IN (1, 2, 3)",
        // UNA connects with an empty `sql_mode`, and leaves columns out.
        "SET SESSION sql_mode = '';
         INSERT INTO bx_timeline_events (id, owner_id, `system`, type, action, object_id, object_owner_id, object_privacy_view, content, title, description, date, published, reacted, status, status_admin, pinned, sticked, promoted) VALUES
           (30, 1, 0, 'timeline_common_post', '', 1, 1, '3', 'a:1:{s:4:\"text\";s:10:\"High tide.\";}', 'High tide.', '', 1751000060, 1751000060, 1751000060, 'active', 'active', 0, 0, 0)",
        "INSERT INTO bx_timeline_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (6, 1, 'feedphoto0006', 'a/b/fog-1.png', 'high-tide.png', 'image/png', 'png', 90, '18x12', 1751000060, 1751000060, 0)",
        "INSERT INTO bx_timeline_photos2events (id, event_id, media_id) VALUES (6, 30, 6)",
    ] {
        source.run(change).await;
    }
    let high_tide = format!(
        "/api/v1/feed-posts/{}",
        Entity::FeedPost.id(30, 1_751_000_060).get()
    );
    let post_two = format!("/api/v1/posts/{}", post(2));
    let post_three = format!("/api/v1/posts/{}", post(3));
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        hers(&app).await;
        assert_eq!(
            picture_of(&pool, member(BROOK), "avatar_media_id")
                .await
                .as_deref(),
            Some("brook-new.jpg"),
            "follows UNA"
        );
        assert_eq!(
            media_of(&app, &post_two, &ada).await,
            ["rye.png", "late-2.png"]
        );
        let three = app.get(&post_three, &brook).await;
        assert_eq!(three.body["cover"]["original_name"], "starter-2.png");
        assert_eq!(names(&three.body["media"]), Vec::<String>::new());
        assert_eq!(
            media_of(&app, &high_tide, &Auth::None).await,
            ["high-tide.png"]
        );
        // Ada's own picture and her post's own files are counted as hers.
        assert!(
            counts(&report, "profile_picture").skipped["changed_here"] >= 1,
            "{report}"
        );
        assert!(
            counts(&report, "post_attachment").skipped["changed_here"] >= 1,
            "{report}"
        );
    }
    // The pictures that were replaced are let go, for the cleanup to
    // remove: no longer anyone's picture, no longer on the post.
    let let_go: Vec<String> = sqlx::query_scalar(
        "SELECT original_name FROM media WHERE content_id IS NULL AND expires_at IS NOT NULL
         ORDER BY original_name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    for name in ["brook.jpg", "starter.png"] {
        assert!(let_go.iter().any(|n| n == name), "{name}: {let_go:?}");
    }
    // Settled: further runs write nothing.
    app.kernel.run_pending().await.unwrap();
    let settled = files_snapshot(&pool).await;
    for full in [false, true] {
        import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(files_snapshot(&pool).await, settled, "full: {full}");
    }

    // UNA drops files: Brook's cover and the organization's picture, Ada's
    // picture (she has her own here), post 3's cover, a photo of post 2
    // and one of post 1 (which Ada kept when she edited it), discussion
    // 1's cover and file, a photo of the fog post and the picture in
    // discussion 2's text.
    for change in [
        "UPDATE bx_persons_data SET cover = 0 WHERE id = 2",
        "UPDATE bx_persons_data SET picture = 0 WHERE id = 1",
        "UPDATE bx_organizations_data SET picture = 0 WHERE id = 1",
        "UPDATE bx_posts_posts SET thumb = 0 WHERE id = 3",
        "DELETE FROM sys_storage_ghosts WHERE object = 'bx_posts_photos' AND id IN (1, 3)",
        "UPDATE bx_forum_discussions SET thumb = 0 WHERE id = 1",
        "DELETE FROM sys_storage_ghosts WHERE object = 'bx_forum_files' AND id = 1",
        "DELETE FROM bx_timeline_photos2events WHERE event_id = 4 AND media_id = 2",
        "UPDATE bx_forum_discussions SET text = '<p>Who opens on Mondays?</p>' WHERE id = 2",
    ] {
        source.run(change).await;
    }
    let first = format!("/api/v1/discussions/{}", discussion(1));
    let second = format!("/api/v1/discussions/{}", discussion(2));
    let fog = format!("/api/v1/feed-posts/{}", feed_post(4));
    // An incremental run removes nothing.
    let report = import_from(&app, &source.url(), false, Some(&files)).await;
    assert!(report.entities.values().all(|c| c.removed == 0), "{report}");
    assert_eq!(files_snapshot(&pool).await, settled);
    // A full run removes what nobody changed here.
    let report = import_from(&app, &source.url(), true, Some(&files)).await;
    for (entity, removed) in [
        // The organization's. Ada's own picture stays.
        ("profile_picture", 1),
        ("profile_cover", 1),
        ("post_cover", 1),
        // Post 2's photo. Post 1's files are Ada's, and stay.
        ("post_attachment", 1),
        ("discussion_attachment", 2),
        ("feed_post_attachment", 1),
        ("embedded_picture", 1),
    ] {
        assert_eq!(
            counts(&report, entity).removed,
            removed,
            "{entity}: {report}"
        );
    }
    hers(&app).await;
    assert_eq!(
        picture_of(&pool, member(BROOK), "cover_media_id").await,
        None
    );
    assert_eq!(
        picture_of(&pool, member(BROOK), "avatar_media_id")
            .await
            .as_deref(),
        Some("brook-new.jpg")
    );
    assert_eq!(
        picture_of(&pool, member(ORG), "avatar_media_id").await,
        None
    );
    assert_eq!(
        picture_of(&pool, member(ORG), "cover_media_id")
            .await
            .as_deref(),
        Some("charts.jpg")
    );
    let three = app.get(&post_three, &brook).await;
    assert!(three.body["cover"].is_null(), "{}", three.body);
    assert_eq!(media_of(&app, &post_two, &ada).await, ["late-2.png"]);
    assert_eq!(
        media_of(&app, &first, &Auth::None).await,
        ["map.png", "compass.png"]
    );
    assert_eq!(media_of(&app, &second, &ada).await, Vec::<String>::new());
    assert_eq!(
        media_of(&app, &fog, &Auth::None).await,
        ["fog-1.png", "tide.mp4", "fog-report.pdf"]
    );
    // And nothing more on the runs after it.
    let after = files_snapshot(&pool).await;
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        assert!(report.entities.values().all(|c| c.removed == 0), "{report}");
        assert_eq!(files_snapshot(&pool).await, after, "full: {full}");
    }
}

/// Without the storage directory profiles and items come without their
/// files, each counted; a later run that has it brings them, also to the
/// timeline posts read before, and the post that is only a photo. What a
/// member deleted in between isn't brought back for its files.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_run_without_the_files_is_made_up_for(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    let report = import_from(&app, &source, false, None).await;
    for (entity, reasons) in [
        (
            "profile_picture",
            &[("no_files_dir", 8), ("no_profile", 1)][..],
        ),
        ("profile_cover", &[("no_files_dir", 4)]),
        ("post_cover", &[("no_files_dir", 2), ("no_item", 1)]),
        ("post_attachment", &[("no_files_dir", 9), ("no_item", 1)]),
        (
            "discussion_attachment",
            &[("no_files_dir", 4), ("no_item", 1)],
        ),
        (
            "feed_post_attachment",
            &[("no_files_dir", 7), ("no_item", 1)],
        ),
        (
            "embedded_picture",
            &[
                ("no_files_dir", 6),
                ("not_una_storage", 1),
                ("other_member", 1),
            ],
        ),
    ] {
        let counts = counts(&report, entity);
        assert_eq!(
            counts.imported + counts.imported_total as u64,
            0,
            "{entity}"
        );
        assert_eq!(skipped(counts), reasons, "{entity}");
    }
    // The items themselves are here.
    let guest = Auth::None;
    let post_one = format!("/api/v1/posts/{}", post(1));
    let one = app.get(&post_one, &guest).await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body["cover"].is_null());
    assert_eq!(names(&one.body["media"]), Vec::<String>::new());
    let fog = format!("/api/v1/feed-posts/{}", feed_post(4));
    assert_eq!(media_of(&app, &fog, &guest).await, Vec::<String>::new());
    // The post of a photo and no text has nothing to show yet.
    assert_eq!(
        skipped(counts(&report, "feed_post")),
        [("empty", 3), ("no_author", 1)]
    );
    // Brook deletes his timeline post in the meantime.
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let dough = format!("/api/v1/feed-posts/{}", feed_post(9));
    let deleted = app.delete(&dough, &brook).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);

    // The next run has the directory.
    let report = import_from(&app, &source, false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    for (entity, imported) in [
        ("profile_picture", 4),
        ("profile_cover", 4),
        ("post_cover", 2),
        ("post_attachment", 7),
        ("discussion_attachment", 4),
        // All but the deleted post's photo.
        ("feed_post_attachment", 5),
        ("embedded_picture", 5),
    ] {
        assert_eq!(
            counts(&report, entity).imported,
            imported,
            "{entity}: {report}"
        );
    }
    let one = app.get(&post_one, &guest).await;
    assert_eq!(one.body["cover"]["original_name"], "north-pier.png");
    assert_eq!(names(&one.body["media"]).len(), 5);
    assert_eq!(
        media_of(&app, &fog, &guest).await,
        ["fog-1.png", "fog-2.png", "tide.mp4", "fog-report.pdf"]
    );
    let shells = format!("/api/v1/feed-posts/{}", feed_post(20));
    assert_eq!(media_of(&app, &shells, &guest).await, ["shells.png"]);
    let knot = format!("/api/v1/feed-posts/{}", feed_post(22));
    assert_eq!(media_of(&app, &knot, &guest).await, ["knot.png"]);
    // The deleted post stays deleted, and its photo isn't stored.
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    assert_eq!(app.get(&dough, &ada).await.status, StatusCode::NOT_FOUND);
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM media WHERE original_name = 'dough.png'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(kept, 0);
    let attachments = &counts(&report, "feed_post_attachment").skipped;
    assert_eq!(attachments["deleted_in_una_rs"], 1, "{report}");
    assert_eq!(
        attachments["no_item"], 1,
        "the one never imported: {report}"
    );
    // Nobody was told of any of it.
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
}

/// An item holds as many files as una-rs lets one hold: the first ones in
/// UNA's order, the cover among them, and the rest are counted. The item
/// itself is imported.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn files_over_the_limit_are_counted(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_posts::PostsSettings {
                max_attachments: 3,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let report = import_from(&app, &source, false, Some(&files)).await;
    let one = app
        .get(&format!("/api/v1/posts/{}", post(1)), &Auth::None)
        .await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert_eq!(one.body["cover"]["original_name"], "north-pier.png");
    assert_eq!(
        names(&one.body["media"]),
        ["lighthouse-door.png", "planks.png"]
    );
    // The video, the sound, the PDF and the text file; and the picture in
    // the text.
    assert_eq!(
        skipped(counts(&report, "post_attachment")),
        [("no_item", 1), ("over_limit", 4)]
    );
    assert_eq!(counts(&report, "embedded_picture").skipped["over_limit"], 1);
    // Posts under the limit have all of theirs.
    let two = format!("/api/v1/posts/{}", post(2));
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    assert_eq!(media_of(&app, &two, &ada).await, ["rye.png"]);
    // A full run with room reads again what was over the limit and brings
    // it, after the ones held. The picture in the text went to Ada's
    // timeline post that shows it too: a file is one item's.
    app.state()
        .settings()
        .update(app.state().db(), una_posts::PostsSettings::default())
        .await
        .unwrap();
    import_from(&app, &source, true, Some(&files)).await;
    assert_eq!(
        media_of(&app, &format!("/api/v1/posts/{}", post(1)), &Auth::None).await,
        [
            "lighthouse-door.png",
            "planks.png",
            "gulls.mp3",
            "ferry-timetable.pdf"
        ]
    );
    assert_eq!(
        media_of(
            &app,
            &format!("/api/v1/feed-posts/{}", feed_post(4)),
            &Auth::None
        )
        .await,
        [
            "fog-1.png",
            "fog-2.png",
            "tide.mp4",
            "fog-report.pdf",
            "sketch.png"
        ]
    );
}

/// A storage row's path stays inside the storage directory, whatever it
/// says, and a file larger than an upload may be isn't read. Either is
/// counted, and the item comes without it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn paths_out_of_the_storage_and_large_files_are_refused(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "paths", None).await;
    // A copy of the storage with a secret beside it, and a photo of two
    // megabytes where uploads take one.
    let dir = tempfile::tempdir().unwrap();
    let storage = dir.path().join("storage");
    copy_dir(&files, &storage);
    let png = std::fs::read(files.join("bx_photos_photos/a/b/lighthouse.png")).unwrap();
    // A picture like any other, of a size no file of the fixture has.
    let mut secret = png.clone();
    secret.extend_from_slice(&[0; 4_321]);
    std::fs::write(dir.path().join("secret.png"), &secret).unwrap();
    let mut large = png.clone();
    large.resize(2 * 1024 * 1024, 0);
    std::fs::write(storage.join("bx_timeline_photos/a/b/fog-2.png"), &large).unwrap();
    let outside = dir.path().join("secret.png");
    for change in [
        // Up and out, to a file that exists; an absolute path; a path that
        // comes back in.
        "UPDATE bx_posts_photos SET path = '../../secret.png' WHERE id = 2".to_owned(),
        format!(
            "UPDATE bx_posts_covers SET path = '{}' WHERE id = 1",
            outside.display()
        ),
        "UPDATE bx_forum_photos SET path = 'a/../../bx_forum_photos/a/b/map.png' WHERE id = 1"
            .to_owned(),
        "UPDATE bx_persons_pictures SET path = 'a/b/../../../secret.png' WHERE id = 2".to_owned(),
        "UPDATE sys_images_editor SET path = '..' WHERE id = 2".to_owned(),
    ] {
        source.run(&change).await;
    }
    let app = TestApp::with_config(
        &pool,
        modules(Arc::new(una_messages::MessagesModule)),
        |config| {
            config.sections.get_mut("media").unwrap()["max_upload_mb"] = serde_json::json!(1);
        },
    )
    .await;
    let report = import_from(&app, &source.url(), false, Some(&storage)).await;
    for (entity, reason, times) in [
        ("post_attachment", "invalid_path", 1),
        ("post_cover", "invalid_path", 1),
        ("discussion_attachment", "invalid_path", 1),
        // Ada's cover.
        ("profile_cover", "invalid_path", 1),
        // Eli's picture, as in the fixture.
        ("profile_picture", "invalid_path", 1),
        ("embedded_picture", "invalid_path", 1),
        ("feed_post_attachment", "too_large", 1),
    ] {
        assert_eq!(
            counts(&report, entity).skipped.get(reason).copied(),
            Some(times),
            "{entity}: {report}"
        );
    }
    // The items are here, with the files that could be brought.
    let guest = Auth::None;
    let one = app.get(&format!("/api/v1/posts/{}", post(1)), &guest).await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.body);
    assert!(one.body["cover"].is_null(), "{}", one.body);
    assert_eq!(
        names(&one.body["media"]),
        [
            "planks.png",
            "gulls.mp3",
            "ferry-timetable.pdf",
            "sketch.png"
        ]
    );
    assert_eq!(
        media_of(
            &app,
            &format!("/api/v1/discussions/{}", discussion(1)),
            &guest
        )
        .await,
        ["harbour-cafe.png", "meeting-points.pdf", "compass.png"]
    );
    assert_eq!(
        media_of(
            &app,
            &format!("/api/v1/feed-posts/{}", feed_post(4)),
            &guest
        )
        .await,
        ["fog-1.png", "tide.mp4", "fog-report.pdf"]
    );
    assert_eq!(picture_of(&pool, member(ADA), "cover_media_id").await, None);
    // Nothing stored is the file outside.
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM media WHERE size = $1")
        .bind(secret.len() as i64)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stored, 0);
}

/// The id of the one file brought under a name.
async fn media_named(pool: &PgPool, name: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM media WHERE original_name = $1")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The files the importer brought, as they are: a write to one shows.
async fn brought_files(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT string_agg(concat_ws(',', m.id, m.content_id, m.position, m.expires_at, m.xmin::text), ';' ORDER BY m.id)
         FROM media m WHERE m.id IN (SELECT id FROM import_ids WHERE entity = 'upload')",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// A file is fetched only by who may see what it is attached to: the
/// files of an item in a closed group, of one that waits for a moderator
/// and of one for friends answer nobody else, guest or member.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn files_are_fetched_only_by_who_may_see_their_item(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    import_from(&app, &source, false, Some(&files)).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    // A member who is in no group and nobody's friend.
    let zed = app.member("zed").await;
    let fetch = async |name: &str, auth: &Auth| {
        let id = media_named(&pool, name).await;
        app.get(&format!("/api/v1/media/{id}"), auth).await.status
    };
    for (name, what, allowed) in [
        (
            "starter.png",
            "the cover of a post in the closed group",
            &brook,
        ),
        (
            "flour.png",
            "a discussion's photo in the closed group",
            &brook,
        ),
        (
            "dough.png",
            "a timeline post's photo in the closed group",
            &ada,
        ),
        // Cyrus's post waits for a moderator: Ada is one.
        ("pending.png", "the photo of a post awaiting review", &ada),
        ("kitchen-plan.png", "a picture in a post for friends", &ada),
    ] {
        assert_eq!(
            fetch(name, &Auth::None).await,
            StatusCode::NOT_FOUND,
            "a guest, {what}"
        );
        assert_eq!(
            fetch(name, &zed.auth).await,
            StatusCode::NOT_FOUND,
            "a member, {what}"
        );
        assert_eq!(fetch(name, allowed).await, StatusCode::OK, "{what}");
    }
    // Brook is neither the pending post's author nor a moderator.
    assert_eq!(fetch("pending.png", &brook).await, StatusCode::NOT_FOUND);
    // A post for members: any member, no guest.
    assert_eq!(fetch("rye.png", &Auth::None).await, StatusCode::NOT_FOUND);
    assert_eq!(fetch("rye.png", &zed.auth).await, StatusCode::OK);
    // The items themselves answer the same way, so no address is given.
    for path in [
        format!("/api/v1/posts/{}", post(3)),
        format!("/api/v1/posts/{}", post(4)),
        format!("/api/v1/posts/{}", post(9)),
        format!("/api/v1/discussions/{}", discussion(3)),
        format!("/api/v1/feed-posts/{}", feed_post(9)),
    ] {
        assert_ne!(
            app.get(&path, &zed.auth).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
}

/// A run that stored files and ended before recording them (versions
/// before the records were written with the files recorded them later)
/// leaves pictures, covers and attachments in place with nothing saying
/// the importer put them there. The next run takes them for its own: it
/// stores nothing again, counts nothing as changed here, and follows UNA
/// from there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn files_of_an_aborted_run_are_taken_up(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "aborted", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let before = brought_files(&pool).await;
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM import_ids WHERE entity = 'upload' ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(ids.len() > 30, "{}", ids.len());
    let files_as = |ids: Vec<i64>| async {
        sqlx::query_scalar::<_, String>(
            "SELECT string_agg(concat_ws(',', id, content_id, position, expires_at, xmin::text), ';' ORDER BY id)
             FROM media WHERE id = ANY($1)",
        )
        .bind(ids)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert_eq!(files_as(ids.clone()).await, before);
    sqlx::query("DELETE FROM import_ids WHERE entity = 'upload'")
        .execute(&pool)
        .await
        .unwrap();

    // An incremental run looks at every profile: their pictures and covers
    // are the importer's again, not their members'.
    let report = import_from(&app, &source.url(), false, Some(&files)).await;
    for entity in ["profile_picture", "profile_cover"] {
        let counts = counts(&report, entity);
        assert_eq!(
            counts.skipped.get("changed_here"),
            None,
            "{entity}: {report}"
        );
        assert_eq!(counts.imported_total, 4, "{entity}: {report}");
    }
    // A full run looks at every item.
    let report = import_from(&app, &source.url(), true, Some(&files)).await;
    for entity in FILES {
        let counts = counts(&report, entity);
        assert_eq!(
            counts.skipped.get("changed_here"),
            None,
            "{entity}: {report}"
        );
        assert_eq!(counts.skipped.get("id_taken"), None, "{entity}: {report}");
        assert_eq!(counts.removed, 0, "{entity}: {report}");
    }
    let again: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM import_ids WHERE entity = 'upload' ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        again, ids,
        "every file is recorded again, as the file it was"
    );
    assert_eq!(
        files_as(ids.clone()).await,
        before,
        "and none was written again"
    );
    let unheld: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM import_ids WHERE entity = 'upload'
           AND (written->>'holder' IS NULL OR written->>'storage' IS NULL OR written->>'file' IS NULL)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unheld, 0, "each with what holds it and which file it is");

    // They follow UNA again: Brook's new picture, post 3's new cover and
    // a new photo of post 2.
    for change in [
        "INSERT INTO bx_persons_pictures (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (11, 2, 'personpic0011', 'a/b/ada-cover.png', 'brook-new.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1751000020, 1751000020, 0)",
        "UPDATE bx_persons_data SET picture = 11 WHERE id = 2",
        "INSERT INTO bx_posts_covers (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (4, 1, 'postcover0004', 'a/b/pier-cover.png', 'starter-2.png', 'image/png', 'png', 100, '32x18', 1751000050, 1751000050, 0)",
        "INSERT INTO bx_posts_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (7, 2, 'postphoto0007', 'a/b/planks.png', 'late-2.png', 'image/png', 'png', 90, '14x10', 1751000040, 1751000040, 0)",
        "INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`) VALUES
           (7, 2, 'bx_posts_photos', 2, 1751000040, 0)",
        "UPDATE bx_posts_posts SET thumb = 4, changed = 1751000050 WHERE id = 3",
        "UPDATE bx_posts_posts SET changed = 1751000050 WHERE id = 2",
    ] {
        source.run(change).await;
    }
    import_from(&app, &source.url(), false, Some(&files)).await;
    assert_eq!(
        picture_of(&pool, member(BROOK), "avatar_media_id")
            .await
            .as_deref(),
        Some("brook-new.jpg")
    );
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let three = app.get(&format!("/api/v1/posts/{}", post(3)), &brook).await;
    assert_eq!(three.body["cover"]["original_name"], "starter-2.png");
    assert_eq!(
        media_of(&app, &format!("/api/v1/posts/{}", post(2)), &ada).await,
        ["rye.png", "late-2.png"]
    );

    // A picture UNA goes back to is kept: the row that was let go, and
    // was about to be deleted, is the profile's again.
    source
        .run("UPDATE bx_persons_data SET picture = 3 WHERE id = 2")
        .await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    let back: (String, bool) = sqlx::query_as(
        "SELECT m.original_name, m.expires_at IS NULL FROM profiles p JOIN media m ON m.id = p.avatar_media_id
         WHERE p.id = $1",
    )
    .bind(member(BROOK))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(back, ("brook.jpg".to_owned(), true));
}

/// A file that wasn't in the storage directory is counted, and its item
/// isn't looked at again until UNA changes it: a full run reads it again
/// and brings it, after the files the item holds.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_missing_file_is_read_again_by_a_full_run(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let storage = dir.path().join("storage");
    copy_dir(&files, &storage);
    let door = storage.join("bx_posts_photos/a/b/lighthouse-door.png");
    std::fs::remove_file(&door).unwrap();
    let app = app(&pool).await;
    let report = import_from(&app, &source, false, Some(&storage)).await;
    // The photo, and the video the fixture never had.
    assert_eq!(
        counts(&report, "post_attachment").skipped["file_missing"],
        2
    );
    assert!(
        report
            .to_string()
            .contains("read again by a run with --full"),
        "{report}"
    );
    let post_one = format!("/api/v1/posts/{}", post(1));
    let without = [
        "planks.png",
        "gulls.mp3",
        "ferry-timetable.pdf",
        "sketch.png",
    ];
    assert_eq!(media_of(&app, &post_one, &Auth::None).await, without);

    std::fs::copy(files.join("bx_posts_photos/a/b/lighthouse-door.png"), &door).unwrap();
    let report = import_from(&app, &source, false, Some(&storage)).await;
    assert_eq!(counts(&report, "post_attachment").imported, 0, "{report}");
    assert_eq!(media_of(&app, &post_one, &Auth::None).await, without);
    let report = import_from(&app, &source, true, Some(&storage)).await;
    assert_eq!(counts(&report, "post_attachment").imported, 1, "{report}");
    assert_eq!(
        media_of(&app, &post_one, &Auth::None).await,
        [
            "planks.png",
            "gulls.mp3",
            "ferry-timetable.pdf",
            "sketch.png",
            "lighthouse-door.png"
        ]
    );
}

/// A member removed one of a post's imported files; then UNA drops them
/// all. The post's files are the member's from the removal on: a full run
/// leaves the rest, however often it runs, and counts nothing removed. The
/// cover, which the member left alone, goes as UNA's did.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_changed_item_keeps_its_files_when_una_drops_them_all(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "dropped", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let post_one = format!("/api/v1/posts/{}", post(1));
    let kept = [
        "lighthouse-door.png",
        "gulls.mp3",
        "ferry-timetable.pdf",
        "sketch.png",
    ];
    let mut media_ids = Vec::new();
    for name in kept {
        media_ids.push(media_named(&pool, name).await.to_string());
    }
    let edited = app
        .patch(
            &post_one,
            &ada,
            serde_json::json!({ "media_ids": media_ids }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(edited.body["cover"]["original_name"], "north-pier.png");
    for change in [
        "DELETE FROM sys_storage_ghosts WHERE content_id = 1 AND object LIKE 'bx_posts_%'",
        "UPDATE bx_posts_posts SET thumb = 0, text = '<p>Start at the lighthouse.</p>' WHERE id = 1",
        // An untouched post loses its photo too.
        "DELETE FROM sys_storage_ghosts WHERE content_id = 2 AND object = 'bx_posts_photos'",
    ] {
        source.run(change).await;
    }
    for run in 0..2 {
        let report = import_from(&app, &source.url(), true, Some(&files)).await;
        let one = app.get(&post_one, &Auth::None).await;
        assert_eq!(names(&one.body["media"]), kept, "run {run}");
        assert!(one.body["cover"].is_null(), "run {run}: {}", one.body);
        // Post 2's photo on the first run; nothing of post 1 on either.
        let removed = if run == 0 { 1 } else { 0 };
        assert_eq!(
            counts(&report, "post_attachment").removed,
            removed,
            "{report}"
        );
        assert_eq!(counts(&report, "post_cover").removed, removed, "{report}");
        assert_eq!(counts(&report, "embedded_picture").removed, 0, "{report}");
    }
    let two = format!("/api/v1/posts/{}", post(2));
    assert_eq!(media_of(&app, &two, &ada).await, Vec::<String>::new());
    // The files of the changed post are still told from ones attached here.
    let remembered: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM import_ids i JOIN media m ON m.id = i.id
         WHERE i.entity = 'upload' AND m.content_id = $1",
    )
    .bind(post(1))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(remembered, 4);
}

/// Two files of one storage, stored in the same second with ids 64,000
/// apart, would get one id. The second isn't taken for the first: it is
/// counted, and the first stays where it is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_file_whose_id_is_taken_is_not_mistaken_for_the_other(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "collision", None).await;
    for change in [
        // Photo 2 is post 1's; this one is Brook's, on his post 2.
        "INSERT INTO bx_posts_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (64002, 2, 'postphoto64002', 'a/b/rye.png', 'twin.png', 'image/png', 'png', 90, '12x12', 1750010020, 1750010020, 0)",
        "INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`) VALUES
           (64002, 2, 'bx_posts_photos', 2, 1750010020, 0)",
    ] {
        source.run(change).await;
    }
    let app = app(&pool).await;
    let post_two = format!("/api/v1/posts/{}", post(2));
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(
            counts(&report, "post_attachment").skipped.get("id_taken"),
            Some(&1),
            "full: {full}: {report}"
        );
        let ada = sign_in(&app, "ada@example.test", "correct horse").await;
        assert_eq!(media_of(&app, &post_two, &ada).await, ["rye.png"]);
        let door: (i64, String) = sqlx::query_as(
            "SELECT content_id, original_name FROM media WHERE original_name IN ('lighthouse-door.png', 'twin.png')",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(door, (post(1), "lighthouse-door.png".to_owned()));
    }
}

/// A `--files` that isn't UNA's storage directory is refused before
/// anything is imported, so no run marks files as looked at that it had no
/// way to read.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_wrong_files_directory_is_refused(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    let empty = tempfile::tempdir().unwrap();
    let a_file = files.join("bx_photos_photos/a/b/lighthouse.png");
    // One level too deep is a directory with files and no storage in it.
    let too_deep = files.join("bx_photos_photos");
    for (wrong, says) in [
        (a_file.as_path(), "not a directory"),
        (empty.path(), "none of UNA's storage directories"),
        (too_deep.as_path(), "none of UNA's storage directories"),
    ] {
        let options = Options {
            source: source.clone(),
            full: false,
            files: Some(wrong.to_owned()),
        };
        let refused = una_importer::run(app.state(), &options)
            .await
            .expect_err("a wrong --files");
        let message = refused.to_string();
        assert!(message.contains(says), "{message}");
        assert!(message.contains(&wrong.display().to_string()), "{message}");
    }
    // UNA's directory without one of the storages it has files in: every
    // such file would be missing.
    let partial = tempfile::tempdir().unwrap();
    copy_dir(&files, partial.path());
    std::fs::remove_dir_all(partial.path().join("bx_posts_photos")).unwrap();
    std::fs::remove_dir_all(partial.path().join("bx_timeline_files")).unwrap();
    let options = Options {
        source: source.clone(),
        full: false,
        files: Some(partial.path().to_owned()),
    };
    let refused = una_importer::run(app.state(), &options)
        .await
        .expect_err("a part of the storage directory")
        .to_string();
    for storage in ["bx_posts_photos", "bx_timeline_files"] {
        let path = partial.path().join(storage).display().to_string();
        assert!(
            refused.contains(&format!("{storage} ({path})")),
            "{refused}"
        );
    }
    // A storage UNA has no file in needs no directory: the fixture has
    // none for the discussions' videos.
    assert!(!refused.contains("bx_forum_videos"), "{refused}");
    let imported: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM accounts) + (SELECT count(*) FROM import_ids)
              + (SELECT count(*) FROM import_marks) + (SELECT count(*) FROM import_runs)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(imported, 0);
}

/// UNA's `description` of a timeline post is its own sentence, not the
/// member's words. A post of photos alone, which a version before files
/// were brought imported with that sentence for a text, loses it when its
/// photos arrive, unless someone wrote a text here since. A post of a poll
/// alone has no text; one of a link alone, which una-rs has no way to
/// show without one, keeps the sentence.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unas_sentence_about_a_post_is_not_its_text(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "sentence", None).await;
    const SENTENCE: &str = "{profile_name} added a post";
    for change in [
        // Timeline posts of Ada's with no text: 31 a photo, 32 a poll, 33
        // a link.
        "SET SESSION sql_mode = '';
         INSERT INTO bx_timeline_events (id, owner_id, `system`, type, action, object_id, object_owner_id, object_privacy_view, content, title, description, date, published, reacted, status, status_admin, pinned, sticked, promoted) VALUES
           (31, 1, 0, 'timeline_common_post', '', 1, 1, '3', 'a:1:{s:4:\"text\";s:0:\"\";}', '', '{profile_name} added a post', 1751000031, 1751000031, 1751000031, 'active', 'active', 0, 0, 0),
           (32, 1, 0, 'timeline_common_post', '', 1, 1, '3', 'a:1:{s:4:\"text\";s:0:\"\";}', '', '{profile_name} added a post', 1751000032, 1751000032, 1751000032, 'active', 'active', 0, 0, 0),
           (33, 1, 0, 'timeline_common_post', '', 1, 1, '3', 'a:1:{s:4:\"text\";s:0:\"\";}', '', '{profile_name} added a post', 1751000033, 1751000033, 1751000033, 'active', 'active', 0, 0, 0)",
        "INSERT INTO bx_timeline_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (7, 1, 'feedphoto0007', 'a/b/fog-2.png', 'gulls-at-noon.png', 'image/png', 'png', 90, '18x12', 1751000031, 1751000031, 0)",
        "INSERT INTO bx_timeline_photos2events (id, event_id, media_id) VALUES (7, 31, 7)",
        "INSERT INTO bx_timeline_polls (id, author_id, content_id, text) VALUES (2, 1, 32, 'Pier or beach?')",
        "INSERT INTO bx_timeline_polls_answers (id, poll_id, title, votes, `order`) VALUES (3, 2, 'Pier', 0, 1), (4, 2, 'Beach', 0, 2)",
        "INSERT INTO bx_timeline_links (id, profile_id, media_id, url, title, text, added) VALUES
           (2, 1, 0, 'https://example.test/tides', 'Tide tables', 'High and low water.', 1751000033)",
        "INSERT INTO bx_timeline_links2events (id, event_id, link_id) VALUES (2, 33, 2)",
    ] {
        source.run(change).await;
    }
    let app = app(&pool).await;
    // A run without the files: the posts of a photo have nothing to show.
    import_from(&app, &source.url(), false, None).await;
    let text_of = async |legacy: i64, date: i64| -> Option<String> {
        sqlx::query_scalar("SELECT body_text FROM feed_posts WHERE id = $1")
            .bind(Entity::FeedPost.id(legacy, date).get())
            .fetch_optional(&pool)
            .await
            .unwrap()
    };
    assert_eq!(text_of(31, 1_751_000_031).await, None);
    assert_eq!(text_of(32, 1_751_000_032).await.as_deref(), Some(""));
    assert_eq!(text_of(33, 1_751_000_033).await.as_deref(), Some(SENTENCE));
    let polls: i64 = sqlx::query_scalar("SELECT count(*) FROM polls WHERE content_id = $1")
        .bind(Entity::FeedPost.id(32, 1_751_000_032).get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(polls, 1, "the post of a poll has its poll");

    // The posts of a photo as the earlier importer left them: imported,
    // with UNA's sentence for a text. Ada has since written her own on one.
    let ada = member(ADA);
    for (legacy, date, text) in [
        (20, 1_750_510_000, SENTENCE),
        (31, 1_751_000_031, "Gulls at noon, by me."),
    ] {
        let id = Entity::FeedPost.id(legacy, date).get();
        sqlx::query(
            "INSERT INTO content (id, kind, author_id, audience, state, published_at, created_at, updated_at)
             VALUES ($1, 'feed_post', $2, 'public', 'published', to_timestamp($3), to_timestamp($3), to_timestamp($3))",
        )
        .bind(id)
        .bind(ada)
        .bind(date as f64)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO content_stats (content_id) VALUES ($1)")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO import_ids (entity, legacy_id, id) VALUES ('feed_post', $2, $1)")
            .bind(id)
            .bind(legacy)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO activities (id, verb, actor_id, object_id, owner_id, created_at)
             VALUES ($1, 'posted', $2, $3, $2, to_timestamp($4))",
        )
        .bind(Entity::FeedPostActivity.id(legacy, date).get())
        .bind(ada)
        .bind(id)
        .bind(date as f64)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO feed_posts (id, body_html, body_text) VALUES ($1, $2, $2)")
            .bind(id)
            .bind(text)
            .execute(&pool)
            .await
            .unwrap();
    }
    app.sync().await;

    // The first run with the files goes back over them.
    import_from(&app, &source.url(), false, Some(&files)).await;
    assert_eq!(text_of(20, 1_750_510_000).await.as_deref(), Some(""));
    assert_eq!(
        text_of(31, 1_751_000_031).await.as_deref(),
        Some("Gulls at noon, by me.")
    );
    let guest = Auth::None;
    let shells = format!("/api/v1/feed-posts/{}", feed_post(20));
    assert_eq!(media_of(&app, &shells, &guest).await, ["shells.png"]);
    let gulls = format!(
        "/api/v1/feed-posts/{}",
        Entity::FeedPost.id(31, 1_751_000_031).get()
    );
    assert_eq!(media_of(&app, &gulls, &guest).await, ["gulls-at-noon.png"]);
    // A full run words them as UNA has them: no text for the photo posts.
    import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(text_of(20, 1_750_510_000).await.as_deref(), Some(""));
    assert_eq!(text_of(32, 1_751_000_032).await.as_deref(), Some(""));
    assert_eq!(text_of(33, 1_751_000_033).await.as_deref(), Some(SENTENCE));
}

/// Counts the statements this thread sends to UNA's file tables.
struct SourceStatements(Arc<std::sync::atomic::AtomicUsize>);

impl tracing::Subscriber for SourceStatements {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Statement(bool);
        impl tracing::field::Visit for Statement {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                // UNA's tables of files: ghosts, link tables and storages.
                const TABLES: [&str; 6] = [
                    "sys_storage_ghosts",
                    "2events",
                    "bx_posts_photos",
                    "bx_posts_covers",
                    "bx_persons_pictures",
                    "sys_images_editor",
                ];
                if field.name() == "db.statement" && TABLES.iter().any(|t| value.contains(t)) {
                    self.0 = true;
                }
            }

            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.record_str(field, &format!("{value:?}"));
            }
        }
        let mut statement = Statement(false);
        event.record(&mut statement);
        if statement.0 {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// The source is asked about a batch's files in a fixed number of
/// statements: forty more posts with a photo each, and as many more people
/// with a picture, cost none.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_batchs_files_cost_a_fixed_number_of_source_statements(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "statements", None).await;
    let app = app(&pool).await;
    let statements = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    // With one subscriber in the process, tracing asks whichever thread
    // first logs a statement for its own, and the tests beside this one
    // have none; with two it asks them all.
    let _second = tracing::Dispatch::new(SourceStatements(Arc::default()));
    let counted = async |full: bool| {
        let before = statements.load(std::sync::atomic::Ordering::Relaxed);
        // The test's runtime has one thread: what the import sends is
        // logged on it.
        let guard = tracing::subscriber::set_default(SourceStatements(statements.clone()));
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        drop(guard);
        (
            statements.load(std::sync::atomic::Ordering::Relaxed) - before,
            report,
        )
    };
    let (first, _) = counted(true).await;
    assert!(first > 10, "the statements are counted: {first}");
    for change in [
        "SET SESSION sql_mode = '';
         INSERT INTO bx_posts_posts (id, author, added, changed, published, title, cat, text, allow_view_to, allow_comments, status, status_admin)
         SELECT 100 + seq, 1, 1751100000 + seq, 1751100000 + seq, 1751100000 + seq, CONCAT('Walk ', seq), 1, '<p>A walk.</p>', '3', 1, 'active', 'active'
         FROM seq_1_to_40",
        "INSERT INTO bx_posts_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private)
         SELECT 100 + seq, 1, CONCAT('walkphoto', seq), 'a/b/rye.png', CONCAT('walk-', seq, '.png'), 'image/png', 'png', 90, '12x12', 1751100000 + seq, 1751100000 + seq, 0
         FROM seq_1_to_40",
        "INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`)
         SELECT 100 + seq, 1, 'bx_posts_photos', 100 + seq, 1751100000 + seq, 0 FROM seq_1_to_40",
        "SET SESSION sql_mode = '';
         INSERT INTO sys_accounts (id, profile_id, name, email, email_confirmed, password, salt, role, lang_id, added, changed, logged, locked)
         SELECT 100 + seq, 100 + seq, CONCAT('Walker ', seq), CONCAT('walker', seq, '@example.test'), 1, '', '', 1, 1, 1751100000, 1751100000, 0, 0
         FROM seq_1_to_40",
        "INSERT INTO sys_profiles (id, account_id, type, content_id, status)
         SELECT 100 + seq, 100 + seq, 'bx_persons', 100 + seq, 'active' FROM seq_1_to_40",
        "SET SESSION sql_mode = '';
         INSERT INTO bx_persons_data (id, author, added, changed, fullname, description, picture, allow_view_to, allow_contact_to)
         SELECT 100 + seq, 100 + seq, 1751100000, 1751100000, CONCAT('Walker ', seq), '', 100 + seq, '3', '3' FROM seq_1_to_40",
        "INSERT INTO bx_persons_pictures (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private)
         SELECT 100 + seq, 100 + seq, CONCAT('walkerpic', seq), 'a/b/ada-picture.png', CONCAT('walker-', seq, '.jpg'), 'image/jpeg', 'jpg', 92, '20x20', 1751100000 + seq, 1751100000 + seq, 0
         FROM seq_1_to_40",
    ] {
        source.run(change).await;
    }
    let (second, report) = counted(true).await;
    assert_eq!(counts(&report, "post_attachment").imported, 40, "{report}");
    assert_eq!(counts(&report, "profile_picture").imported, 40, "{report}");
    assert_eq!(second, first, "eighty more files, no more statements");
}

/// The importer remembers which item it attached a file to. A picture two
/// items show is the first one's: when its member takes it off that item,
/// the second isn't taken for changed and still gets what UNA adds to it.
/// And a file its member moved to another item is theirs: a full run
/// doesn't take it from there when UNA drops it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_file_is_followed_on_the_item_it_was_brought_for(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "holder", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    // Ada's post 1 holds the picture her timeline post 4 shows too. She
    // takes it and a photo off the post, and puts the photo on her post 8.
    let post_one = format!("/api/v1/posts/{}", post(1));
    let post_eight = format!("/api/v1/posts/{}", post(8));
    let mut left = Vec::new();
    for name in ["lighthouse-door.png", "gulls.mp3", "ferry-timetable.pdf"] {
        left.push(media_named(&pool, name).await.to_string());
    }
    let planks = media_named(&pool, "planks.png").await;
    for (path, media_ids) in [(&post_one, left), (&post_eight, vec![planks.to_string()])] {
        let edited = app
            .patch(path, &ada, serde_json::json!({ "media_ids": media_ids }))
            .await;
        assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    }
    // UNA: the fog post gets another photo, and post 1 loses its photos.
    for change in [
        "INSERT INTO bx_timeline_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (8, 1, 'feedphoto0008', 'a/b/fog-2.png', 'fog-3.png', 'image/png', 'png', 90, '18x12', 1751000008, 1751000008, 0)",
        "INSERT INTO bx_timeline_photos2events (id, event_id, media_id) VALUES (8, 4, 8)",
        "DELETE FROM sys_storage_ghosts WHERE content_id = 1 AND object = 'bx_posts_photos' AND profile_id = 1",
    ] {
        source.run(change).await;
    }
    let fog = format!("/api/v1/feed-posts/{}", feed_post(4));
    for run in 0..2 {
        let report = import_from(&app, &source.url(), true, Some(&files)).await;
        let attachments = counts(&report, "feed_post_attachment");
        assert_eq!(attachments.skipped.get("changed_here"), None, "{report}");
        assert_eq!(
            attachments.imported,
            if run == 0 { 1 } else { 0 },
            "{report}"
        );
        assert_eq!(
            media_of(&app, &fog, &Auth::None).await,
            [
                "fog-1.png",
                "fog-2.png",
                "tide.mp4",
                "fog-report.pdf",
                "fog-3.png"
            ],
            "run {run}"
        );
        // The photo Ada moved stays on the post she moved it to.
        assert_eq!(media_of(&app, &post_eight, &ada).await, ["planks.png"]);
        assert_eq!(counts(&report, "post_attachment").removed, 0, "{report}");
        assert_eq!(
            media_of(&app, &post_one, &Auth::None).await,
            ["lighthouse-door.png", "gulls.mp3", "ferry-timetable.pdf"]
        );
    }
}

/// A storage UNA keeps elsewhere (its engine in `sys_objects_storage`
/// isn't `Local`) has no directory to look for: the run isn't refused for
/// it, and its files are counted with a reason of their own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_storage_kept_elsewhere_is_counted_not_refused(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "remote", None).await;
    source
        .run("UPDATE sys_objects_storage SET engine = 'S3' WHERE object IN ('bx_posts_photos', 'bx_persons_pictures')")
        .await;
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&files, dir.path());
    std::fs::remove_dir_all(dir.path().join("bx_posts_photos")).unwrap();
    let app = app(&pool).await;
    let report = import_from(&app, &source.url(), false, Some(dir.path())).await;
    // The posts' five photos of imported posts; the people's pictures and
    // covers, whose directory is there and isn't read either.
    assert_eq!(
        skipped(counts(&report, "post_attachment")),
        [
            ("file_missing", 1),
            ("no_item", 1),
            ("not_local_storage", 5),
            ("unsupported_type", 1)
        ]
    );
    // Flo's picture has no storage row at all.
    assert_eq!(
        skipped(counts(&report, "profile_picture")),
        [
            ("no_profile", 1),
            ("no_stored_file", 1),
            ("not_local_storage", 5)
        ]
    );
    assert_eq!(
        skipped(counts(&report, "profile_cover")),
        [("not_local_storage", 2)]
    );
    // What is kept locally comes.
    assert_eq!(
        media_of(&app, &format!("/api/v1/posts/{}", post(1)), &Auth::None).await,
        ["gulls.mp3", "ferry-timetable.pdf", "sketch.png"]
    );
    assert_eq!(
        picture_of(&pool, member(ORG), "avatar_media_id")
            .await
            .as_deref(),
        Some("quill.jpg")
    );
    assert_eq!(
        picture_of(&pool, member(ADA), "avatar_media_id").await,
        None
    );
}

/// A file is still UNA's for the item that holds it, not for whoever else
/// names it. Ada's post 1 holds a picture her timeline post shows too:
/// when she takes it out of the post in UNA, a full run takes it off the
/// post, and the next gives it to the timeline post. Brook's picture, which
/// Cyrus's post names without being his, goes when Brook drops it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_picture_goes_to_the_item_that_still_shows_it(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "shown", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let post_one = format!("/api/v1/posts/{}", post(1));
    let friends = format!("/api/v1/posts/{}", post(9));
    let fog = format!("/api/v1/feed-posts/{}", feed_post(4));
    for change in [
        "UPDATE bx_posts_posts SET text = '<p>Start at the lighthouse.</p>' WHERE id = 1",
        "UPDATE bx_posts_posts SET text = '<p>Recipes for friends.</p>' WHERE id = 9",
    ] {
        source.run(change).await;
    }
    let report = import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(counts(&report, "embedded_picture").removed, 2, "{report}");
    assert_eq!(
        media_of(&app, &post_one, &Auth::None).await,
        [
            "lighthouse-door.png",
            "planks.png",
            "gulls.mp3",
            "ferry-timetable.pdf"
        ]
    );
    assert_eq!(media_of(&app, &friends, &ada).await, Vec::<String>::new());
    // The run after it: the timeline post, which still shows the picture,
    // has it, as the copy that was stored. Cyrus's post never gets Brook's.
    let sketch = media_named(&pool, "sketch.png").await;
    let report = import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(counts(&report, "embedded_picture").imported, 1, "{report}");
    assert_eq!(
        counts(&report, "embedded_picture")
            .skipped
            .get("other_member"),
        Some(&1),
        "{report}"
    );
    assert_eq!(
        media_of(&app, &fog, &Auth::None).await,
        [
            "fog-1.png",
            "fog-2.png",
            "tide.mp4",
            "fog-report.pdf",
            "sketch.png"
        ]
    );
    let kept: (i64, bool) = sqlx::query_as(
        "SELECT id, expires_at IS NULL FROM media WHERE original_name = 'sketch.png'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kept, (sketch, true));
    let knot = format!("/api/v1/feed-posts/{}", feed_post(22));
    assert_eq!(media_of(&app, &knot, &Auth::None).await, ["knot.png"]);
    let plans: Vec<Option<i64>> =
        sqlx::query_scalar("SELECT content_id FROM media WHERE original_name = 'kitchen-plan.png'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(plans, [None], "let go, and nobody's");
}

/// A member removed the picture the importer gave them; UNA then drops
/// its own, and later gets a new one. The removal stands: a full run
/// keeps what it remembers of the picture, having not been the one to
/// clear it, so the new one isn't set over the member's choice.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_removed_picture_stays_removed_when_una_gets_another(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "removed", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let removed = app
        .delete(&format!("/api/v1/profiles/{}/avatar", member(ADA)), &ada)
        .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.body);
    // And takes the cover off her post 1.
    let post_one = format!("/api/v1/posts/{}", post(1));
    let uncovered = app
        .patch(
            &post_one,
            &ada,
            serde_json::json!({ "cover_media_id": null }),
        )
        .await;
    assert_eq!(uncovered.status, StatusCode::OK, "{}", uncovered.body);
    // UNA drops both, and Brook's picture, which nobody touched here.
    for change in [
        "UPDATE bx_persons_data SET picture = 0 WHERE id IN (1, 2)",
        "UPDATE bx_posts_posts SET thumb = 0 WHERE id = 1",
    ] {
        source.run(change).await;
    }
    let report = import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(
        counts(&report, "profile_picture").removed,
        1,
        "Brook's: {report}"
    );
    assert_eq!(counts(&report, "post_cover").removed, 0, "{report}");
    // UNA gets new ones.
    for change in [
        "INSERT INTO bx_persons_pictures (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (10, 1, 'personpic0010', 'a/b/brook-cover.png', 'ada-new.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1751000010, 1751000010, 0),
           (11, 2, 'personpic0011', 'a/b/ada-cover.png', 'brook-new.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1751000020, 1751000020, 0)",
        "UPDATE bx_persons_data SET picture = 10 WHERE id = 1",
        "UPDATE bx_persons_data SET picture = 11 WHERE id = 2",
        "INSERT INTO bx_posts_covers (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (4, 1, 'postcover0004', 'a/b/starter-cover.png', 'pier-2.png', 'image/png', 'png', 100, '32x18', 1751000050, 1751000050, 0)",
        "UPDATE bx_posts_posts SET thumb = 4, changed = 1751000050 WHERE id = 1",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(
            picture_of(&pool, member(ADA), "avatar_media_id").await,
            None,
            "full: {full}"
        );
        assert_eq!(
            counts(&report, "profile_picture")
                .skipped
                .get("changed_here"),
            Some(&1),
            "{report}"
        );
        assert_eq!(
            picture_of(&pool, member(BROOK), "avatar_media_id")
                .await
                .as_deref(),
            Some("brook-new.jpg"),
            "follows UNA"
        );
        let one = app.get(&post_one, &Auth::None).await;
        assert!(one.body["cover"].is_null(), "full: {full}: {}", one.body);
        assert_eq!(
            counts(&report, "post_cover").skipped.get("changed_here"),
            Some(&1),
            "{report}"
        );
    }
}

/// What someone deleted in una-rs stays deleted, whatever UNA does with
/// its own copy: a run that reads the row again, because UNA changed it or
/// the run is full, leaves the item and its files as they are and counts
/// it. What the importer itself removed, UNA having lost it, comes back
/// when UNA has it again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_was_deleted_in_una_rs_stays_deleted(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "deleted", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let photo = Entity::Photo.id(1, 1_750_300_000).get();
    let album = Entity::Album.id(1, 1_750_360_000).get();
    let deleted = [
        (format!("/api/v1/posts/{}", post(1)), &ada, "post"),
        (
            format!("/api/v1/discussions/{}", discussion(1)),
            &ada,
            "discussion",
        ),
        (
            format!("/api/v1/feed-posts/{}", feed_post(4)),
            &ada,
            "feed_post",
        ),
        (
            format!("/api/v1/feed-posts/{}", feed_post(9)),
            &brook,
            "feed_post",
        ),
        (format!("/api/v1/photos/{photo}"), &ada, "photo"),
        (format!("/api/v1/albums/{album}"), &ada, "album"),
    ];
    for (path, auth, _) in &deleted {
        let gone = app.delete(path, auth).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT, "{path}: {}", gone.body);
    }
    let files_of_post_one: i64 =
        sqlx::query_scalar("SELECT count(*) FROM media WHERE content_id = $1")
            .bind(post(1))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(files_of_post_one, 6);
    // UNA changes each of its copies, and gives the post another photo.
    for change in [
        "UPDATE bx_posts_posts SET title = 'Walking the north pier, again', changed = 1751000001 WHERE id = 1",
        "UPDATE bx_forum_discussions SET title = 'Where shall we meet?', changed = 1751000001 WHERE id = 1",
        "UPDATE bx_photos_entries SET title = 'Lighthouse at night', changed = 1751000001 WHERE id = 1",
        "UPDATE bx_albums_albums SET title = 'Harbour week', changed = 1751000001 WHERE id = 1",
        "INSERT INTO bx_posts_photos (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (6, 1, 'postphoto0006', 'a/b/rye.png', 'late-1.png', 'image/png', 'png', 90, '12x12', 1751000030, 1751000030, 0)",
        "INSERT INTO sys_storage_ghosts (id, profile_id, object, content_id, created, `order`) VALUES
           (6, 1, 'bx_posts_photos', 1, 1751000030, 0)",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        for (path, auth, entity) in &deleted {
            assert_eq!(
                app.get(path, auth).await.status,
                StatusCode::NOT_FOUND,
                "{path}, full: {full}"
            );
            // Timeline posts are read once: only a full run meets them.
            if *entity != "feed_post" || full {
                assert!(
                    counts(&report, entity).skipped["deleted_in_una_rs"] >= 1,
                    "{entity}, full: {full}: {report}"
                );
            }
        }
        // The post's files are as they were, the new one not among them,
        // and nothing was taken off it.
        let files_now: i64 = sqlx::query_scalar("SELECT count(*) FROM media WHERE content_id = $1")
            .bind(post(1))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(files_now, files_of_post_one, "full: {full}");
        assert_eq!(
            counts(&report, "post_attachment").skipped["deleted_in_una_rs"],
            7,
            "its six files and the new one: {report}"
        );
        for entity in FILES {
            assert_eq!(counts(&report, entity).removed, 0, "{entity}: {report}");
        }
    }
    let states: Vec<String> =
        sqlx::query_scalar("SELECT state::text FROM content WHERE id = ANY($1) ORDER BY id")
            .bind(vec![
                post(1),
                discussion(1),
                feed_post(4),
                feed_post(9),
                photo,
                album,
            ])
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(states, ["deleted"; 6]);

    // What a full run removes because UNA lost it is the importer's doing:
    // when UNA has the post again, it is back.
    let post_two = format!("/api/v1/posts/{}", post(2));
    source.run("DELETE FROM bx_posts_posts WHERE id = 2").await;
    import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(app.get(&post_two, &ada).await.status, StatusCode::NOT_FOUND);
    let database = fixture.rsplit('/').next().unwrap();
    source
        .run(&format!(
            "INSERT INTO bx_posts_posts SELECT * FROM `{database}`.bx_posts_posts WHERE id = 2"
        ))
        .await;
    import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(app.get(&post_two, &ada).await.status, StatusCode::OK);
}

/// The una-rs ids of the fixture's comments on timeline events and of its
/// first comment on post 1.
fn feed_comment(legacy: i64) -> i64 {
    let time = match legacy {
        1 => 1_750_401_000,
        2 => 1_750_401_100,
        3 => 1_750_401_200,
        4 => 1_750_451_000,
        5 => 1_750_012_500,
        other => panic!("no fixture timeline comment {other}"),
    };
    Entity::FeedComment.id(legacy, time).get()
}

fn post_comment_one() -> i64 {
    Entity::PostComment.id(1, 1_750_011_000).get()
}

const DANA_ADDED: i64 = 1_750_000_400;

/// The bodies of a page of comments, in order.
fn bodies(reply: &una_testkit::Reply) -> Vec<String> {
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["body"].as_str().unwrap().to_owned())
        .collect()
}

async fn comments_of(app: &TestApp, item: i64, auth: &Auth) -> Vec<String> {
    bodies(
        &app.get(&format!("/api/v1/content/{item}/comments"), auth)
            .await,
    )
}

async fn social(app: &TestApp, item: i64, auth: &Auth) -> serde_json::Value {
    let reply = app
        .get(&format!("/api/v1/content/{item}/social"), auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{item}: {}", reply.body);
    reply.body
}

/// Every mark and comment the importer brings and what it remembers of
/// them, with the row versions: unchanged when a run wrote nothing. With
/// them what a run counts and what it makes of them: counters,
/// memberships, discussions and the cards of items.
async fn marks_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', target_id, profile_id, kind, created_at, xmin::text), ';' ORDER BY target_id, profile_id) FROM reactions),
            (SELECT string_agg(concat_ws(',', target_id, profile_id, value, created_at, xmin::text), ';' ORDER BY target_id, profile_id) FROM votes),
            (SELECT string_agg(concat_ws(',', content_id, profile_id, created_at, xmin::text), ';' ORDER BY content_id, profile_id) FROM favorites),
            (SELECT string_agg(concat_ws(',', blocker_id, blocked_id, created_at, xmin::text), ';' ORDER BY blocker_id, blocked_id) FROM blocks),
            (SELECT string_agg(concat_ws(',', muter_id, muted_id, created_at, xmin::text), ';' ORDER BY muter_id, muted_id) FROM mutes),
            (SELECT string_agg(concat_ws(',', 'follow', follower_id, followee_id, created_at, xmin::text), ';' ORDER BY follower_id, followee_id) FROM follows),
            (SELECT string_agg(concat_ws(',', 'friends', a_id, b_id, created_at, xmin::text), ';' ORDER BY a_id, b_id) FROM friendships),
            (SELECT string_agg(concat_ws(',', 'request', from_id, to_id, created_at, xmin::text), ';' ORDER BY from_id, to_id) FROM friend_requests),
            (SELECT string_agg(concat_ws(',', 'stats', profile_id, followers, following, friends, xmin::text), ';' ORDER BY profile_id) FROM profile_stats),
            (SELECT string_agg(concat_ws(',', 'member', group_id, profile_id, role, status, xmin::text), ';' ORDER BY group_id, profile_id) FROM group_members),
            (SELECT string_agg(concat_ws(',', 'group', id, member_count, xmin::text), ';' ORDER BY id) FROM groups),
            (SELECT string_agg(concat_ws(',', 'discussion', id, last_reply_id, last_activity_at, xmin::text), ';' ORDER BY id) FROM discussions),
            (SELECT string_agg(concat_ws(',', 'card', d.content_id, d.version), ';' ORDER BY d.content_id)
             FROM content_docs d JOIN content c ON c.id = d.content_id WHERE c.kind IN ('discussion', 'post', 'feed_post')),
            (SELECT string_agg(concat_ws(',', 'item', id, xmin::text), ';' ORDER BY id)
             FROM content WHERE kind IN ('discussion', 'post', 'feed_post', 'comment')),
            (SELECT string_agg(concat_ws(',', id, status, xmin::text), ';' ORDER BY id) FROM reports),
            (SELECT string_agg(concat_ws(',', c.id, c.body, c.replies, c.xmin::text, k.state, k.moderation), ';' ORDER BY c.id)
             FROM comments c JOIN content k ON k.id = c.id),
            (SELECT string_agg(concat_ws(',', content_id, comments, reactions, favorites, score_up, score_down, reports, xmin::text), ';' ORDER BY content_id)
             FROM content_stats),
            (SELECT string_agg(concat_ws(',', target_id, kind, count, xmin::text), ';' ORDER BY target_id, kind) FROM reaction_counts),
            (SELECT string_agg(concat_ws(',', entity, legacy_id, id, written, xmin::text), ';' ORDER BY entity, legacy_id)
             FROM import_ids
             WHERE entity IN ('reaction', 'vote', 'favorite', 'mute', 'group_ban', 'follow', 'friend', 'friend_request',
                              'report', 'feed_comment')))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// Fails with the rows of two `marks_snapshot`s that differ.
#[track_caller]
fn unchanged(now: &str, before: &str, when: &str) {
    if now == before {
        return;
    }
    let rows = |s: &str| -> Vec<String> {
        s.split(" | ")
            .flat_map(|section| section.split(';'))
            .map(str::to_owned)
            .collect()
    };
    let (now, before) = (rows(now), rows(before));
    let gone: Vec<&String> = before.iter().filter(|r| !now.contains(r)).collect();
    let new: Vec<&String> = now.iter().filter(|r| !before.contains(r)).collect();
    panic!("{when}: was {gone:#?}, is {new:#?}");
}

/// The kinds of the report that are marks, comments on the timeline and
/// reports.
const MARKS: [&str; 10] = [
    "reaction",
    "vote",
    "favorite",
    "mute",
    "group_ban",
    "follow",
    "friend",
    "friend_request",
    "report",
    "feed_comment",
];

/// Bans and mutes are read whole on every run; the others once, by id.
const READ_WHOLE: [&str; 2] = ["mute", "group_ban"];

/// The kinds that once had no number for UNA: a loss of them didn't show.
const COUNTED: [&str; 12] = [
    "account_role",
    "account_studio_role",
    "field_label",
    "field_list_value",
    "field_value",
    "group_member",
    "link",
    "page_block",
    "poll_vote",
    "profile_role",
    "studio_role",
    "poll",
];

/// Every row a run read of these kinds was brought or left out for a
/// reason, on every kind of run.
#[track_caller]
fn balanced(report: &Report) {
    for kind in MARKS {
        let Some(c) = report.entities.get(kind) else {
            continue;
        };
        assert_eq!(
            c.imported + c.skipped.values().sum::<u64>(),
            c.read,
            "{kind}: {c:?}"
        );
    }
}

/// Comments on timeline posts come with them, under the post they were
/// on: a reply under its comment, the one a moderator held back held
/// back, the one on a module item's event on that item, and those of a
/// post in a closed group for its members alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn timeline_comments_come_with_their_posts(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "feed_comments", None).await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let brought = counts(&report, "feed_comment");
    assert_eq!((brought.read, brought.imported), (9, 5), "{brought:?}");
    assert_eq!(
        skipped(brought),
        [("no_author", 1), ("no_target", 2), ("on_a_repost", 1)]
    );
    assert_eq!((brought.source_total, brought.imported_total), (9, 5));

    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let fog = feed_post(4);
    // Guests see the comment and not the one waiting for a moderator.
    assert_eq!(
        comments_of(&app, fog, &Auth::None).await,
        ["Could barely see the pier."]
    );
    let listed = app
        .get(&format!("/api/v1/content/{fog}/comments"), &Auth::None)
        .await;
    let first = &listed.body["items"][0];
    assert_eq!(first["id"], feed_comment(1).to_string());
    assert_eq!(first["replies"], 1);
    assert_eq!(first["author"]["id"], member(BROOK).to_string());
    assert_eq!(first["created_at"], "2025-06-20T06:30:00Z");
    let replies = app
        .get(
            &format!("/api/v1/comments/{}/replies", feed_comment(1)),
            &Auth::None,
        )
        .await;
    assert_eq!(bodies(&replies), ["It lifted by nine."]);
    assert_eq!(
        replies.body["items"][0]["author"]["id"],
        member(ADA).to_string()
    );
    // A moderator finds the held one in the moderation queue, never in a
    // list (A5: lists show staff what their audience shows them).
    assert_eq!(
        comments_of(&app, fog, &ada).await,
        ["Could barely see the pier."]
    );
    let pending = app.get("/api/v1/moderation/pending", &ada).await;
    assert!(
        pending.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == "comment"),
        "{}",
        pending.body
    );
    let held: (String, String) =
        sqlx::query_as("SELECT state::text, moderation::text FROM content WHERE id = $1")
            .bind(feed_comment(3))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(held, ("published".to_owned(), "pending".to_owned()));
    // The post counts its comments, and shows its views.
    let fog_social = social(&app, fog, &Auth::None).await;
    assert_eq!(fog_social["stats"]["comments"], 3, "{fog_social}");
    assert_eq!(fog_social["stats"]["views"], 31);
    // The comment UNA kept on post 1's event is post 1's.
    let on_post = comments_of(&app, post(1), &Auth::None).await;
    assert!(
        on_post.contains(&"Seen on the timeline.".to_owned()),
        "{on_post:?}"
    );
    // Three of the post's own, one a reply, and this one.
    assert_eq!(on_post.len(), 3);
    let post_social = social(&app, post(1), &Auth::None).await;
    assert_eq!(post_social["stats"]["comments"], 4);
    // The closed group's post keeps its comment to the members.
    let closed = format!("/api/v1/content/{}/comments", feed_post(9));
    assert_eq!(
        app.get(&closed, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(bodies(&app.get(&closed, &ada).await), ["Shaping at five."]);
    // Nobody is told of an imported comment.
    app.kernel.run_pending().await.unwrap();
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
    assert!(app.emails().await.is_empty());

    // A second run reads and writes nothing.
    let before = marks_snapshot(&pool).await;
    let again = import(&app, &source.url(), false).await;
    assert_eq!(counts(&again, "feed_comment").read, 0);
    unchanged(&marks_snapshot(&pool).await, &before, "a second run");

    // Ada deletes her reply and Brook rewords his comment; UNA rewords
    // both, drops the comment in the closed group and gets a new one.
    let deleted = app
        .delete(&format!("/api/v1/comments/{}", feed_comment(2)), &ada)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    let edited = app
        .patch(
            &format!("/api/v1/comments/{}", feed_comment(1)),
            &brook,
            serde_json::json!({ "body": "Could not see the pier at all." }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    source
        .run("UPDATE bx_timeline_comments SET cmt_text = CONCAT(cmt_text, ' (UNA)') WHERE cmt_id IN (1, 2)")
        .await;
    source
        .run("DELETE FROM bx_timeline_comments WHERE cmt_id = 4")
        .await;
    source
        .run("INSERT INTO bx_timeline_comments (cmt_id, cmt_object_id, cmt_author_id, cmt_text, cmt_time) VALUES (10, 4, 2, 'Clear today.', 1750600000)")
        .await;
    // The comment on post 1's event is deleted here once Brook has answered
    // it: its place stays, and none of UNA's words come back to it.
    let kept: i64 = sqlx::query_scalar(
        "SELECT c.id FROM comments c JOIN content i ON i.id = c.id
         WHERE c.target_id = $1 AND c.body = 'Seen on the timeline.'",
    )
    .bind(post(1))
    .fetch_one(&pool)
    .await
    .unwrap();
    let answered = app
        .post(
            &format!("/api/v1/content/{}/comments", post(1)),
            &brook,
            serde_json::json!({ "body": "So did I.", "parent_id": kept.to_string() }),
        )
        .await;
    assert_eq!(answered.status, StatusCode::CREATED, "{}", answered.body);
    let gone = app.delete(&format!("/api/v1/comments/{kept}"), &ada).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let words = async || -> (String, i64) {
        sqlx::query_as(
            "SELECT body, (SELECT count(*) FROM content_search WHERE content_id = $1 AND document <> '')
             FROM comments WHERE id = $1",
        )
        .bind(kept)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert_eq!(words().await, (String::new(), 0));
    let theirs = async |app: &TestApp| {
        assert_eq!(
            comments_of(app, fog, &Auth::None).await[0],
            "Could not see the pier at all."
        );
        let replies = app
            .get(
                &format!("/api/v1/comments/{}/replies", feed_comment(1)),
                &Auth::None,
            )
            .await;
        assert!(bodies(&replies).is_empty(), "{}", replies.body);
    };
    let next = import(&app, &source.url(), false).await;
    balanced(&next);
    assert_eq!(counts(&next, "feed_comment").imported, 1);
    theirs(&app).await;
    assert_eq!(
        comments_of(&app, fog, &Auth::None).await[1..],
        ["Clear today."]
    );
    // Only a full run notices what UNA dropped.
    assert_eq!(bodies(&app.get(&closed, &ada).await), ["Shaping at five."]);
    let full = import(&app, &source.url(), true).await;
    balanced(&full);
    let brought = counts(&full, "feed_comment");
    assert_eq!(brought.removed, 1, "{brought:?}");
    assert_eq!(brought.skipped.get("deleted_in_una_rs"), Some(&2));
    assert_eq!(words().await, (String::new(), 0), "words UNA still has");
    theirs(&app).await;
    assert!(bodies(&app.get(&closed, &ada).await).is_empty());
    // Three shown comments of the four there are: Ada's is deleted.
    assert_eq!(social(&app, fog, &Auth::None).await["stats"]["comments"], 3);
    assert_eq!(
        comments_of(&app, fog, &ada).await.len(),
        2,
        "Brook's and the new one; the held one is in the moderation queue (A5)"
    );
}

/// A comment deleted in una-rs whose row is gone, with the last answer to
/// it, stays deleted while UNA has both, and what UNA's members answer to it
/// since stands alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn comments_gone_here_stay_gone(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "comments_gone", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    // Brook's comment on Ada's post, which she answered.
    let answer = Entity::PostComment.id(2, 1_750_011_100).get();
    for id in [post_comment_one(), answer] {
        let gone = app.delete(&format!("/api/v1/comments/{id}"), &ada).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    }
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM content WHERE id = ANY($1)")
        .bind(vec![post_comment_one(), answer])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let before = comments_of(&app, post(1), &Auth::None).await;
    source
        .run(
            "INSERT INTO bx_posts_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time)
             VALUES (700, 1, 1, 3, 1, 'It did.', 1752000002)",
        )
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        balanced(&report);
        let now = comments_of(&app, post(1), &Auth::None).await;
        assert_eq!(now.len(), before.len() + 1, "full: {full}: {now:?}");
        assert!(now.contains(&"It did.".to_owned()), "{now:?}");
        let skipped = &counts(&report, "post_comment").skipped;
        assert_eq!(
            skipped.get("deleted_in_una_rs"),
            full.then_some(&2),
            "full: {full}: {report}"
        );
    }
}

/// UNA's likes and reactions are una-rs's reactions, one of a member on
/// an item, and its scores una-rs's votes; favorites are favorites. What
/// someone did in UNA they see done here, and the counts are the rows.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn likes_reactions_scores_and_favorites_arrive(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &fixture, false).await;
    balanced(&report);
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;

    // Timeline post 4: Brook loved it and liked it (one mark, the
    // reaction), Cyrus reacted twice (the later one), Dana liked it, and
    // Ada's emoji is a like.
    let fog = feed_post(4);
    let seen = social(&app, fog, &brook).await;
    assert_eq!(seen["mine"]["reaction"], "love", "{seen}");
    assert_eq!(seen["mine"]["vote"], 1);
    assert_eq!(seen["stats"]["reactions"], 4);
    assert_eq!(
        seen["stats"]["reaction_counts"],
        serde_json::json!({ "like": 2, "love": 1, "wow": 1 })
    );
    assert_eq!(seen["stats"]["score_up"], 1);
    assert_eq!(seen["stats"]["score_down"], 1);
    assert_eq!(social(&app, fog, &ada).await["mine"]["reaction"], "like");
    let per_member: Vec<(i64, String)> = sqlx::query_as(
        "SELECT profile_id, string_agg(kind, ',') FROM reactions WHERE target_id = $1 GROUP BY 1 ORDER BY 1",
    )
    .bind(fog)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        per_member,
        [
            (member(ADA), "like".to_owned()),
            (member(BROOK), "love".to_owned()),
            (member(CYRUS), "wow".to_owned()),
            (member(DANA), "like".to_owned()),
        ]
    );
    // The time of a mark is UNA's.
    let at: String = sqlx::query_scalar(
        "SELECT to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') FROM reactions WHERE target_id = $1 AND profile_id = $2",
    )
    .bind(fog)
    .bind(member(BROOK))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(at, "2025-06-20 06:21:40.000000");

    // Post 1: Brook's reaction stands before his like, Ada's like is a
    // reaction, and Dana's reaction to the post's timeline event is the
    // post's. Two votes up and one down.
    let pier = social(&app, post(1), &ada).await;
    assert_eq!(pier["mine"]["reaction"], "like", "{pier}");
    assert_eq!(pier["mine"]["favorite"], false);
    assert_eq!(
        pier["stats"]["reaction_counts"],
        serde_json::json!({ "laugh": 1, "like": 1, "love": 1, "sad": 1 })
    );
    assert_eq!(pier["stats"]["reactions"], 4);
    assert_eq!(pier["stats"]["score_up"], 2);
    assert_eq!(pier["stats"]["score_down"], 1);
    assert_eq!(pier["stats"]["score"], 1);
    assert_eq!(pier["stats"]["favorites"], 1);
    let brooks = social(&app, post(1), &brook).await;
    assert_eq!(brooks["mine"]["reaction"], "love");
    assert_eq!(brooks["mine"]["favorite"], true);
    assert_eq!(brooks["mine"]["vote"], 1);
    // His favorites: the post once, though UNA had it in a list too.
    let favorites = app.get("/api/v1/me/favorites", &brook).await;
    assert_eq!(favorites.status, StatusCode::OK, "{}", favorites.body);
    let kept: Vec<&str> = favorites.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["content_id"].as_str().unwrap())
        .collect();
    assert_eq!(kept, [post(1).to_string()]);
    // Ada's are the post in the closed group, which she may see.
    let hers = app.get("/api/v1/me/favorites", &ada).await;
    assert_eq!(hers.body["items"][0]["content_id"], post(3).to_string());

    // Comments: Ada's like of Brook's comment gives way to her reaction;
    // his comment on her timeline post has her like and Cyrus's love.
    let on_comment = social(&app, post_comment_one(), &ada).await;
    assert_eq!(on_comment["mine"]["reaction"], "laugh", "{on_comment}");
    assert_eq!(on_comment["stats"]["reactions"], 1);
    let on_feed_comment = social(&app, feed_comment(1), &ada).await;
    assert_eq!(on_feed_comment["mine"]["reaction"], "like");
    assert_eq!(
        on_feed_comment["stats"]["reaction_counts"],
        serde_json::json!({ "like": 1, "love": 1 })
    );
    // Who reacted, as a client lists them.
    let people = app
        .get(
            &format!("/api/v1/content/{fog}/reactions?kind=love"),
            &Auth::None,
        )
        .await;
    assert_eq!(people.status, StatusCode::OK, "{}", people.body);
    assert_eq!(people.body["items"].as_array().unwrap().len(), 1);

    // Every row is brought or explained.
    let reactions = counts(&report, "reaction");
    let files = std::env::var_os("UNA_IMPORT_FILES").is_some();
    assert_eq!(reactions.read, 29, "{reactions:?}");
    assert_eq!(reactions.source_total, 29);
    assert_eq!(
        reactions.imported_total + reactions.skipped.values().sum::<u64>() as i64,
        29,
        "{reactions:?}"
    );
    assert_eq!(reactions.skipped.get("one_per_member"), Some(&4));
    assert_eq!(reactions.skipped.get("on_a_repost"), Some(&1));
    assert_eq!(reactions.skipped.get("no_author"), Some(&1));
    // A post that doesn't exist, an event and a comment of a module
    // una-rs doesn't have, a comment that wasn't imported; and without
    // the files the photo and the file aren't either.
    assert_eq!(
        reactions.skipped.get("no_target"),
        Some(&if files { 4 } else { 6 })
    );
    assert_eq!(notes(reactions), [("unknown_made_like", 1)]);
    let votes = counts(&report, "vote");
    assert_eq!((votes.read, votes.imported), (6, 5), "{votes:?}");
    assert_eq!(skipped(votes), [("unknown_value", 1)]);
    let favorites = counts(&report, "favorite");
    assert_eq!(favorites.imported_total, 3, "{favorites:?}");
    assert_eq!(
        skipped(favorites),
        [("no_author", 1), ("no_target", 1), ("one_per_member", 1)]
    );
    assert_eq!(report.not_imported.get("favorite_lists"), Some(&1));
    assert_eq!(report.not_imported.get("comment_pictures"), Some(&1));
    // Nobody is told.
    app.kernel.run_pending().await.unwrap();
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
}

/// A mark follows UNA while it is as the importer wrote it. What someone
/// changed, removed or made here stays through every kind of run; a full
/// run takes back what UNA took back, and marks on what was deleted here
/// are counted and not brought.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn marks_follow_una_until_changed_in_una_rs(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "marks", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let fog = feed_post(4);

    // Running again, and again in full, writes nothing.
    let before = marks_snapshot(&pool).await;
    let again = import(&app, &source.url(), false).await;
    for kind in MARKS {
        let c = counts(&again, kind);
        assert_eq!(c.removed, 0, "{kind}: {c:?}");
        if !READ_WHOLE.contains(&kind) {
            assert_eq!((c.read, c.imported), (0, 0), "{kind}: {c:?}");
        }
    }
    balanced(&again);
    unchanged(&marks_snapshot(&pool).await, &before, "a second run");
    let full = import(&app, &source.url(), true).await;
    unchanged(&marks_snapshot(&pool).await, &before, "a full run");
    for kind in MARKS {
        assert_eq!(counts(&full, kind).removed, 0, "{kind}");
    }
    balanced(&full);
    // On a full run too every row is brought or explained.
    for kind in MARKS {
        let c = counts(&full, kind);
        assert_eq!(
            c.imported_total + c.skipped.values().sum::<u64>() as i64,
            c.source_total,
            "{kind}: {c:?}"
        );
    }

    // In una-rs: Brook changes his reaction to the timeline post, takes
    // back his vote on it and no longer keeps post 1; Ada takes back her
    // like of post 1, likes discussion 1 and keeps discussion 2.
    let put = async |auth: &Auth, path: String, body: serde_json::Value| {
        let reply = app.put(&path, auth, body).await;
        assert_eq!(
            reply.status,
            StatusCode::NO_CONTENT,
            "{path}: {}",
            reply.body
        );
    };
    let delete = async |auth: &Auth, path: String| {
        let reply = app.delete(&path, auth).await;
        assert_eq!(
            reply.status,
            StatusCode::NO_CONTENT,
            "{path}: {}",
            reply.body
        );
    };
    let wow = serde_json::json!({ "kind": "wow" });
    put(&brook, format!("/api/v1/content/{fog}/reaction"), wow).await;
    delete(&brook, format!("/api/v1/content/{fog}/vote")).await;
    delete(&brook, format!("/api/v1/content/{}/favorite", post(1))).await;
    delete(&ada, format!("/api/v1/content/{}/reaction", post(1))).await;
    let like = serde_json::json!({ "kind": "like" });
    put(
        &ada,
        format!("/api/v1/content/{}/reaction", discussion(1)),
        like,
    )
    .await;
    put(
        &ada,
        format!("/api/v1/content/{}/favorite", discussion(2)),
        serde_json::Value::Null,
    )
    .await;
    // In UNA: Brook's reaction becomes another, Cyrus takes both of his
    // back and Dana her like; Cyrus no longer keeps discussion 1, and
    // votes post 1 down where he had voted it up. Cyrus likes discussion 2,
    // which is new.
    source
        .run("DELETE FROM bx_timeline_reactions_track WHERE id IN (1, 2, 3)")
        .await;
    source
        .run("INSERT INTO bx_timeline_reactions_track (id, object_id, author_id, reaction, value, date) VALUES (10, 4, 2, 'anger', 1, 1750700000)")
        .await;
    source
        .run("DELETE FROM bx_timeline_votes_track WHERE id = 2")
        .await;
    source
        .run("DELETE FROM bx_forum_favorites_track WHERE id = 1")
        .await;
    source
        .run("DELETE FROM bx_posts_scores_track WHERE id = 2")
        .await;
    source
        .run("INSERT INTO bx_posts_scores_track (id, object_id, author_id, type, date) VALUES (4, 1, 3, 'down', 1750700100)")
        .await;
    source
        .run("INSERT INTO bx_forum_reactions_track (id, object_id, author_id, reaction, value, date) VALUES (2, 2, 3, 'like', 1, 1750700200)")
        .await;

    let theirs = async |app: &TestApp| {
        // Brook's: his own reaction, no vote, no favorite.
        let seen = social(app, fog, &brook).await;
        assert_eq!(seen["mine"]["reaction"], "wow", "{seen}");
        assert!(seen["mine"]["vote"].is_null(), "{seen}");
        assert_eq!(
            social(app, post(1), &brook).await["mine"]["favorite"],
            false
        );
        // Ada's: no like on post 1, her own on discussion 1.
        assert!(social(app, post(1), &ada).await["mine"]["reaction"].is_null());
        let talk = social(app, discussion(1), &ada).await;
        assert_eq!(talk["mine"]["reaction"], "like", "{talk}");
        assert_eq!(
            social(app, discussion(2), &ada).await["mine"]["favorite"],
            true
        );
    };
    // A later run brings what is new and follows the change of a vote
    // that is still the importer's; what UNA took back waits for a full
    // run.
    let next = import(&app, &source.url(), false).await;
    balanced(&next);
    theirs(&app).await;
    let reactions = counts(&next, "reaction");
    assert_eq!(reactions.read, 2, "{reactions:?}");
    assert_eq!(reactions.imported, 1, "Cyrus's like of discussion 2");
    assert_eq!(skipped(reactions), [("changed_in_una_rs", 1)]);
    // (Discussion 2 is in the staff room, which Ada may enter.)
    assert_eq!(
        social(&app, discussion(2), &ada).await["stats"]["reactions"],
        1
    );
    let pier = social(&app, post(1), &Auth::None).await;
    assert_eq!(pier["stats"]["score_up"], 1, "{pier}");
    assert_eq!(pier["stats"]["score_down"], 2);
    let seen = social(&app, fog, &Auth::None).await;
    assert_eq!(seen["stats"]["reactions"], 4, "{seen}");

    let full = import(&app, &source.url(), true).await;
    balanced(&full);
    theirs(&app).await;
    // Cyrus's reaction and Dana's like are gone, Brook's and Ada's stay.
    let seen = social(&app, fog, &Auth::None).await;
    assert_eq!(
        seen["stats"]["reaction_counts"],
        serde_json::json!({ "like": 1, "wow": 1 }),
        "{seen}"
    );
    assert_eq!(seen["stats"]["reactions"], 2);
    assert_eq!(seen["stats"]["score_up"], 0);
    assert_eq!(counts(&full, "reaction").removed, 2);
    // Brook's reaction in UNA is gone and he changed his here: the mark
    // is his, and both of UNA's rows for it, the new reaction and his old
    // like, are left out for that.
    assert_eq!(
        counts(&full, "reaction").skipped.get("changed_in_una_rs"),
        Some(&2),
        "{:?}",
        counts(&full, "reaction")
    );
    // Cyrus's favorite went with UNA's; Brook's stays gone, Ada's stays.
    assert_eq!(counts(&full, "favorite").removed, 1);
    let favorites: Vec<(i64, i64)> =
        sqlx::query_as("SELECT content_id, profile_id FROM favorites ORDER BY 1, 2")
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut expected = vec![(post(3), member(ADA)), (discussion(2), member(ADA))];
    expected.sort_unstable();
    assert_eq!(favorites, expected);
    let talk = social(&app, discussion(1), &Auth::None).await;
    assert_eq!(talk["stats"]["favorites"], 0, "{talk}");
    // Ada's like there is hers, beside Cyrus's from UNA.
    assert_eq!(talk["stats"]["reactions"], 2);
    // Counters are the rows, everywhere.
    let off: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM content_stats s
         WHERE s.reactions <> (SELECT count(*) FROM reactions r WHERE r.target_id = s.content_id)
            OR s.favorites <> (SELECT count(*) FROM favorites f WHERE f.content_id = s.content_id)
            OR s.score_up <> (SELECT count(*) FROM votes v WHERE v.target_id = s.content_id AND v.value = 1)
            OR s.score_down <> (SELECT count(*) FROM votes v WHERE v.target_id = s.content_id AND v.value = -1)
            OR s.reactions <> (SELECT coalesce(sum(count), 0) FROM reaction_counts c WHERE c.target_id = s.content_id)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(off, 0);
    // A third full run finds nothing more to do.
    let settled = marks_snapshot(&pool).await;
    let third = import(&app, &source.url(), true).await;
    balanced(&third);
    unchanged(&marks_snapshot(&pool).await, &settled, "a third full run");
    assert_eq!(counts(&third, "reaction").removed, 0);

    // Ada deletes the timeline post: UNA's new marks on it aren't brought.
    delete(&ada, format!("/api/v1/feed-posts/{fog}")).await;
    source
        .run("INSERT INTO bx_timeline_reactions_track (id, object_id, author_id, reaction, value, date) VALUES (11, 4, 4, 'love', 1, 1750700300)")
        .await;
    source
        .run("INSERT INTO bx_timeline_scores_track (id, object_id, author_id, type, date) VALUES (4, 4, 4, 'up', 1750700400)")
        .await;
    let after = import(&app, &source.url(), false).await;
    balanced(&after);
    assert_eq!(
        skipped(counts(&after, "reaction")),
        [("deleted_in_una_rs", 1)]
    );
    assert_eq!(skipped(counts(&after, "vote")), [("deleted_in_una_rs", 1)]);
    let on_deleted: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM reactions WHERE target_id = $1 AND profile_id = $2",
    )
    .bind(fog)
    .bind(profile(DANA, DANA_ADDED))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(on_deleted, 0);
}

/// The pairs of a table of two profiles, in order.
async fn pairs_of(pool: &PgPool, table: &str, a: &str, b: &str) -> Vec<(i64, i64)> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {a}, {b} FROM {table} ORDER BY 1, 2"
    )))
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Who is banned from which group.
async fn banned(pool: &PgPool) -> Vec<(i64, i64)> {
    sqlx::query_as(
        "SELECT group_id, profile_id FROM group_members WHERE status = 'banned' ORDER BY 1, 2",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

fn sorted(mut pairs: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    pairs.sort_unstable();
    pairs
}

/// A group's ban in UNA is the member's `banned` row here, and a mute is a
/// mute. A ban whose first party is a person does nothing in UNA and isn't
/// brought. Bans hold against what they refuse, come and go with UNA's on
/// any kind of run, and what someone lifted or placed here stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn bans_and_mutes_hold(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "ties", None).await;
    // The walkers banned Brook too, and the bakers Dana, whose request to
    // join UNA still lists. Ada and Cyrus each wrote a ban of their own
    // (of Cyrus, of Brook), as UNA's connections let a member do, to no
    // effect. Ada mutes Brook.
    source
        .run("INSERT INTO sys_profiles_conn_bans (id, module, initiator, content, added) VALUES (10, 'bx_groups', 8, 2, 1750006000), (11, 'bx_persons', 1, 3, 1750006100), (12, 'bx_persons', 3, 2, 1750006200), (13, 'bx_groups', 9, 4, 1750006500)")
        .await;
    // A job (a context of a module una-rs doesn't have) banned Brook, and
    // a group whose profile row is gone banned Ada.
    source
        .run("INSERT INTO sys_profiles (id, account_id, type, content_id, status) VALUES (40, 1, 'bx_jobs', 1, 'active')")
        .await;
    source
        .run("INSERT INTO sys_profiles_conn_bans (id, module, initiator, content, added) VALUES (14, 'bx_jobs', 40, 2, 1750006600), (15, 'bx_groups', 41, 1, 1750006700)")
        .await;
    source
        .run("INSERT INTO bx_timeline_mute (id, initiator, content, mutual, added) VALUES (3, 1, 2, 0, 1750006300)")
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let (walkers, bakers) = (group(WALKERS), group(BAKERS));
    let dana = profile(DANA, DANA_ADDED);

    // Dana's request is a ban here, not a membership.
    let members = counts(&report, "group_member");
    assert_eq!(members.skipped.get("banned"), Some(&1), "{members:?}");
    let accounted = members.imported_total + members.skipped.values().sum::<u64>() as i64;
    assert_eq!(accounted, members.source_total, "{members:?}");
    let bans = counts(&report, "group_ban");
    assert_eq!((bans.read, bans.imported), (12, 4), "{bans:?}");
    assert_eq!(
        skipped(bans),
        [
            ("no_profile", 2),
            ("not_enforced_in_una", 5),
            ("not_imported_module", 1)
        ]
    );
    assert_eq!((bans.source_total, bans.imported_total), (12, 4));
    let mutes = counts(&report, "mute");
    assert_eq!((mutes.read, mutes.imported), (3, 2), "{mutes:?}");
    assert_eq!(skipped(mutes), [("no_profile", 1)]);
    // A person's ban is no block: nobody blocks anybody, and what tied the
    // two in UNA ties them here (Cyrus follows Ada and asked to be her
    // friend).
    assert!(
        pairs_of(&pool, "blocks", "blocker_id", "blocked_id")
            .await
            .is_empty()
    );
    assert!(!report.entities.contains_key("block"));
    let ties: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM follows WHERE follower_id = $1 AND followee_id = $2)
              + (SELECT count(*) FROM friend_requests WHERE from_id = $1 AND to_id = $2)",
    )
    .bind(member(CYRUS))
    .bind(member(ADA))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ties, 2);

    // The banned can't join, and aren't members. Dana's request to join
    // the bakers is no request any more.
    let join = app
        .post(
            &format!("/api/v1/groups/{walkers}/membership"),
            &brook,
            serde_json::json!({}),
        )
        .await;
    assert_eq!(join.status, StatusCode::FORBIDDEN, "{}", join.body);
    assert_eq!(join.body["code"], "banned");
    assert_eq!(
        banned(&pool).await,
        sorted(vec![
            (walkers, member(BROOK)),
            (walkers, dana),
            (bakers, member(CYRUS)),
            (bakers, dana),
        ])
    );
    let relation = async |app: &TestApp, auth: &Auth, other: i64| {
        let reply = app
            .get(&format!("/api/v1/profiles/{other}/connections"), auth)
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        (
            reply.body["viewer"]["blocking"] == true,
            reply.body["viewer"]["muting"] == true,
        )
    };
    assert_eq!(relation(&app, &ada, member(BROOK)).await, (false, true));
    assert_eq!(relation(&app, &ada, member(CYRUS)).await, (false, false));
    // Nobody is told.
    app.kernel.run_pending().await.unwrap();
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);

    // Again, and in full: nothing is written.
    let before = marks_snapshot(&pool).await;
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        balanced(&again);
        unchanged(
            &marks_snapshot(&pool).await,
            &before,
            &format!("full: {full}"),
        );
        for kind in ["group_ban", "mute"] {
            assert_eq!(counts(&again, kind).removed, 0, "{kind}");
        }
    }

    // Here: Ada stops muting Brook, lets him back into the walkers and
    // bans Cyrus from them, who is their moderator in UNA. In UNA: the
    // walkers let Dana back.
    let done = |reply: una_testkit::Reply| {
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    };
    done(
        app.delete(&format!("/api/v1/profiles/{}/mute", member(BROOK)), &ada)
            .await,
    );
    let brooks_ban = format!("/api/v1/groups/{walkers}/members/{}/ban", member(BROOK));
    done(app.delete(&brooks_ban, &ada).await);
    done(
        app.post(
            &format!("/api/v1/groups/{walkers}/members/{}/ban", member(CYRUS)),
            &ada,
            serde_json::Value::Null,
        )
        .await,
    );
    source
        .run("DELETE FROM sys_profiles_conn_bans WHERE id = 1")
        .await;
    for full in [false, true] {
        let next = import(&app, &source.url(), full).await;
        balanced(&next);
        // What UNA lifted is lifted on any run; what was lifted here stays
        // lifted, and what was placed here stays, whatever UNA's list of
        // members says.
        assert_eq!(
            pairs_of(&pool, "mutes", "muter_id", "muted_id").await,
            [(dana, member(CYRUS))]
        );
        assert_eq!(
            banned(&pool).await,
            sorted(vec![
                (walkers, member(CYRUS)),
                (bakers, member(CYRUS)),
                (bakers, dana),
            ]),
            "full: {full}"
        );
        assert_eq!(relation(&app, &ada, member(BROOK)).await, (false, false));
        assert_eq!(
            counts(&next, "group_ban").removed,
            u64::from(!full),
            "full: {full}"
        );
        assert_eq!(counts(&next, "mute").removed, 0);
    }
    // Brook may join the walkers again, who count their members without
    // the banned moderator.
    let join = app
        .post(
            &format!("/api/v1/groups/{walkers}/membership"),
            &brook,
            serde_json::json!({}),
        )
        .await;
    assert!(join.status.is_success(), "{}", join.body);
    let members: i32 = sqlx::query_scalar("SELECT member_count FROM groups WHERE id = $1")
        .bind(walkers)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(members, 2, "Ada and Brook");

    // Ada bans Brook again, herself this time. UNA then replaces its own
    // ban of him with a new row, and lifts that: hers is neither UNA's to
    // write over nor to lift.
    done(app.post(&brooks_ban, &ada, serde_json::Value::Null).await);
    let stamp = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT updated_at::text FROM group_members WHERE group_id = $1 AND profile_id = $2 AND status = 'banned'",
        )
        .bind(walkers)
        .bind(member(BROOK))
        .fetch_optional(&pool)
        .await
        .unwrap()
    };
    let hers = stamp().await.expect("Brook is banned");
    source
        .run("DELETE FROM sys_profiles_conn_bans WHERE id = 10")
        .await;
    source
        .run("INSERT INTO sys_profiles_conn_bans (id, module, initiator, content, added) VALUES (20, 'bx_groups', 8, 2, 1750700000)")
        .await;
    let replaced = import(&app, &source.url(), false).await;
    balanced(&replaced);
    assert_eq!(
        counts(&replaced, "group_ban")
            .skipped
            .get("changed_in_una_rs"),
        Some(&1),
        "{:?}",
        counts(&replaced, "group_ban")
    );
    assert_eq!(stamp().await.as_deref(), Some(hers.as_str()));
    source
        .run("DELETE FROM sys_profiles_conn_bans WHERE id = 20")
        .await;
    for full in [false, true] {
        let lifted = import(&app, &source.url(), full).await;
        balanced(&lifted);
        assert_eq!(counts(&lifted, "group_ban").removed, 0, "full: {full}");
        assert_eq!(
            stamp().await.as_deref(),
            Some(hers.as_str()),
            "full: {full}"
        );
    }

    // An older MySQL gives the ids of deleted rows out again: the bakers
    // lift their ban of Cyrus (row 2), and the next ban written, of Flo,
    // gets its id. And Ghost's account gets an email, so that Ghost is
    // imported at last, whom the walkers banned long ago and who mutes
    // Ada.
    source
        .run("DELETE FROM sys_profiles_conn_bans WHERE id = 2")
        .await;
    source
        .run("INSERT INTO sys_profiles_conn_bans (id, module, initiator, content, added) VALUES (2, 'bx_groups', 9, 10, 1750800000)")
        .await;
    source
        .run("UPDATE sys_accounts SET email = 'ghost@example.test', changed = 1751000000 WHERE id = 6")
        .await;
    let late = import(&app, &source.url(), false).await;
    balanced(&late);
    let flo = profile(FLO, 1_750_000_700);
    let ghost = profile(6, 1_750_000_600);
    assert_eq!(
        counts(&late, "group_ban").removed,
        1,
        "the bakers' ban of Cyrus"
    );
    assert_eq!(
        banned(&pool).await,
        sorted(vec![
            (walkers, member(BROOK)),
            (walkers, member(CYRUS)),
            // UNA lists Ghost as a member of the walkers too: the ban
            // stands before that.
            (walkers, ghost),
            (bakers, dana),
            (bakers, flo),
        ])
    );
    assert_eq!(
        pairs_of(&pool, "mutes", "muter_id", "muted_id").await,
        sorted(vec![(dana, member(CYRUS)), (ghost, member(ADA))])
    );
    // Only the ban of the group whose profile is gone is still left out.
    assert_eq!(
        counts(&late, "group_ban").skipped.get("no_profile"),
        Some(&1)
    );
}

/// A group's ban takes the group out of the banned member's reach: its
/// items leave their home feed, as they do when a group bans someone
/// here, and a closed group's items can't be fetched.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_ban_takes_the_group_out_of_the_feed(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "ban_feed", None).await;
    // The walkers are a closed group here, and Brook is one of them.
    source
        .run("UPDATE bx_groups_data SET allow_view_to = 'c' WHERE id = 1")
        .await;
    source
        .run("INSERT INTO bx_groups_fans (id, initiator, content, mutual, added) VALUES (20, 2, 8, 1, 1750004400), (21, 8, 2, 1, 1750004400)")
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    app.kernel.run_pending().await.unwrap();
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let walkers = group(WALKERS);
    // Cyrus's timeline post in the group, which its members see.
    let walk = Entity::FeedPost.id(5, 1_750_410_000).get();
    let fetched = async |app: &TestApp| {
        app.get(&format!("/api/v1/feed-posts/{walk}"), &brook)
            .await
            .status
    };
    assert_eq!(fetched(&app).await, StatusCode::OK);
    // Ada posts in the group now, which reaches its members' home feeds;
    // and an older item of the group is in Brook's feed as the group's.
    let posted = app
        .post(
            "/api/v1/feed-posts",
            &ada,
            serde_json::json!({ "body_html": "<p>Meet at the gate.</p>", "context_id": walkers.to_string() }),
        )
        .await;
    assert_eq!(posted.status, StatusCode::CREATED, "{}", posted.body);
    app.kernel.run_pending().await.unwrap();
    sqlx::query(
        "INSERT INTO feed_inbox (profile_id, activity_id, actor_id, context_id, reason)
         VALUES ($1, $2, $3, $4, 'context') ON CONFLICT DO NOTHING",
    )
    .bind(member(BROOK))
    .bind(Entity::FeedPostActivity.id(5, 1_750_410_000).get())
    .bind(member(CYRUS))
    .bind(walkers)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    // The texts of what Brook's home feed shows.
    let home = async |app: &TestApp| -> Vec<String> {
        let reply = app.get("/api/v1/feeds/home", &brook).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        reply.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.to_string())
            .collect::<Vec<String>>()
            .into_iter()
            .filter(|a| a.contains("Meet at the gate."))
            .collect()
    };
    assert_eq!(
        home(&app).await.len(),
        1,
        "the group's new post is in his feed"
    );
    let of_the_group = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM feed_inbox WHERE profile_id = $1 AND context_id = $2 AND reason = 'context'",
        )
        .bind(member(BROOK))
        .bind(walkers)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert!(of_the_group().await > 0);

    // The walkers ban Brook in UNA, which still lists him as a member.
    source
        .run("INSERT INTO sys_profiles_conn_bans (id, module, initiator, content, added) VALUES (10, 'bx_groups', 8, 2, 1750700000)")
        .await;
    let told = || async {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM notifications WHERE recipient_id = $1")
            .bind(member(BROOK))
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let told_before = told().await;
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    app.sync().await;
    assert_eq!(fetched(&app).await, StatusCode::NOT_FOUND);
    assert!(home(&app).await.is_empty(), "{:?}", home(&app).await);
    assert_eq!(of_the_group().await, 0);
    let members: i32 = sqlx::query_scalar("SELECT member_count FROM groups WHERE id = $1")
        .bind(walkers)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(members, 2, "Ada and Cyrus");
    // And nobody was told of the ban.
    app.kernel.run_pending().await.unwrap();
    assert_eq!(told().await, told_before);
}

/// The reports UNA's moderators hadn't dealt with are in the moderators'
/// list here. One dealt with here stays so, and a full run takes back the
/// open ones UNA has closed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn open_reports_reach_the_moderators(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "reports", None).await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let brought = counts(&report, "report");
    assert_eq!((brought.read, brought.imported), (5, 3), "{brought:?}");
    assert_eq!(skipped(brought), [("handled_in_una", 1), ("no_target", 1)]);
    assert_eq!((brought.source_total, brought.imported_total), (5, 3));
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let open = async |app: &TestApp| -> Vec<(String, String, String, String)> {
        let reply = app.get("/api/v1/moderation/reports", &ada).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let mut reports: Vec<_> = reply.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let text = |key: &str| r[key].as_str().unwrap().to_owned();
                (
                    text("target_id"),
                    text("target_kind"),
                    text("reason"),
                    text("note"),
                )
            })
            .collect();
        reports.sort();
        reports
    };
    let row = |target: i64, kind: &str, reason: &str, note: &str| {
        (
            target.to_string(),
            kind.to_owned(),
            reason.to_owned(),
            note.to_owned(),
        )
    };
    let mut expected = vec![
        row(post(6), "post", "spam", "Looks like an advert."),
        row(feed_post(4), "feed_post", "other", "Not about the harbour."),
        row(feed_comment(1), "comment", "illegal", ""),
    ];
    expected.sort();
    assert_eq!(open(&app).await, expected);
    assert_eq!(social(&app, post(6), &ada).await["stats"]["comments"], 0);
    let counted: i32 =
        sqlx::query_scalar("SELECT reports FROM content_stats WHERE content_id = $1")
            .bind(post(6))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(counted, 1);
    // Nobody is told of a report that was made long ago.
    app.kernel.run_pending().await.unwrap();
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
    assert!(app.emails().await.is_empty());

    // A run that stopped after writing the reports and before it
    // remembered them (an earlier version could): the next run takes them
    // for its own, writes none again, and can still close them.
    for sql in [
        "DELETE FROM import_ids WHERE entity = 'report'",
        "DELETE FROM import_marks WHERE entity LIKE 'report:%'",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let rows = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT string_agg(concat_ws(',', id, status, xmin::text), ';' ORDER BY id) FROM reports",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let as_written = rows().await;
    let taken_up = import(&app, &source.url(), false).await;
    balanced(&taken_up);
    let brought = counts(&taken_up, "report");
    assert_eq!((brought.read, brought.imported), (5, 3), "{brought:?}");
    assert_eq!(skipped(brought), [("handled_in_una", 1), ("no_target", 1)]);
    assert_eq!(brought.imported_total, 3);
    assert_eq!(rows().await, as_written);

    // Ada dismisses the report of post 6; UNA's moderators close the one
    // of the timeline post.
    let listed = app.get("/api/v1/moderation/reports", &ada).await;
    let of_post = listed.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["target_kind"] == "post")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let resolved = app
        .post(
            &format!("/api/v1/moderation/reports/{of_post}/resolve"),
            &ada,
            serde_json::json!({ "action": "dismiss" }),
        )
        .await;
    assert_eq!(resolved.status, StatusCode::NO_CONTENT, "{}", resolved.body);
    source
        .run("UPDATE bx_timeline_reports_track SET status = 2 WHERE id = 1")
        .await;
    let next = import(&app, &source.url(), false).await;
    balanced(&next);
    assert_eq!(counts(&next, "report").read, 0);
    assert_eq!(open(&app).await.len(), 2);
    let full = import(&app, &source.url(), true).await;
    balanced(&full);
    assert_eq!(counts(&full, "report").removed, 1);
    assert_eq!(
        open(&app).await,
        [row(feed_comment(1), "comment", "illegal", "")]
    );
    let dismissed: String = sqlx::query_scalar("SELECT status::text FROM reports WHERE id = $1")
        .bind(of_post.parse::<i64>().unwrap())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(dismissed, "dismissed");
    // And again: nothing more.
    let before = marks_snapshot(&pool).await;
    let again = import(&app, &source.url(), true).await;
    unchanged(&marks_snapshot(&pool).await, &before, "another full run");
    assert_eq!(counts(&again, "report").removed, 0);
}

/// Reactions an earlier version brought, which remembered nothing of
/// them: the first run of this one reads them again and remembers the ones
/// that are still as UNA has them, without writing them; one changed here
/// since stays as it is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn reactions_of_an_earlier_import_are_taken_up(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "taken_up", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    // As the earlier version left things: the rows, and nothing about
    // them. Brook has changed his reaction to post 1 since.
    let changed = app
        .put(
            &format!("/api/v1/content/{}/reaction", post(1)),
            &brook,
            serde_json::json!({ "kind": "sad" }),
        )
        .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.body);
    for sql in [
        "DELETE FROM import_ids WHERE entity = 'reaction'",
        "DELETE FROM import_marks WHERE entity LIKE 'reaction:%'",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let rows = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT string_agg(concat_ws(',', target_id, profile_id, kind, created_at, xmin::text), ';' ORDER BY target_id, profile_id) FROM reactions",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = rows().await;
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    assert_eq!(rows().await, before);
    let reactions = counts(&report, "reaction");
    assert_eq!(reactions.read, 29, "{reactions:?}");
    // Brook's reaction to post 1 finds his own mark and leaves it, and so
    // does his like of it; and the earlier of Cyrus's two reactions to the
    // timeline post finds the later one there, before that is remembered.
    assert_eq!(reactions.skipped.get("changed_in_una_rs"), Some(&3));
    let remembered: i64 =
        sqlx::query_scalar("SELECT count(*) FROM import_ids WHERE entity = 'reaction'")
            .fetch_one(&pool)
            .await
            .unwrap();
    // All but Brook's; without the files the photo and the file aren't
    // imported, nor the reactions to them.
    let files = std::env::var_os("UNA_IMPORT_FILES").is_some();
    assert_eq!(remembered, if files { 18 } else { 16 });
    // From here they follow UNA: Cyrus takes his reaction to post 1 back.
    source
        .run("DELETE FROM bx_posts_reactions_track WHERE id = 2")
        .await;
    let full = import(&app, &source.url(), true).await;
    assert_eq!(counts(&full, "reaction").removed, 1);
    let left: Vec<String> =
        sqlx::query_scalar("SELECT kind FROM reactions WHERE target_id = $1 ORDER BY kind")
            .bind(post(1))
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(left, ["like", "sad", "sad"]);
}

/// A run that stops after a batch of marks leaves the counters of what
/// that batch marked equal to the rows, timeline posts and comments too,
/// which no later run would count again: the next run reads on from where
/// the stopped one got to.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn counters_survive_a_run_that_stops(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "stopped", None).await;
    // The reactions and likes are read, and then the scores of posts
    // can't be: a view of a table that isn't there is no missing table.
    sqlx::raw_sql(
        "RENAME TABLE bx_posts_scores_track TO scores_kept;
         CREATE TABLE scores_gone LIKE scores_kept;
         CREATE VIEW bx_posts_scores_track AS SELECT * FROM scores_gone;
         DROP TABLE scores_gone",
    )
    .execute(&source.pool)
    .await
    .unwrap();
    let app = app(&pool).await;
    let options = Options {
        source: source.url(),
        full: false,
        files: None,
    };
    let stopped = una_importer::run(app.state(), &options).await;
    assert!(stopped.is_err(), "the run stops at the scores");
    let reactions: i64 = sqlx::query_scalar("SELECT count(*) FROM reactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(reactions > 10, "the reactions were written: {reactions}");
    let off = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM content_stats s
             WHERE s.reactions <> (SELECT count(*) FROM reactions r WHERE r.target_id = s.content_id)
                OR s.reactions <> (SELECT coalesce(sum(count), 0) FROM reaction_counts c WHERE c.target_id = s.content_id)
                OR s.favorites <> (SELECT count(*) FROM favorites f WHERE f.content_id = s.content_id)
                OR s.score_up <> (SELECT count(*) FROM votes v WHERE v.target_id = s.content_id AND v.value = 1)
                OR s.comments <> (SELECT count(*) FROM comments m JOIN content k ON k.id = m.id
                                  WHERE m.target_id = s.content_id AND k.state = 'published')
                OR s.reports <> (SELECT count(*) FROM reports r WHERE r.target_id = s.content_id)
                OR EXISTS (SELECT 1 FROM comments p WHERE p.target_id = s.content_id
                           AND p.replies <> (SELECT count(*) FROM comments q JOIN content k ON k.id = q.id
                                             WHERE q.parent_id = p.id AND k.state = 'published'))",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert_eq!(
        off().await,
        0,
        "counters are the rows where the run stopped"
    );
    let counted = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (i32, i32)>(
                "SELECT comments, reactions FROM content_stats WHERE content_id = $1",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    // The timeline post and a comment on it: marked, and counted.
    assert_eq!(counted(feed_post(4)).await, (3, 4));
    assert_eq!(counted(feed_comment(1)).await, (0, 2));

    // The table is back; a plain run goes on.
    sqlx::raw_sql(
        "DROP VIEW bx_posts_scores_track; RENAME TABLE scores_kept TO bx_posts_scores_track",
    )
    .execute(&source.pool)
    .await
    .unwrap();
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    // The reactions aren't read again, and are still counted.
    assert_eq!(counts(&report, "reaction").read, 0);
    assert_eq!(counts(&report, "vote").imported, 5);
    assert_eq!(off().await, 0);
    assert_eq!(counted(feed_post(4)).await, (3, 4));
    assert_eq!(counted(feed_comment(1)).await, (0, 2));
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let seen = social(&app, feed_post(4), &ada).await;
    assert_eq!(seen["stats"]["reactions"], 4, "{seen}");
    assert_eq!(seen["stats"]["score_up"], 1);
    let reports = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i32>("SELECT reports FROM content_stats WHERE content_id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(reports(feed_post(4)).await, 1);
    let starter = post(3);
    assert_eq!(counted(starter).await.0, 1);

    // A full run that stops at the reports of comments, after those of
    // posts and of the timeline: UNA has dropped the one comment on post
    // 3, which nothing else of the run reads, and its moderators closed
    // the report of the timeline post.
    sqlx::raw_sql(
        "RENAME TABLE sys_cmts_reports_track TO reports_kept;
         CREATE TABLE reports_gone LIKE reports_kept;
         CREATE VIEW sys_cmts_reports_track AS SELECT * FROM reports_gone;
         DROP TABLE reports_gone;
         DELETE FROM bx_posts_cmts WHERE cmt_id = 7;
         UPDATE bx_timeline_reports_track SET status = 2 WHERE id = 1",
    )
    .execute(&source.pool)
    .await
    .unwrap();
    let options = Options {
        source: source.url(),
        full: true,
        files: None,
    };
    let stopped = una_importer::run(app.state(), &options).await;
    assert!(stopped.is_err(), "the run stops at the reports of comments");
    assert_eq!(
        off().await,
        0,
        "counters are the rows where the full run stopped"
    );
    assert_eq!(counted(starter).await.0, 0, "the comment that went");
    assert_eq!(reports(feed_post(4)).await, 0, "the report UNA closed");
    // The table is back; a plain run goes on, and the counters stay.
    sqlx::raw_sql(
        "DROP VIEW sys_cmts_reports_track; RENAME TABLE reports_kept TO sys_cmts_reports_track",
    )
    .execute(&source.pool)
    .await
    .unwrap();
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    assert_eq!(off().await, 0);
    assert_eq!(reports(feed_comment(1)).await, 1);
    assert_eq!(reports(feed_post(4)).await, 0);
}

/// A comment's moderation follows UNA where that hides it: a full run
/// holds back the comments an earlier version brought as approved though
/// UNA held them, and the ones UNA's moderators hid since. What a
/// moderator here decided stays, and UNA approving later shows nothing
/// here by itself.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comments_moderation_follows_una_where_it_hides(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "moderation", None).await;
    // Another comment UNA holds back, on the same timeline post.
    source
        .run("INSERT INTO bx_timeline_comments (cmt_id, cmt_object_id, cmt_author_id, cmt_text, cmt_time) VALUES (11, 4, 4, 'Held as well.', 1750401400)")
        .await;
    source
        .run("INSERT INTO sys_cmts_ids (id, system_id, cmt_id, author_id, status_admin) VALUES (20, 3, 11, 4, 'pending')")
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let fog = feed_post(4);
    let held_too = Entity::FeedComment.id(11, 1_750_401_400).get();
    let moderation = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT moderation::text FROM content WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(moderation(feed_comment(3)).await, "pending");
    assert_eq!(moderation(held_too).await, "pending");
    // As an earlier version left the first: approved, whatever UNA said,
    // and never touched since. The second Ada approves, as a moderator.
    sqlx::query("UPDATE content SET moderation = 'approved' WHERE id = $1")
        .bind(feed_comment(3))
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let approved = app
        .post(
            &format!("/api/v1/moderation/content/{held_too}"),
            &ada,
            serde_json::json!({ "decision": "approve" }),
        )
        .await;
    assert_eq!(approved.status, StatusCode::NO_CONTENT, "{}", approved.body);
    assert_eq!(
        comments_of(&app, fog, &Auth::None).await,
        [
            "Could barely see the pier.",
            "Cheap watches, ask me.",
            "Held as well."
        ]
    );
    // UNA's moderators hide Brook's comment, which came approved. They
    // hide his comment on post 1 too, which Ada was told of here and kept:
    // she dismissed the report of it, which leaves the comment as it was.
    source
        .run("UPDATE sys_cmts_ids SET status_admin = 'hidden' WHERE id IN (1, 3)")
        .await;
    let reported = app
        .post(
            &format!("/api/v1/content/{}/report", post_comment_one()),
            &ada,
            serde_json::json!({ "reason": "spam" }),
        )
        .await;
    assert_eq!(reported.status, StatusCode::ACCEPTED, "{}", reported.body);
    let open = app.get("/api/v1/moderation/reports", &ada).await;
    let report_id = open.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["target_id"].as_str() == Some(post_comment_one().to_string().as_str()))
        .unwrap_or_else(|| panic!("{}", open.body))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let dismissed = app
        .post(
            &format!("/api/v1/moderation/reports/{report_id}/resolve"),
            &ada,
            serde_json::json!({ "action": "dismiss" }),
        )
        .await;
    assert_eq!(
        dismissed.status,
        StatusCode::NO_CONTENT,
        "{}",
        dismissed.body
    );
    // A run that reads nothing again changes nothing.
    import(&app, &source.url(), false).await;
    assert_eq!(comments_of(&app, fog, &Auth::None).await.len(), 3);

    let full = import(&app, &source.url(), true).await;
    balanced(&full);
    app.sync().await;
    assert_eq!(
        notes(counts(&full, "feed_comment")),
        [("held_as_in_una", 2)]
    );
    assert_eq!(moderation(feed_comment(3)).await, "pending");
    assert_eq!(moderation(feed_comment(1)).await, "rejected");
    // What Ada decided stays, though UNA still holds that comment.
    assert_eq!(moderation(held_too).await, "approved");
    assert_eq!(comments_of(&app, fog, &Auth::None).await, ["Held as well."]);
    // And what she kept after the report stays shown.
    assert_eq!(moderation(post_comment_one()).await, "approved");

    // UNA approves both of its own later: that shows nothing here until a
    // moderator here says so. And a second full run writes nothing.
    source
        .run("UPDATE sys_cmts_ids SET status_admin = 'active' WHERE id IN (3, 4)")
        .await;
    let before = marks_snapshot(&pool).await;
    let again = import(&app, &source.url(), true).await;
    unchanged(&marks_snapshot(&pool).await, &before, "a second full run");
    assert!(notes(counts(&again, "feed_comment")).is_empty());
    assert_eq!(moderation(feed_comment(3)).await, "pending");
    assert_eq!(moderation(feed_comment(1)).await, "rejected");
}

/// Follows, friendships and requests follow UNA while they are as the
/// importer wrote them: one made or ended here stays through every kind
/// of run, a full run takes back what UNA dropped, and none is brought
/// between two of whom one blocks the other here.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn follows_and_friends_follow_una_until_changed_in_una_rs(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "graph", None).await;
    // Dana follows Ada and Brook as well.
    source
        .run("INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES (6, 4, 1, 1750003450), (7, 4, 2, 1750003460)")
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let dana = profile(DANA, DANA_ADDED);
    let (a, b, c) = (member(ADA), member(BROOK), member(CYRUS));

    let follows = counts(&report, "follow");
    assert_eq!((follows.read, follows.imported), (7, 6), "{follows:?}");
    assert_eq!(skipped(follows), [("no_profile", 1)]);
    assert_eq!((follows.source_total, follows.imported_total), (7, 6));
    // A friendship is a row each way in UNA and one here.
    let friends = counts(&report, "friend");
    assert_eq!((friends.read, friends.imported), (2, 1), "{friends:?}");
    assert_eq!(skipped(friends), [("other_side", 1)]);
    assert_eq!((friends.source_total, friends.imported_total), (2, 1));
    let requests = counts(&report, "friend_request");
    assert_eq!((requests.read, requests.imported), (1, 1), "{requests:?}");
    let follows_now = || pairs_of(&pool, "follows", "follower_id", "followee_id");
    let walkers = group(WALKERS);
    assert_eq!(
        follows_now().await,
        sorted(vec![
            (b, a),
            (c, a),
            (a, b),
            (c, walkers),
            (dana, a),
            (dana, b)
        ])
    );
    assert_eq!(
        pairs_of(&pool, "friendships", "a_id", "b_id").await,
        sorted(vec![(a.min(b), a.max(b))])
    );
    assert_eq!(
        pairs_of(&pool, "friend_requests", "from_id", "to_id").await,
        [(c, a)]
    );
    let stats = |profile: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (i32, i32, i32)>(
                "SELECT followers, following, friends FROM profile_stats WHERE profile_id = $1",
            )
            .bind(profile)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(stats(a).await, (3, 1, 1));
    // The time of a follow is UNA's.
    let at: String = sqlx::query_scalar(
        "SELECT to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') FROM follows WHERE follower_id = $1 AND followee_id = $2",
    )
    .bind(b)
    .bind(a)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(at, "2025-06-15 15:56:40.000000");

    // Again, and in full: nothing is written, nothing removed.
    let before = marks_snapshot(&pool).await;
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        balanced(&again);
        unchanged(
            &marks_snapshot(&pool).await,
            &before,
            &format!("full: {full}"),
        );
        for kind in ["follow", "friend", "friend_request"] {
            assert_eq!(counts(&again, kind).removed, 0, "{kind}");
        }
    }

    // The follows an earlier version brought, of which nothing was
    // remembered: taken up as they are, without a write.
    for sql in [
        "DELETE FROM import_ids WHERE entity IN ('follow', 'friend', 'friend_request')",
        "DELETE FROM import_marks WHERE entity LIKE 'follow:%' OR entity LIKE 'friend%'",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    let rows = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT concat_ws('|',
                (SELECT string_agg(concat_ws(',', follower_id, followee_id, created_at, xmin::text), ';' ORDER BY 1) FROM follows),
                (SELECT string_agg(concat_ws(',', a_id, b_id, created_at, xmin::text), ';' ORDER BY 1) FROM friendships),
                (SELECT string_agg(concat_ws(',', from_id, to_id, created_at, xmin::text), ';' ORDER BY 1) FROM friend_requests))",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let as_brought = rows().await;
    let taken_up = import(&app, &source.url(), false).await;
    balanced(&taken_up);
    assert_eq!(rows().await, as_brought);
    assert_eq!(counts(&taken_up, "follow").imported_total, 6);
    assert_eq!(counts(&taken_up, "friend").imported_total, 1);

    // Here: Ada stops following Brook and follows Cyrus, and ends her
    // friendship with Brook; Brook blocks Dana, which ends her follow of
    // him. In UNA: Cyrus stops following Ada, Dana follows Cyrus and Brook
    // follows Dana, and Ada accepts Cyrus's request.
    let done = |reply: una_testkit::Reply| {
        assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    };
    done(
        app.delete(&format!("/api/v1/profiles/{b}/friend"), &ada)
            .await,
    );
    done(
        app.delete(&format!("/api/v1/profiles/{b}/follow"), &ada)
            .await,
    );
    done(
        app.post(
            &format!("/api/v1/profiles/{c}/follow"),
            &ada,
            serde_json::Value::Null,
        )
        .await,
    );
    done(
        app.post(
            &format!("/api/v1/profiles/{dana}/block"),
            &brook,
            serde_json::Value::Null,
        )
        .await,
    );
    source
        .run("DELETE FROM sys_profiles_conn_subscriptions WHERE id = 2")
        .await;
    source
        .run("INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES (8, 4, 3, 1750700000), (9, 2, 4, 1750700100)")
        .await;
    source
        .run("UPDATE sys_profiles_conn_friends SET mutual = 1 WHERE id = 3")
        .await;
    source
        .run("INSERT INTO sys_profiles_conn_friends (id, initiator, content, mutual, added) VALUES (4, 1, 3, 1, 1750700200)")
        .await;
    let next = import(&app, &source.url(), false).await;
    balanced(&next);
    // What is new came, but for the follow across Brook's block; what UNA
    // dropped waits for a full run; what was done here stays.
    let follows = counts(&next, "follow");
    assert_eq!((follows.read, follows.imported), (2, 1), "{follows:?}");
    assert_eq!(skipped(follows), [("blocked", 1)]);
    assert_eq!(
        follows_now().await,
        sorted(vec![
            (b, a),
            (c, a),
            (a, c),
            (c, walkers),
            (dana, a),
            (dana, c)
        ])
    );
    // Ada and Cyrus are friends now, with no request left between them.
    assert_eq!(
        pairs_of(&pool, "friendships", "a_id", "b_id").await,
        [(a.min(c), a.max(c))]
    );
    assert!(
        pairs_of(&pool, "friend_requests", "from_id", "to_id")
            .await
            .is_empty()
    );

    for round in 0..2 {
        let full = import(&app, &source.url(), true).await;
        balanced(&full);
        // Cyrus's follow of Ada went with UNA's row. Ada's own follow of
        // Cyrus stays, her unfollow of Brook and the end of their
        // friendship stay, and so does what Brook's block ended.
        assert_eq!(
            follows_now().await,
            sorted(vec![(b, a), (a, c), (c, walkers), (dana, a), (dana, c)]),
            "round {round}"
        );
        assert_eq!(
            pairs_of(&pool, "friendships", "a_id", "b_id").await,
            [(a.min(c), a.max(c))]
        );
        assert!(
            pairs_of(&pool, "friend_requests", "from_id", "to_id")
                .await
                .is_empty()
        );
        assert_eq!(counts(&full, "follow").removed, u64::from(round == 0));
        assert_eq!(counts(&full, "friend").removed, 0);
        // The request UNA turned into a friendship is no request there.
        assert_eq!(counts(&full, "friend_request").removed, 0);
        assert_eq!(stats(a).await, (2, 1, 1), "round {round}");
        assert_eq!(stats(c).await, (2, 1, 1));
    }
    let relation = app
        .get(&format!("/api/v1/profiles/{b}/connections"), &ada)
        .await;
    assert_eq!(
        relation.body["viewer"]["following"], false,
        "{}",
        relation.body
    );
    assert_eq!(relation.body["viewer"]["friends"], false);
}

/// Counts the statements this thread sends about reactions, to UNA and to
/// una-rs.
struct MarkStatements(Arc<std::sync::atomic::AtomicUsize>);

impl tracing::Subscriber for MarkStatements {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Statement(bool);
        impl tracing::field::Visit for Statement {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                // UNA's tables of reactions and likes, the events they
                // name, and una-rs's reactions, their counters and what is
                // remembered of them.
                const NAMES: [&str; 7] = [
                    "reactions_track",
                    "votes_track",
                    "bx_timeline_events WHERE id IN",
                    "reactions",
                    "reaction_counts",
                    "content_stats",
                    "import_ids",
                ];
                if field.name() == "db.statement" && NAMES.iter().any(|t| value.contains(t)) {
                    self.0 = true;
                }
            }

            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.record_str(field, &format!("{value:?}"));
            }
        }
        let mut statement = Statement(false);
        event.record(&mut statement);
        if statement.0 {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// A batch of marks costs a fixed number of statements, of UNA and of
/// una-rs: sixty more reactions and likes, on timeline posts, on a module
/// item's event and on a post, by several members, cost none.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_batch_of_marks_costs_a_fixed_number_of_statements(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "mark_statements", None).await;
    let app = app(&pool).await;
    let statements = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    // With one subscriber in the process, tracing asks whichever thread
    // first logs a statement for its own, and the tests beside this one
    // have none; with two it asks them all.
    let _second = tracing::Dispatch::new(MarkStatements(Arc::default()));
    let counted = async |full: bool| {
        let before = statements.load(std::sync::atomic::Ordering::Relaxed);
        let guard = tracing::subscriber::set_default(MarkStatements(statements.clone()));
        let report = import(&app, &source.url(), full).await;
        drop(guard);
        (
            statements.load(std::sync::atomic::Ordering::Relaxed) - before,
            report,
        )
    };
    let (first, _) = counted(false).await;
    assert!(first > 10, "the statements are counted: {first}");
    // Every member reacts to every item the marks below are on, so that
    // what is remembered comes from the same tables before and after
    // (a full run asks UNA about each table it remembers rows of).
    let few = [
        "INSERT INTO bx_timeline_reactions_track (object_id, author_id, reaction, value, date)
         SELECT e.id, p.seq, 'anger', 1, {at} + p.seq
         FROM seq_1_to_4 p, (SELECT 4 AS id UNION SELECT 9 UNION SELECT 1) e",
        "INSERT INTO bx_posts_votes_track (object_id, author_id, value, date)
         SELECT 2, seq, 1, {at} + seq FROM seq_1_to_4",
    ];
    for change in few {
        source.run(&change.replace("{at}", "1751000000")).await;
    }
    counted(true).await;
    // A full run with a few new marks, and one with eighty more: reactions
    // to two timeline posts and to the event of post 1, by the four
    // members in turn, and likes of post 2.
    for change in few {
        source.run(&change.replace("{at}", "1751100000")).await;
    }
    let (small, _) = counted(true).await;
    for change in [
        "INSERT INTO bx_timeline_reactions_track (object_id, author_id, reaction, value, date)
         SELECT ELT(1 + seq MOD 3, 4, 9, 1), 1 + seq MOD 4, ELT(1 + seq MOD 2, 'love', 'joy'), 1, 1751200000 + seq
         FROM seq_1_to_60",
        "INSERT INTO bx_posts_votes_track (object_id, author_id, value, date)
         SELECT 2, 1 + seq MOD 4, 1, 1751200000 + seq FROM seq_1_to_20",
    ] {
        source.run(change).await;
    }
    let (large, report) = counted(true).await;
    balanced(&report);
    let reactions = counts(&report, "reaction");
    assert_eq!(reactions.read, 29 + 16 + 16 + 80, "{reactions:?}");
    assert_eq!(large, small, "eighty more marks, no more statements");
    // And of runs that read only what is new: four marks, then forty.
    source
        .run(
            "INSERT INTO bx_timeline_reactions_track (object_id, author_id, reaction, value, date)
              SELECT 9, seq, 'anger', 1, 1751300000 + seq FROM seq_1_to_4",
        )
        .await;
    let (few, _) = counted(false).await;
    source
        .run(
            "INSERT INTO bx_timeline_reactions_track (object_id, author_id, reaction, value, date)
              SELECT 9, 1 + seq MOD 4, 'sadness', 1, 1751400000 + seq FROM seq_1_to_40",
        )
        .await;
    let (many, report) = counted(false).await;
    balanced(&report);
    assert_eq!(counts(&report, "reaction").read, 40);
    assert_eq!(many, few, "forty new marks cost what four do");
}

/// Reactions, follows, friendships and requests that an earlier version
/// brought from UNA rows without a date, stamping them with the moment of
/// that import and remembering nothing: the first run of this one takes
/// them up as they are, without a write, and from then on they follow UNA.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn dateless_marks_of_an_earlier_import_are_taken_up(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "dateless", None).await;
    // Ada loves post 6, Dana follows Cyrus, Dana and Flo are friends and
    // Eli asks Ada to be his friend: UNA kept no date of any.
    for sql in [
        "INSERT INTO bx_posts_reactions_track (id, object_id, author_id, reaction, value, date) VALUES (10, 6, 1, 'love', 1, 0)",
        "INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES (6, 4, 3, 0)",
        "INSERT INTO sys_profiles_conn_friends (id, initiator, content, mutual, added) VALUES (4, 4, 10, 1, 0), (5, 10, 4, 1, 0), (6, 5, 1, 0, 0)",
    ] {
        source.run(sql).await;
    }
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let (ada, cyrus) = (member(ADA), member(CYRUS));
    let dana = profile(DANA, DANA_ADDED);
    let eli = profile(ELI, 1_750_000_500);
    let flo = profile(FLO, 1_750_000_700);
    let (low, high) = (dana.min(flo), dana.max(flo));
    // As the earlier version left them: stamped with the moment it ran,
    // and nothing remembered of anything of these kinds.
    let then = "'2026-11-17 10:00:00.123456+00'";
    for sql in [
        format!("UPDATE reactions SET created_at = {then} WHERE target_id = {} AND profile_id = {ada}", post(6)),
        format!("UPDATE follows SET created_at = {then} WHERE follower_id = {dana} AND followee_id = {cyrus}"),
        format!("UPDATE friendships SET created_at = {then} WHERE a_id = {low} AND b_id = {high}"),
        format!("UPDATE friend_requests SET created_at = {then} WHERE from_id = {eli} AND to_id = {ada}"),
        "DELETE FROM import_ids WHERE entity IN ('reaction', 'follow', 'friend', 'friend_request')".to_owned(),
        "DELETE FROM import_marks WHERE entity LIKE 'reaction:%' OR entity LIKE 'follow:%' OR entity LIKE 'friend%'".to_owned(),
    ] {
        let done = sqlx::query(sqlx::AssertSqlSafe(sql.clone()))
            .execute(&pool)
            .await
            .unwrap();
        assert!(done.rows_affected() > 0, "{sql}");
    }
    app.sync().await;
    let rows = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT concat_ws('|',
                (SELECT string_agg(concat_ws(',', target_id, profile_id, kind, created_at, xmin::text), ';' ORDER BY 1) FROM reactions),
                (SELECT string_agg(concat_ws(',', follower_id, followee_id, created_at, xmin::text), ';' ORDER BY 1) FROM follows),
                (SELECT string_agg(concat_ws(',', a_id, b_id, created_at, xmin::text), ';' ORDER BY 1) FROM friendships),
                (SELECT string_agg(concat_ws(',', from_id, to_id, created_at, xmin::text), ';' ORDER BY 1) FROM friend_requests))",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = rows().await;
    let report = import(&app, &source.url(), false).await;
    balanced(&report);
    assert_eq!(rows().await, before, "taken up without a write");
    for kind in ["reaction", "follow", "friend", "friend_request"] {
        let c = counts(&report, kind);
        // Of the reactions, the earlier of Cyrus's two to the timeline
        // post finds the later there before that is remembered, as in
        // `reactions_of_an_earlier_import_are_taken_up`; nothing else is
        // taken for a member's own.
        let expected = (kind == "reaction").then_some(&1);
        assert_eq!(
            c.skipped.get("changed_in_una_rs"),
            expected,
            "{kind}: {c:?}"
        );
        assert!(!c.notes.contains_key("changed_in_una_rs"), "{kind}: {c:?}");
    }
    // Remembered with the time they hold.
    let stamps: Vec<i64> = sqlx::query_scalar(
        "SELECT (written->>3)::bigint FROM import_ids
         WHERE entity IN ('reaction', 'follow', 'friend', 'friend_request')
           AND (written->>3)::bigint = (EXTRACT(EPOCH FROM timestamptz '2026-11-17 10:00:00.123456+00') * 1000000)::bigint",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(stamps.len(), 4, "{stamps:?}");
    // A second run writes nothing either.
    let again = import(&app, &source.url(), true).await;
    balanced(&again);
    assert_eq!(rows().await, before);

    // UNA drops them all: a full run takes them back, being still as the
    // importer has them.
    for sql in [
        "DELETE FROM bx_posts_reactions_track WHERE id = 10",
        "DELETE FROM sys_profiles_conn_subscriptions WHERE id = 6",
        "DELETE FROM sys_profiles_conn_friends WHERE id IN (4, 5, 6)",
    ] {
        source.run(sql).await;
    }
    let full = import(&app, &source.url(), true).await;
    balanced(&full);
    for kind in ["reaction", "follow", "friend", "friend_request"] {
        assert_eq!(counts(&full, kind).removed, 1, "{kind}");
    }
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM reactions WHERE target_id = $1 AND profile_id = $2)
              + (SELECT count(*) FROM follows WHERE follower_id = $3 AND followee_id = $4)
              + (SELECT count(*) FROM friendships WHERE a_id = $5 AND b_id = $6)
              + (SELECT count(*) FROM friend_requests WHERE from_id = $7 AND to_id = $2)",
    )
    .bind(post(6))
    .bind(ada)
    .bind(dana)
    .bind(cyrus)
    .bind(low)
    .bind(high)
    .bind(eli)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

// ---------------------------------------------------------------------
// Events

/// The una-rs id of one of the fixture's events.
fn event(legacy: i64) -> i64 {
    let added = match legacy {
        11 => 1_751_300_000,
        12 => 1_751_310_000,
        13 => 1_751_320_000,
        14 => 1_751_330_000,
        other => panic!("no fixture event {other}"),
    };
    Entity::Event.id(legacy, added).get()
}

/// Who answered an event, and how, as its attendees' list answers it.
async fn attendees(app: &TestApp, legacy: i64, auth: &Auth) -> Vec<(i64, String)> {
    let reply = app
        .get(&format!("/api/v1/events/{}/attendees", event(legacy)), auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let mut found: Vec<(i64, String)> = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["profile"]["id"].as_str().unwrap().parse().unwrap(),
                a["status"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

/// Events, their answers and what the importer remembers of them, with
/// the row versions.
async fn events_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', e.id, e.title, e.location, e.timezone, e.cover_media_id, e.going_count, e.xmin::text), ';' ORDER BY e.id) FROM events e),
            (SELECT string_agg(concat_ws(',', event_id, profile_id, status, created_at, xmin::text), ';' ORDER BY event_id, profile_id) FROM event_attendees),
            (SELECT string_agg(concat_ws(',', c.id, c.audience, c.state, c.moderation, c.updated_at, c.xmin::text), ';' ORDER BY c.id) FROM content c WHERE c.kind = 'event'),
            (SELECT string_agg(concat_ws(',', m.id, m.content_id, m.position, m.xmin::text), ';' ORDER BY m.id) FROM media m JOIN content c ON c.id = m.content_id WHERE c.kind = 'event'),
            (SELECT string_agg(concat_ws(',', entity, legacy_id, id, written, xmin::text), ';' ORDER BY entity, legacy_id)
             FROM import_ids WHERE entity IN ('event', 'event_rsvp', 'event_comment', 'event_activity')))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// An event arrives as an item with its answers, its cover and picture,
/// its comment and its activity, for whom UNA showed it to: a public one
/// for guests, a members' one for members, a closed one for its author
/// alone, one in a group as the group's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn events_arrive_for_who_may_see_them(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &fixture, false).await;
    let brought = counts(&report, "event");
    assert_eq!((brought.read, brought.imported), (5, 4), "{brought:?}");
    assert_eq!(skipped(brought), [("no_author", 1)]);
    assert_eq!(notes(brought), [("closed_made_private", 1)]);
    let rsvps = counts(&report, "event_rsvp");
    assert_eq!(
        skipped(rsvps),
        [("no_author", 1), ("pending_in_una", 1)],
        "{rsvps:?}"
    );
    assert_eq!(report.not_imported.get("event_repeats"), Some(&1));
    assert_eq!(report.not_imported.get("event_roles"), Some(&1));

    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let path = |legacy| format!("/api/v1/events/{}", event(legacy));

    // The public one, for anyone.
    let cleanup = app.get(&path(11), &Auth::None).await;
    assert_eq!(cleanup.status, StatusCode::OK, "{}", cleanup.body);
    let e = &cleanup.body;
    assert_eq!(e["title"], "Harbour clean-up");
    assert_eq!(
        e["body_html"],
        "<p>Bring <b>gloves</b>; we start at the slipway.</p>"
    );
    assert_eq!(e["location"], "Harbour Road 2, Porthleven, TR13, GB");
    assert_eq!(e["timezone"], "Europe/London");
    assert_eq!(e["starts_at"], "2027-01-15T08:00:00Z");
    assert_eq!(e["ends_at"], "2027-01-15T10:00:00Z");
    assert_eq!(e["all_day"], false);
    assert_eq!(e["capacity"], serde_json::Value::Null);
    assert_eq!(e["audience"], "public");
    assert_eq!(e["going_count"], 3);
    assert_eq!(e["stats"]["comments"], 1);
    assert_eq!(e["stats"]["views"], 12);
    if std::env::var_os("UNA_IMPORT_FILES").is_some() {
        assert_eq!(e["cover"]["original_name"], "slipway.png", "{e}");
        // The picture of UNA's event profile is its first attachment.
        assert_eq!(names(&e["media"]), ["gloves.png"]);
    }
    assert_eq!(
        attendees(&app, 11, &Auth::None).await,
        sorted_answers(&[(ADA, "going"), (BROOK, "going"), (CYRUS, "going")])
    );
    // Brook's comment, under it.
    let comments = app
        .get(
            &format!("/api/v1/content/{}/comments", event(11)),
            &Auth::None,
        )
        .await;
    assert_eq!(comments.status, StatusCode::OK, "{}", comments.body);
    assert_eq!(
        comments.body["items"][0]["body"], "I will bring bin bags.",
        "{}",
        comments.body
    );

    // The members' one: not for guests. No zone is UTC; the place is the
    // event's own column. Dana asked to join and wasn't let in.
    assert_eq!(
        app.get(&path(12), &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    let supper = app.get(&path(12), &ada).await;
    assert_eq!(supper.status, StatusCode::OK, "{}", supper.body);
    assert_eq!(supper.body["timezone"], "UTC");
    assert_eq!(supper.body["location"], "Porthleven, GB");
    // An end at its start is no end.
    assert_eq!(supper.body["ends_at"], serde_json::Value::Null);
    assert_eq!(supper.body["going_count"], 1);
    assert_eq!(
        attendees(&app, 12, &ada).await,
        sorted_answers(&[(BROOK, "going")])
    );

    // The closed one is its author's: Brook, its fan in UNA, saw it there
    // but has no audience to see it by here.
    assert_eq!(
        app.get(&path(13), &brook).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get(&path(13), &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(app.get(&path(13), &ada).await.status, StatusCode::OK);

    // The walk is the public group's.
    let walk = app.get(&path(14), &Auth::None).await;
    assert_eq!(walk.status, StatusCode::OK, "{}", walk.body);
    assert_eq!(walk.body["context_id"], group(WALKERS).to_string());

    // Each has its activity.
    let activities: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM activities WHERE verb = 'posted' AND object_id = ANY($1)",
    )
    .bind(vec![event(11), event(12), event(13), event(14)])
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(activities, 4);

    // Nothing was announced.
    let notes: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notes, 0);
    let events: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outbox WHERE event_type LIKE 'events.%' OR event_type LIKE 'content.%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(events, 0);

    // A second run, and a full one, write nothing.
    let before = events_snapshot(&pool).await;
    import(&app, &fixture, false).await;
    unchanged(&events_snapshot(&pool).await, &before, "a second run");
    import(&app, &fixture, true).await;
    unchanged(&events_snapshot(&pool).await, &before, "a full run");
}

fn sorted_answers(answers: &[(i64, &str)]) -> Vec<(i64, String)> {
    let mut answers: Vec<(i64, String)> = answers
        .iter()
        .map(|(who, how)| (member(*who), (*how).to_owned()))
        .collect();
    answers.sort();
    answers
}

/// An answer follows UNA while it is as the importer wrote it: a member
/// UNA lets in arrives, one who left UNA's event goes, on runs of every
/// kind; an answer withdrawn or changed here stays so. Marks on events
/// come as any item's, a follow of an event's profile is counted, and
/// what was posted in an event's context is kept to its author. A full
/// run takes back an event UNA no longer has.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rsvps_follow_una_until_changed_in_una_rs(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "rsvps", None).await;
    for change in [
        "INSERT INTO bx_events_reactions_track (object_id, author_id, reaction, value, date) VALUES (11, 2, 'love', 1, 1751306000)",
        "INSERT INTO bx_events_favorites_track (object_id, author_id, date) VALUES (11, 3, 1751306100)",
        "INSERT INTO bx_events_reports_track (object_id, author_id, type, text, date) VALUES (11, 3, 'spam', '', 1751306200)",
        "INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES (6, 3, 13, 1751306300)",
        "SET SESSION sql_mode = '';
         INSERT INTO bx_posts_posts (id, author, added, changed, published, title, cat, text, allow_view_to, allow_comments, status, status_admin)
         VALUES (50, 2, 1751306400, 1751306400, 1751306400, 'Gloves found', 1, '<p>Whose?</p>', '-13', 1, 'active', 'active')",
    ] {
        source.run(change).await;
    }
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&report, "follow").skipped.get("event_profile"),
        Some(&1)
    );
    assert_eq!(
        counts(&report, "post")
            .notes
            .get("event_context_made_private"),
        Some(&1),
        "{report}"
    );
    assert_eq!(counts(&report, "report").imported, 4, "{report}");
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    // The post in the event's context is Brook's alone: not for a member,
    // nor a guest, though the event is public.
    let gloves = format!("/api/v1/posts/{}", Entity::Post.id(50, 1_751_306_400).get());
    let zed = app.member("zed").await;
    assert_eq!(
        app.get(&gloves, &zed.auth).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.get(&gloves, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(app.get(&gloves, &brook).await.status, StatusCode::OK);
    let cleanup = format!("/api/v1/events/{}", event(11));
    let seen = app.get(&cleanup, &brook).await;
    assert_eq!(seen.body["viewer"]["reaction"], "love", "{}", seen.body);
    assert_eq!(seen.body["stats"]["reactions"], 1);

    // Brook withdraws, and Ada may go after all.
    let withdrawn = app
        .delete(&format!("/api/v1/events/{}/rsvp", event(11)), &brook)
        .await;
    assert_eq!(
        withdrawn.status,
        StatusCode::NO_CONTENT,
        "{}",
        withdrawn.body
    );
    let maybe = app
        .put(
            &format!("/api/v1/events/{}/rsvp", event(11)),
            &ada,
            serde_json::json!({ "status": "maybe" }),
        )
        .await;
    assert_eq!(maybe.status, StatusCode::OK, "{}", maybe.body);
    // In UNA, Cyrus leaves the clean-up and Dana is let into the supper.
    for change in [
        "DELETE FROM bx_events_fans WHERE id IN (5, 6)",
        "UPDATE bx_events_fans SET mutual = 1 WHERE id = 9",
        "INSERT INTO bx_events_fans (id, initiator, content, mutual, added) VALUES (16, 14, 4, 1, 1751312000)",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        balanced(&report);
        assert_eq!(
            attendees(&app, 11, &Auth::None).await,
            sorted_answers(&[(ADA, "maybe")]),
            "full: {full}"
        );
        assert_eq!(
            attendees(&app, 12, &ada).await,
            sorted_answers(&[(BROOK, "going"), (DANA, "going")]),
            "full: {full}"
        );
    }

    // UNA deletes the walk: a full run takes it back.
    source.run("DELETE FROM bx_events_data WHERE id = 14").await;
    import(&app, &source.url(), false).await;
    let walk = format!("/api/v1/events/{}", event(14));
    assert_eq!(app.get(&walk, &Auth::None).await.status, StatusCode::OK);
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "event").removed, 1);
    assert_eq!(
        app.get(&walk, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
}

/// An event someone edited here keeps their edit whatever UNA does to its
/// copy, and one deleted here stays deleted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_event_edited_here_stays_as_edited(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "event_edits", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let cleanup = format!("/api/v1/events/{}", event(11));
    let edited = app
        .patch(
            &cleanup,
            &ada,
            serde_json::json!({ "title": "Beach clean-up" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    let walk = format!("/api/v1/events/{}", event(14));
    assert_eq!(app.delete(&walk, &ada).await.status, StatusCode::NO_CONTENT);
    source
        .run("UPDATE bx_events_data SET event_name = 'Harbour clean-up, again', changed = 1751400000 WHERE id IN (11, 14)")
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        let brought = counts(&report, "event");
        assert_eq!(
            brought.notes.get("changed_in_una_rs"),
            Some(&1),
            "{brought:?}"
        );
        assert_eq!(
            brought.skipped.get("deleted_in_una_rs"),
            Some(&1),
            "{brought:?}"
        );
        assert_eq!(
            app.get(&cleanup, &ada).await.body["title"],
            "Beach clean-up"
        );
        assert_eq!(app.get(&walk, &ada).await.status, StatusCode::NOT_FOUND);
    }
    // UNA narrows the edited one: for members, waiting for a moderator.
    // Its member's title stays; who sees it doesn't stay wider.
    source
        .run("UPDATE bx_events_data SET allow_view_to = '4', status_admin = 'pending', changed = 1751400200 WHERE id = 11")
        .await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&report, "event").notes.get("narrowed_as_in_una"),
        Some(&1),
        "{report}"
    );
    assert_eq!(
        app.get(&cleanup, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    let narrowed = app.get(&cleanup, &ada).await;
    assert_eq!(narrowed.body["title"], "Beach clean-up");
    assert_eq!(narrowed.body["audience"], "members");
    assert_eq!(narrowed.body["moderation"], "pending");
    // UNA widening it again doesn't widen it here: it is its member's.
    source
        .run("UPDATE bx_events_data SET allow_view_to = '3', status_admin = 'active', changed = 1751400300 WHERE id = 11")
        .await;
    import(&app, &source.url(), true).await;
    assert_eq!(app.get(&cleanup, &ada).await.body["audience"], "members");
    // One left as the importer wrote it follows UNA.
    source
        .run("UPDATE bx_events_data SET event_name = 'Supper, moved', changed = 1751400400 WHERE id = 12")
        .await;
    import(&app, &source.url(), false).await;
    assert_eq!(
        app.get(&format!("/api/v1/events/{}", event(12)), &ada)
            .await
            .body["title"],
        "Supper, moved"
    );
}

// ---------------------------------------------------------------------
// Private messages

/// The una-rs ids of the fixture's talks, conversations and messages.
fn talk(legacy: i64) -> String {
    let created = match legacy {
        2 => 1_751_500_000,
        3 => 1_751_510_000,
        5 => 1_751_515_000,
        6 => 1_751_530_000,
        other => panic!("no fixture talk {other}"),
    };
    Entity::Talk.id(legacy, created).to_string()
}

fn convo(legacy: i64) -> String {
    let added = match legacy {
        1 => 1_751_600_000,
        2 => 1_751_610_000,
        4 => 1_751_630_000,
        other => panic!("no fixture conversation {other}"),
    };
    Entity::Convo.id(legacy, added).to_string()
}

fn jot(legacy: i64) -> String {
    let created = match legacy {
        1 => 1_751_500_100,
        2 => 1_751_500_200,
        3 => 1_751_500_300,
        4 => 1_751_500_400,
        5 => 1_751_500_500,
        6 => 1_751_510_000,
        7 => 1_751_510_100,
        8 => 1_751_510_200,
        9 => 1_751_510_050,
        11 => 1_751_515_100,
        other => panic!("no fixture jot {other}"),
    };
    Entity::Jot.id(legacy, created).to_string()
}

/// Gives Cyrus Ada's UNA password and a confirmed address, in a copy, so
/// a test can sign in as him.
async fn cyrus_signs_in(source: &Scratch) {
    source
        .run(
            "UPDATE sys_accounts SET password = '820bdbaf7d2a6dc8b327872b554b5072990fa634', salt = 's4ltAda',
                 email_confirmed = 1 WHERE id = 3",
        )
        .await;
}

/// A member's conversations, by id: the unread count, kind, title and
/// their own side, as the list answers them.
async fn inbox(
    app: &TestApp,
    auth: &Auth,
) -> std::collections::BTreeMap<String, serde_json::Value> {
    let reply = app.get("/api/v1/conversations", auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["id"].as_str().unwrap().to_owned(), c.clone()))
        .collect()
}

/// Each conversation's unread count.
fn unread(inbox: &std::collections::BTreeMap<String, serde_json::Value>) -> Vec<(String, i64)> {
    inbox
        .iter()
        .map(|(id, c)| (id.clone(), c["unread"].as_i64().unwrap()))
        .collect()
}

fn ids_with(pairs: &[(String, i64)]) -> Vec<(String, i64)> {
    let mut pairs = pairs.to_vec();
    pairs.sort();
    pairs
}

/// A conversation's messages as a member reads them, oldest first.
async fn texts(app: &TestApp, auth: &Auth, conversation: &str) -> Vec<(String, String, bool)> {
    let reply = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages"),
            auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let mut found: Vec<(String, String, bool)> = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["id"].as_str().unwrap().to_owned(),
                m["text"].as_str().unwrap().to_owned(),
                m["deleted"].as_bool().unwrap(),
            )
        })
        .collect();
    found.reverse();
    found
}

/// The change stream of a member since `cursor`: the conversations that
/// changed and the unread badge.
async fn stream(app: &TestApp, auth: &Auth, cursor: Option<&str>) -> serde_json::Value {
    let body = match cursor {
        Some(cursor) => serde_json::json!({ "cursor": cursor }),
        None => serde_json::json!({}),
    };
    let reply = app.post("/api/v1/sync", auth, body).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

fn conversations_in(answer: &serde_json::Value) -> Vec<(String, bool)> {
    let mut found: Vec<(String, bool)> = answer["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "conversation")
        .map(|c| (c["id"].as_str().unwrap().to_owned(), c["gone"] == true))
        .collect();
    found.sort();
    found
}

/// Conversations, members, messages and what the importer remembers of
/// them, with the row versions: unchanged when a run wrote nothing.
async fn messages_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', id, kind, title, last_message_id, last_message_at, updated_at, xmin::text), ';' ORDER BY id) FROM conversations),
            (SELECT string_agg(concat_ws(',', conversation_id, profile_id, role, muted, starred, hidden_at, left_at,
                                         last_read_message_id, last_other_message_id, last_message_at, xact::text, xmin::text), ';'
                               ORDER BY conversation_id, profile_id) FROM conversation_members),
            (SELECT string_agg(concat_ws(',', id, conversation_id, author_id, body_html, reply_to_id, edited_at, deleted_at, xmin::text), ';' ORDER BY id) FROM messages),
            (SELECT string_agg(concat_ws(',', message_id, media_id, position, xmin::text), ';' ORDER BY message_id, media_id) FROM message_media),
            (SELECT string_agg(concat_ws(',', entity, legacy_id, id, written, xmin::text), ';' ORDER BY entity, legacy_id)
             FROM import_ids WHERE entity IN ('talk', 'jot', 'convo', 'convo_message')
                OR (entity = 'upload' AND written->>'storage' IN ('bx_messenger_files', 'bx_convos_files'))))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// What an import may have announced: notifications and their
/// deliveries, pushes, emails and the events messages and events send.
async fn announced(app: &TestApp, pool: &PgPool) -> (i64, usize) {
    let rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM notifications) + (SELECT count(*) FROM notification_deliveries)
              + (SELECT count(*) FROM push_deliveries)
              + (SELECT count(*) FROM outbox WHERE event_type LIKE 'messages.%' OR event_type LIKE 'events.%')",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    (rows, app.emails().await.len())
}

/// Talks and conversations arrive for exactly their members, each with
/// the unread count UNA showed them, their mutes and stars, replies,
/// edits, deletions and files, and nothing else: not for someone who
/// isn't a member, through the API or the change stream, and nothing is
/// sent to anyone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn conversations_arrive_for_their_members(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "conversations", None).await;
    cyrus_signs_in(&source).await;
    let app = app(&pool).await;
    let zed = app.member("zed").await;
    // What signing up sent zed.
    let (_, welcomed) = announced(&app, &pool).await;
    let start = stream(&app, &zed.auth, None).await;
    let report = import(&app, &source.url(), false).await;
    balanced_messages(&report);
    assert_eq!(
        skipped(counts(&report, "talk")),
        [("other_talk", 1), ("public_talk", 1)]
    );
    assert_eq!(
        skipped(counts(&report, "jot")),
        [
            ("call", 1),
            ("no_author", 1),
            ("no_content", 1),
            ("no_conversation", 1)
        ]
    );
    assert_eq!(skipped(counts(&report, "convo")), [("draft", 1)]);
    assert_eq!(
        skipped(counts(&report, "convo_message")),
        [("held_in_una", 1), ("no_conversation", 1)]
    );
    // Brook's thumb on Ada's first message comes; there is nothing else.
    assert_eq!(counts(&report, "message_reaction").imported, 1);
    assert!(!report.not_imported.contains_key("message_reaction_votes"));
    // Brook's save of Ada's crew meeting.
    assert_eq!(counts(&report, "saved_message").imported, 1);
    assert!(!report.not_imported.contains_key("saved_messages"));

    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let cyrus = sign_in(&app, "cyrus@example.test", "correct horse").await;

    // Each member's list, with what UNA counted unread: Ada hadn't read
    // from Cyrus's reply on in the crew's talk, nor opened Brook's
    // conversation; Brook not Ada's last in theirs, nor the crew's from
    // Ada's first, and not Ada's reply to his conversation.
    let mine = inbox(&app, &ada).await;
    assert_eq!(
        unread(&mine),
        ids_with(&[
            (talk(2), 0),
            (talk(3), 2),
            (talk(5), 0),
            (talk(6), 0),
            (convo(1), 2),
            (convo(2), 0),
            (convo(4), 0),
        ])
    );
    // The Walkers' talk is the group's, with no owner.
    assert_eq!(
        mine[&talk(6)]["context"],
        serde_json::json!({ "kind": "group", "id": group(WALKERS).to_string() })
    );
    assert_eq!(mine[&talk(6)]["viewer"]["role"], "member");
    assert_eq!(mine[&talk(2)]["kind"], "direct");
    assert_eq!(mine[&talk(3)]["kind"], "group");
    assert_eq!(mine[&talk(3)]["title"], "Pier crew");
    assert_eq!(mine[&talk(3)]["viewer"]["role"], "owner");
    assert_eq!(mine[&talk(3)]["viewer"]["starred"], true);
    // A thread is a group of its own; Dana, who deleted Ada's
    // conversation, isn't in it.
    assert_eq!(mine[&talk(5)]["kind"], "group");
    assert_eq!(mine[&convo(4)]["member_count"], 1);
    assert_eq!(mine[&convo(2)]["kind"], "direct");
    let his = inbox(&app, &brook).await;
    assert_eq!(
        unread(&his),
        ids_with(&[(talk(2), 1), (talk(3), 3), (convo(1), 1)])
    );
    assert_eq!(his[&talk(2)]["viewer"]["muted"], true);
    // Cyrus has Brook's conversation in the trash: hidden, as UNA's count
    // of unread leaves it out.
    assert_eq!(
        unread(&inbox(&app, &cyrus).await),
        ids_with(&[(talk(3), 0), (talk(5), 0), (talk(6), 0), (convo(2), 0)])
    );
    assert_eq!(badge(&app, &ada).await, 2);
    assert_eq!(badge(&app, &brook).await, 3);
    assert_eq!(badge(&app, &cyrus).await, 0);

    // The messages: a reply, a deletion that keeps no text, an edit.
    let two = app
        .get(&format!("/api/v1/conversations/{}/messages", talk(2)), &ada)
        .await;
    let items = two.body["items"].as_array().unwrap();
    assert_eq!(items.len(), 5, "{}", two.body);
    let by_id = |id: String| {
        items
            .iter()
            .find(|m| m["id"] == id.as_str())
            .unwrap_or_else(|| panic!("no message {id}"))
            .clone()
    };
    let reply = by_id(jot(2));
    assert_eq!(reply["body_html"], "Yes, at <b>nine</b>.<br>I'll be early.");
    assert_eq!(reply["reply_to"]["id"], jot(1).as_str());
    assert_eq!(
        by_id(jot(1))["reactions"],
        serde_json::json!([{ "emoji": "👍", "count": 1, "mine": false }])
    );
    let gone = by_id(jot(4));
    assert_eq!(
        (gone["deleted"].as_bool(), gone["text"].as_str()),
        (Some(true), Some(""))
    );
    assert!(by_id(jot(5))["edited_at"].is_string());
    if std::env::var_os("UNA_IMPORT_FILES").is_some() {
        let crew = app
            .get(&format!("/api/v1/conversations/{}/messages", talk(3)), &ada)
            .await;
        let first = crew.body["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == jot(6).as_str())
            .unwrap()
            .clone();
        assert_eq!(names(&first["media"]), ["rope.png"]);
        let map = app
            .get(
                &format!("/api/v1/conversations/{}/messages", convo(2)),
                &cyrus,
            )
            .await;
        assert_eq!(names(&map.body["items"][0]["media"]), ["sunday-map.png"]);
        // Fetched by its uploader alone, and with the messages.
        let media = first["media"][0]["id"].as_str().unwrap();
        assert_eq!(
            app.get(&format!("/api/v1/media/{media}"), &brook)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
    }
    // Eli wrote in the crew's talk before he left it: his message is
    // there, and he isn't a member.
    assert!(
        texts(&app, &ada, &talk(3))
            .await
            .iter()
            .any(|m| m.1 == "Count me out after this one")
    );
    let eli: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversation_members WHERE profile_id = $1")
            .bind(member(ELI))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(eli, 0);

    // Someone else gets nothing, from the API or the change stream.
    assert!(inbox(&app, &zed.auth).await.is_empty());
    for id in [talk(2), talk(3), convo(1)] {
        for path in [
            format!("/api/v1/conversations/{id}"),
            format!("/api/v1/conversations/{id}/messages"),
        ] {
            assert_eq!(
                app.get(&path, &zed.auth).await.status,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }
    let after = stream(&app, &zed.auth, start["cursor"].as_str()).await;
    assert!(conversations_in(&after).is_empty(), "{after}");
    assert_eq!(after["badges"]["messages"], 0);
    // A member's stream has theirs, and nothing of anyone else's.
    let theirs = stream(&app, &cyrus, None).await;
    let cursor = theirs["cursor"].as_str().unwrap().to_owned();
    source
        .run("INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES (20, 2, 'Just us two', 1751700000, 1)")
        .await;
    import(&app, &source.url(), false).await;
    let later = stream(&app, &cyrus, Some(&cursor)).await;
    assert!(conversations_in(&later).is_empty(), "{later}");
    assert_eq!(
        badge(&app, &brook).await,
        3,
        "his talk with Ada already had one"
    );

    // Nothing was sent, and nothing is waiting to be.
    assert_eq!(announced(&app, &pool).await, (0, welcomed));
}

/// How many of a member's conversations have unread messages.
async fn badge(app: &TestApp, auth: &Auth) -> i64 {
    let reply = app.get("/api/v1/me/messages/unread-count", auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["unread"].as_i64().unwrap()
}

/// The rows a run read of messages were brought or left out for a reason.
#[track_caller]
fn balanced_messages(report: &Report) {
    balanced_messages_of(report, &["talk", "jot", "convo", "convo_message"]);
}

#[track_caller]
fn balanced_messages_of(report: &Report, kinds: &[&str]) {
    for kind in kinds {
        let c = counts(report, kind);
        assert_eq!(
            c.imported + c.skipped.values().sum::<u64>(),
            c.read,
            "{kind}: {c:?}"
        );
    }
}

/// The reactions on a message as `auth` sees them.
async fn reactions_on(
    app: &TestApp,
    auth: &Auth,
    conversation: &str,
    message: &str,
) -> serde_json::Value {
    let reply = app
        .get(
            &format!("/api/v1/conversations/{conversation}/messages"),
            auth,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == message)
        .map(|m| m["reactions"].clone())
        .unwrap_or_else(|| panic!("no message {message}: {}", reply.body))
}

/// The messenger's reactions come where the site offers the emoji, on the
/// messages they were on, quietly; others are counted. A run again adds
/// nothing, a full run takes back what UNA took back, and a reaction taken
/// back here stays taken back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn message_reactions_come_where_the_site_offers_them(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "message_reactions", None).await;
    // Beside Brook's thumb (1) on Ada's first jot: Ada's heart without its
    // variation selector, a unicorn the site doesn't offer, a thumb on the
    // jot Brook deleted, one on a page's talk, and one by Ghost, who isn't
    // brought.
    source
        .run(
            "INSERT INTO bx_messenger_jot_reactions (id, jot_id, native, emoji_id, user_id, added) VALUES
               (2, 1, '❤', 'heart', 1, 1751500160),
               (3, 1, '🦄', 'unicorn_face', 1, 1751500170),
               (4, 4, '👍', '+1', 1, 1751500480),
               (5, 10, '👍', '+1', 2, 1751520200),
               (6, 3, '👍', '+1', 6, 1751500350)",
        )
        .await;
    let app = app(&pool).await;
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool)
        .await
        .unwrap();
    listener.listen("una_realtime").await.unwrap();
    let report = import(&app, &source.url(), false).await;
    let c = counts(&report, "message_reaction");
    assert_eq!((c.read, c.imported), (6, 2), "{c:?}");
    assert_eq!(
        skipped(c),
        [
            ("message_deleted", 1),
            ("no_message", 1),
            ("no_profile", 1),
            ("reaction_not_allowed", 1)
        ]
    );
    assert_eq!((c.source_total, c.imported_total), (6, 2));
    // Nobody was told.
    while let Ok(Ok(sent)) =
        tokio::time::timeout(std::time::Duration::from_millis(300), listener.recv()).await
    {
        assert!(
            !sent.payload().contains("messages.reacted"),
            "{}",
            sent.payload()
        );
    }

    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let expected = serde_json::json!([
        { "emoji": "👍", "count": 1, "mine": true },
        { "emoji": "❤️", "count": 1, "mine": false },
    ]);
    assert_eq!(
        reactions_on(&app, &brook, &talk(2), &jot(1)).await,
        expected
    );
    let at: Vec<i64> = sqlx::query_scalar(
        "SELECT extract(epoch FROM created_at)::bigint FROM message_reactions ORDER BY created_at",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(at, [1_751_500_150, 1_751_500_160]);

    // Again, and in full: nothing changes.
    let again = import(&app, &source.url(), false).await;
    assert_eq!(counts(&again, "message_reaction").read, 0);
    let full = import(&app, &source.url(), true).await;
    let c = counts(&full, "message_reaction");
    assert_eq!((c.read, c.imported, c.removed), (6, 2, 0), "{c:?}");
    assert_eq!(
        reactions_on(&app, &brook, &talk(2), &jot(1)).await,
        expected
    );

    // Brook takes his back here; UNA loses Ada's heart; UNA's later
    // reaction comes on the next run.
    let thumb = format!("/api/v1/messages/{}/reactions/%F0%9F%91%8D", jot(1));
    assert_eq!(
        app.delete(&thumb, &brook).await.status,
        StatusCode::NO_CONTENT
    );
    source
        .run("DELETE FROM bx_messenger_jot_reactions WHERE id = 2")
        .await;
    source
        .run(
            "INSERT INTO bx_messenger_jot_reactions (id, jot_id, native, emoji_id, user_id, added) VALUES
               (7, 3, '😂', 'joy', 2, 1751500390)",
        )
        .await;
    let next = import(&app, &source.url(), false).await;
    assert_eq!(counts(&next, "message_reaction").imported, 1);
    assert_eq!(
        reactions_on(&app, &ada, &talk(2), &jot(3)).await,
        serde_json::json!([{ "emoji": "😂", "count": 1, "mine": false }])
    );
    let full = import(&app, &source.url(), true).await;
    let c = counts(&full, "message_reaction");
    assert_eq!(c.removed, 1, "{c:?}");
    assert_eq!(c.notes.get("changed_in_una_rs"), Some(&1), "{c:?}");
    assert_eq!(
        reactions_on(&app, &ada, &talk(2), &jot(1)).await,
        serde_json::json!([])
    );

    // A message UNA deletes takes its reactions, and the importer forgets
    // them: counted as on a deleted message, not as taken back here.
    source
        .run("UPDATE bx_messenger_jots SET trash = 1, last_edit = 1751600000 WHERE id = 3")
        .await;
    let full = import(&app, &source.url(), true).await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM message_reactions")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let c = counts(&full, "message_reaction");
    assert_eq!(c.imported, 1, "{c:?}");
    assert_eq!(c.notes.get("changed_in_una_rs"), Some(&1), "{c:?}");
    assert!(
        skipped(c).contains(&("message_deleted", 2)),
        "{:?}",
        skipped(c)
    );
    assert_eq!(c.imported_total, 1, "{c:?}");
}

/// A jot's mentions (UNA's editor's `bx-mention` links) are its message's:
/// of current members other than its author, quietly; others are counted.
/// An edit UNA makes writes them again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn mentions_in_jots_arrive(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "message_mentions", None).await;
    // Ada's jot in her "Pier crew" (Brook and Cyrus) mentions Brook, Dana,
    // who isn't in it, herself, and Ghost, who isn't brought.
    let mention = |id: i64, name: &str| {
        format!(
            r#"<a class="bx-mention" href="https://una.test/u/{id}" data-denotation-char="@" data-value="{name}" data-id="{id}">@{name}</a>"#
        )
    };
    let text = format!(
        "<p>Crew meeting on Friday, {} {} {} {}</p>",
        mention(BROOK, "Brook"),
        mention(DANA, "Dana"),
        mention(ADA, "Ada"),
        mention(6, "Ghost")
    );
    source
        .run(&format!(
            "UPDATE bx_messenger_jots SET message = '{text}' WHERE id = 6"
        ))
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let c = counts(&report, "message_mention");
    assert_eq!((c.read, c.imported), (4, 1), "{c:?}");
    assert_eq!(
        skipped(c),
        [("author", 1), ("no_profile", 1), ("not_a_member", 1)]
    );
    assert_eq!(c.imported_total, 1, "{c:?}");
    let mentioned = || async {
        sqlx::query_as::<_, (i64, String)>(
            "SELECT profile_id, text FROM message_mentions WHERE message_id = $1 ORDER BY profile_id",
        )
        .bind(jot(6).parse::<i64>().unwrap())
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(mentioned().await, [(member(BROOK), "Brook".to_owned())]);
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let page = app
        .get(&format!("/api/v1/messages/{}", jot(6)), &brook)
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(
        page.body["mentions"],
        serde_json::json!([{ "profile_id": member(BROOK).to_string(), "text": "Brook" }])
    );
    // Its words say who, as one written here does; UNA's links are gone.
    assert_eq!(
        page.body["body_html"],
        "<p>Crew meeting on Friday, @Brook @Dana @Ada @Ghost</p>"
    );
    // Quietly: nobody is notified.
    let told: i64 = sqlx::query_scalar("SELECT count(*) FROM notifications")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(told, 0);

    // UNA's edit mentions Cyrus instead.
    let text = format!(
        "<p>Crew meeting on Saturday, {}</p>",
        mention(CYRUS, "Cyrus")
    );
    source
        .run(&format!(
            "UPDATE bx_messenger_jots SET message = '{text}', last_edit = 1751600000 WHERE id = 6"
        ))
        .await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(mentioned().await, [(member(CYRUS), "Cyrus".to_owned())]);
    // Only the jot written again counts its mentions.
    let c = counts(&report, "message_mention");
    assert_eq!((c.read, c.imported), (1, 1), "{c:?}");

    // Deleted in UNA: its mentions go.
    source
        .run("UPDATE bx_messenger_jots SET trash = 1, last_edit = 1751700000 WHERE id = 6")
        .await;
    let report = import(&app, &source.url(), true).await;
    assert!(mentioned().await.is_empty());
    assert!(
        report
            .entities
            .get("message_mention")
            .is_none_or(|c| c.read == 0),
        "{report}"
    );
}

/// UNA's talks of groups and events (lots of type 4 and 5, their URL the
/// item's page) are the group's or the event's talk here, of its fans and
/// its author, with no owner; one of a space, or of a group the importer
/// didn't bring, is counted, and a second of the same group too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn talks_of_groups_and_events_arrive(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "context_talks", None).await;
    source
        .run(
            "INSERT INTO bx_messenger_lots (id, title, url, type, created, updated, author, participants, class, parent_jot, hash) VALUES
               (7, 'Supper', 'i=view-event-profile&id=11', 5, 1751540000, 1751540000, 1, '', 'custom', 0, 'gggggggggg'),
               (8, 'Space', 'i=view-space-profile&id=1', 4, 1751541000, 1751541000, 1, '', 'custom', 0, 'hhhhhhhhhh'),
               (9, 'Lost', 'i=view-group-profile&id=99', 4, 1751542000, 1751542000, 1, '', 'custom', 0, 'iiiiiiiiii'),
               (10, 'Walkers again', 'i=view-group-profile&id=1', 4, 1751543000, 1751543000, 1, '', 'custom', 0, 'jjjjjjjjjj')",
        )
        .await;
    source
        .run(
            "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id, attachment_type, attachment, last_edit, edit_by, trash, vc, reply) VALUES
               (20, 6, 'Walk on Sunday?', 1751530100, 3, '', '', 0, 0, 0, 0, 0),
               (21, 7, 'I bring soup', 1751540100, 2, '', '', 0, 0, 0, 0, 0)",
        )
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        skipped(counts(&report, "talk")),
        [
            ("context_not_imported", 1),
            ("context_talk", 1),
            ("context_talk_taken", 1),
            ("other_talk", 1),
            ("public_talk", 1)
        ]
    );
    let walkers = talk(6).parse::<i64>().unwrap();
    let supper = Entity::Talk.id(7, 1_751_540_000).get();
    let row = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (Option<i64>, Option<i64>, String)>(
                "SELECT group_id, event_id, kind::text FROM conversations WHERE id = $1",
            )
            .bind(id)
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        row(walkers).await,
        (Some(group(WALKERS)), None, "group".to_owned())
    );
    assert_eq!(
        row(supper).await,
        (None, Some(event(11)), "group".to_owned())
    );
    let members = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_as::<_, (i64, String)>(
                "SELECT profile_id, role::text FROM conversation_members
                 WHERE conversation_id = $1 AND left_at IS NULL ORDER BY profile_id",
            )
            .bind(id)
            .fetch_all(&pool)
            .await
            .unwrap()
        }
    };
    let mut want = [member(ADA), member(CYRUS)];
    want.sort_unstable();
    assert_eq!(
        members(walkers).await,
        want.iter()
            .map(|p| (*p, "member".to_owned()))
            .collect::<Vec<_>>()
    );
    let mut want = [member(ADA), member(BROOK), member(CYRUS)];
    want.sort_unstable();
    assert_eq!(
        members(supper).await,
        want.iter()
            .map(|p| (*p, "member".to_owned()))
            .collect::<Vec<_>>()
    );
    // Their messages, read as the members read them here.
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let page = app
        .get(&format!("/api/v1/conversations/{supper}/messages"), &brook)
        .await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert_eq!(page.body["items"][0]["text"], "I bring soup");
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let page = app
        .get(&format!("/api/v1/conversations/{walkers}/messages"), &ada)
        .await;
    assert_eq!(page.body["items"][0]["text"], "Walk on Sunday?");
    // Brook isn't one of the Walkers.
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{walkers}"), &brook)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Again: nothing changes.
    let again = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&again, "talk").imported,
        counts(&report, "talk").imported
    );
    assert_eq!(members(supper).await.len(), 3);
}

/// A talk has at most `messages.max_talk_members` members here: UNA's talk
/// of a group or event with more isn't brought, with its messages, and
/// one brought before takes no one more while it's full.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_talk_of_more_than_a_talk_may_have_isnt_brought(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "context_talks_too_large", None).await;
    source
        .run(
            "INSERT INTO bx_messenger_lots (id, title, url, type, created, updated, author, participants, class, parent_jot, hash) VALUES
               (7, 'Supper', 'i=view-event-profile&id=11', 5, 1751540000, 1751540000, 1, '', 'custom', 0, 'gggggggggg')",
        )
        .await;
    source
        .run(
            "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id, attachment_type, attachment, last_edit, edit_by, trash, vc, reply) VALUES
               (20, 6, 'Walk on Sunday?', 1751530100, 3, '', '', 0, 0, 0, 0, 0),
               (21, 7, 'I bring soup', 1751540100, 2, '', '', 0, 0, 0, 0, 0)",
        )
        .await;
    let app = app(&pool).await;
    let at_most = |n: u32| {
        let app = &app;
        async move {
            app.state()
                .settings()
                .update(
                    app.state().db(),
                    una_messages::MessagesSettings {
                        max_talk_members: n,
                        ..una_messages::MessagesSettings::default()
                    },
                )
                .await
                .unwrap();
            app.sync().await;
        }
    };
    at_most(2).await;
    // The Walkers are Ada and Cyrus; Supper's are Ada, Brook and Cyrus.
    let report = import(&app, &source.url(), false).await;
    let talks = counts(&report, "talk");
    assert!(
        skipped(talks).contains(&("context_talk_too_large", 1)),
        "{talks:?}"
    );
    // Supper's, and the front page's of the fixture.
    let jots = counts(&report, "jot");
    assert!(skipped(jots).contains(&("no_conversation", 2)), "{jots:?}");
    let supper = Entity::Talk.id(7, 1_751_540_000).get();
    let walkers = talk(6).parse::<i64>().unwrap();
    let held = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT profile_id FROM conversation_members
                 WHERE conversation_id = $1 AND left_at IS NULL ORDER BY profile_id",
            )
            .bind(id)
            .fetch_all(&pool)
            .await
            .unwrap()
        }
    };
    let none: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversations WHERE id = $1 OR event_id = $2")
            .bind(supper)
            .bind(event(11))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(none, 0);
    assert_eq!(held(walkers).await.len(), 2);

    // Brook joins the Walkers in UNA: their talk is full here.
    source
        .run(
            "INSERT INTO bx_groups_fans (id, initiator, content, mutual, added) VALUES
               (12, 2, 8, 1, 1751600000), (13, 8, 2, 1, 1751600000)",
        )
        .await;
    let report = import(&app, &source.url(), false).await;
    let talks = counts(&report, "talk");
    assert!(notes(talks).contains(&("talk_full", 1)), "{talks:?}");
    assert!(!held(walkers).await.contains(&member(BROOK)));

    // With room for three, both are as UNA has them.
    at_most(3).await;
    import(&app, &source.url(), false).await;
    let mut want = vec![member(ADA), member(BROOK), member(CYRUS)];
    want.sort_unstable();
    assert_eq!(held(walkers).await, want);
    assert_eq!(held(supper).await, want);
}

/// UNA gives a reaction taken off and put back a new id: the reaction
/// brought for the old one is the new one's, with its date, and a full run
/// keeps it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reaction_put_back_in_una_stays(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "message_reaction_back", None).await;
    let app = app(&pool).await;
    let first = import(&app, &source.url(), false).await;
    assert_eq!(counts(&first, "message_reaction").imported, 1);
    // Brook takes his thumb off jot 1 and puts it back.
    source
        .run("DELETE FROM bx_messenger_jot_reactions WHERE id = 1")
        .await;
    source
        .run(
            "INSERT INTO bx_messenger_jot_reactions (id, jot_id, native, emoji_id, user_id, added) VALUES
               (9, 1, '👍', '+1', 2, 1751500900)",
        )
        .await;
    let next = import(&app, &source.url(), false).await;
    let c = counts(&next, "message_reaction");
    assert_eq!((c.read, c.imported), (1, 1), "{c:?}");
    assert!(skipped(c).is_empty(), "{:?}", skipped(c));
    for _ in 0..2 {
        let full = import(&app, &source.url(), true).await;
        let c = counts(&full, "message_reaction");
        assert_eq!((c.imported, c.removed), (1, 0), "{c:?}");
        assert_eq!((c.source_total, c.imported_total), (1, 1), "{c:?}");
    }
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    assert_eq!(
        reactions_on(&app, &brook, &talk(2), &jot(1)).await,
        serde_json::json!([{ "emoji": "👍", "count": 1, "mine": true }])
    );
    let at: Vec<i64> =
        sqlx::query_scalar("SELECT extract(epoch FROM created_at)::bigint FROM message_reactions")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(at, [1_751_500_900]);
    // UNA taking it off again takes it back here.
    source
        .run("DELETE FROM bx_messenger_jot_reactions WHERE id = 9")
        .await;
    let full = import(&app, &source.url(), true).await;
    assert_eq!(counts(&full, "message_reaction").removed, 1);
    assert_eq!(
        reactions_on(&app, &brook, &talk(2), &jot(1)).await,
        serde_json::json!([])
    );
}

/// The texts of the messages `auth` saved, the latest saved first.
async fn saved_texts(app: &TestApp, auth: &Auth) -> Vec<String> {
    let reply = app.get("/api/v1/me/saved-messages", auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["text"].as_str().unwrap().to_owned())
        .collect()
}

/// UNA's saved jots come as saves of the members who made them, dated as
/// their messages, where the member is in the conversation here; a full
/// run takes back what UNA took back, and a save changed here stays as it
/// was left.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn saved_jots_come_as_saved_messages(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "saved_jots", None).await;
    // Beside Brook's save of Ada's crew meeting (6): Brook's of Ada's
    // coffee, Ada's of her own crew meeting, one of the jot Brook deleted,
    // one in a page's talk, one by Ghost, who isn't brought, and Cyrus's of
    // a talk he isn't in.
    source
        .run(
            "INSERT INTO bx_messenger_saved_jots (jot_id, profile_id) VALUES
               (1, 2), (6, 1), (4, 2), (10, 2), (6, 6), (1, 3)",
        )
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let c = counts(&report, "saved_message");
    assert_eq!((c.read, c.imported), (7, 3), "{c:?}");
    assert_eq!(
        skipped(c),
        [
            ("message_deleted", 1),
            ("no_message", 1),
            ("no_profile", 1),
            ("not_a_member", 1)
        ]
    );
    assert_eq!((c.source_total, c.imported_total), (7, 3));
    assert!(!report.not_imported.contains_key("saved_messages"));
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    assert_eq!(
        saved_texts(&app, &brook).await,
        ["Crew meeting on Friday", "Coffee at the pier?"]
    );
    assert_eq!(saved_texts(&app, &ada).await, ["Crew meeting on Friday"]);
    let at: Vec<i64> = sqlx::query_scalar(
        "SELECT extract(epoch FROM saved_at)::bigint FROM message_saves ORDER BY saved_at, profile_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(at, [1_751_500_100, 1_751_510_000, 1_751_510_000]);

    // Again, and in full: nothing changes.
    for full in [false, true] {
        let again = import(&app, &source.url(), full).await;
        let c = counts(&again, "saved_message");
        assert_eq!((c.read, c.imported, c.removed), (7, 3, 0), "{c:?}");
    }
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM message_saves")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 3);

    // Brook takes the crew meeting back here; UNA loses his coffee and
    // Ada's save.
    let path = format!("/api/v1/messages/{}/save", jot(6));
    assert_eq!(
        app.delete(&path, &brook).await.status,
        StatusCode::NO_CONTENT
    );
    source
        .run("DELETE FROM bx_messenger_saved_jots WHERE (jot_id, profile_id) IN ((1, 2), (6, 1))")
        .await;
    let next = import(&app, &source.url(), false).await;
    assert_eq!(counts(&next, "saved_message").removed, 0);
    let full = import(&app, &source.url(), true).await;
    let c = counts(&full, "saved_message");
    assert_eq!(c.removed, 2, "{c:?}");
    assert_eq!(c.notes.get("changed_in_una_rs"), Some(&1), "{c:?}");
    assert!(saved_texts(&app, &brook).await.is_empty());
    assert!(saved_texts(&app, &ada).await.is_empty());

    // Saved again here, it is Brook's: UNA losing it takes nothing back.
    assert_eq!(
        app.put(&path, &brook, serde_json::json!({})).await.status,
        StatusCode::NO_CONTENT
    );
    import(&app, &source.url(), true).await;
    source
        .run("DELETE FROM bx_messenger_saved_jots WHERE jot_id = 6 AND profile_id = 2")
        .await;
    let full = import(&app, &source.url(), true).await;
    assert_eq!(counts(&full, "saved_message").removed, 0);
    assert_eq!(saved_texts(&app, &brook).await, ["Crew meeting on Friday"]);

    // A message UNA deletes takes its saves.
    source
        .run("INSERT INTO bx_messenger_saved_jots (jot_id, profile_id) VALUES (3, 2)")
        .await;
    import(&app, &source.url(), false).await;
    assert_eq!(saved_texts(&app, &brook).await.len(), 2);
    source
        .run("UPDATE bx_messenger_jots SET trash = 1, last_edit = 1751600000 WHERE id = 3")
        .await;
    let full = import(&app, &source.url(), true).await;
    assert_eq!(saved_texts(&app, &brook).await, ["Crew meeting on Friday"]);
    let c = counts(&full, "saved_message");
    assert!(
        skipped(c).contains(&("message_deleted", 2)),
        "{:?}",
        skipped(c)
    );
}

/// A member UNA took out of a talk, or who deleted a conversation there,
/// loses it on the next run of any kind, its history with it, and its
/// change stream says it is gone; UNA letting them back in brings it
/// back. One who left here stays out whatever UNA says.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_left_or_deleted_gets_nothing(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "left", None).await;
    cyrus_signs_in(&source).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let cyrus = sign_in(&app, "cyrus@example.test", "correct horse").await;
    let cursor = stream(&app, &brook, None).await["cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    // In UNA Brook is taken out of the crew's talk, and deletes his
    // conversation with Ada and Cyrus for good.
    for change in [
        "UPDATE bx_messenger_lots SET participants = '3' WHERE id = 3",
        "DELETE FROM bx_convos_conv2folder WHERE conv_id = 1 AND collaborator = 2",
    ] {
        source.run(change).await;
    }
    // And Cyrus leaves the thread here.
    assert_eq!(
        app.delete(&format!("/api/v1/conversations/{}", talk(5)), &cyrus)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let report = import(&app, &source.url(), false).await;
    balanced_messages(&report);
    for id in [talk(3), convo(1)] {
        for path in [
            format!("/api/v1/conversations/{id}"),
            format!("/api/v1/conversations/{id}/messages"),
        ] {
            assert_eq!(
                app.get(&path, &brook).await.status,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
    }
    assert_eq!(
        inbox(&app, &brook)
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>(),
        [talk(2)]
    );
    let gone = stream(&app, &brook, Some(&cursor)).await;
    let mut tombstones = vec![(talk(3), true), (convo(1), true)];
    tombstones.sort();
    assert_eq!(conversations_in(&gone), tombstones, "{gone}");
    // Those who stay see one fewer member.
    assert_eq!(inbox(&app, &ada).await[&talk(3)]["member_count"], 2);

    // Full runs too; and Cyrus stays out of the thread UNA still has him in.
    import(&app, &source.url(), true).await;
    assert_eq!(
        app.get(&format!("/api/v1/conversations/{}", talk(3)), &brook)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(!inbox(&app, &cyrus).await.contains_key(&talk(5)));

    // UNA lets Brook back in: the importer took him out, so he comes back.
    source
        .run("UPDATE bx_messenger_lots SET participants = '2,3' WHERE id = 3")
        .await;
    import(&app, &source.url(), false).await;
    assert!(inbox(&app, &brook).await.contains_key(&talk(3)));
    assert!(!inbox(&app, &cyrus).await.contains_key(&talk(5)));
}

/// What a member changed here holds through runs of every kind: an edit,
/// a deletion, an unmute, a read to the end; what they left as it was
/// follows UNA, a star UNA gave.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_members_changes_hold(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "member_changes", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let edited = app
        .patch(
            &format!("/api/v1/messages/{}", jot(3)),
            &ada,
            serde_json::json!({ "text": "See you at ten" }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    assert_eq!(
        app.delete(&format!("/api/v1/messages/{}", jot(2)), &brook)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let unmuted = app
        .patch(
            &format!("/api/v1/conversations/{}", talk(2)),
            &brook,
            serde_json::json!({ "muted": false }),
        )
        .await;
    assert_eq!(unmuted.status, StatusCode::OK, "{}", unmuted.body);
    let read = app
        .post(
            &format!("/api/v1/conversations/{}/read", talk(3)),
            &ada,
            serde_json::json!({ "message_id": jot(8) }),
        )
        .await;
    assert_eq!(read.status, StatusCode::NO_CONTENT, "{}", read.body);
    // UNA edits both messages, still has Brook's talk muted and Ada's
    // crew unread, and Ada stars her talk with Brook.
    for change in [
        "UPDATE bx_messenger_jots SET message = 'See you at eight', last_edit = 1751700000 WHERE id = 3",
        "UPDATE bx_messenger_jots SET message = 'Yes, at nine sharp', last_edit = 1751700100 WHERE id = 2",
        "INSERT INTO bx_messenger_users_info (lot_id, user_id, params, star) VALUES (2, 1, '', 1)",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        balanced_messages(&report);
        let two = texts(&app, &ada, &talk(2)).await;
        let of = |id: String| two.iter().find(|m| m.0 == id).unwrap().clone();
        assert_eq!(of(jot(3)).1, "See you at ten", "full: {full}");
        assert_eq!(
            (of(jot(2)).1.as_str(), of(jot(2)).2),
            ("", true),
            "full: {full}"
        );
        let his = inbox(&app, &brook).await;
        assert_eq!(his[&talk(2)]["viewer"]["muted"], false, "full: {full}");
        let mine = inbox(&app, &ada).await;
        assert_eq!(mine[&talk(3)]["unread"], 0, "full: {full}");
        assert_eq!(mine[&talk(2)]["viewer"]["starred"], true, "full: {full}");
    }
}

/// A second run writes nothing, and nor does a full one: no row of a
/// conversation, member, message, file or record is touched.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn conversations_import_again_unchanged(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &fixture, false).await;
    let before = messages_snapshot(&pool).await;
    for full in [false, true] {
        let report = import(&app, &fixture, full).await;
        balanced_messages(&report);
        unchanged(
            &messages_snapshot(&pool).await,
            &before,
            if full { "a full run" } else { "a second run" },
        );
    }
}

/// Every run takes back a talk UNA removed whole; a full run also the
/// messages and replies it removed from what it still has, and follows its
/// edits and deletions, which a run that reads only what is new doesn't. A
/// talk someone wrote in here stays, with what was written here alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_full_run_takes_back_what_una_removed(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "messages_removed", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let sent = app
        .post(
            &format!("/api/v1/conversations/{}/messages", talk(2)),
            &ada,
            serde_json::json!({ "text": "Written here" }),
        )
        .await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    for change in [
        "DELETE FROM bx_messenger_jots WHERE id = 8",
        "DELETE FROM bx_messenger_lots WHERE id = 5",
        "DELETE FROM bx_messenger_jots WHERE id = 11",
        "DELETE FROM bx_convos_cmts WHERE cmt_id = 2",
        "UPDATE bx_messenger_jots SET message = 'Coffee at the slipway?', last_edit = 1751700000 WHERE id = 6",
        "UPDATE bx_messenger_jots SET trash = 1, last_edit = 1751700100 WHERE id = 7",
        "DELETE FROM bx_messenger_lots WHERE id = 2",
        "DELETE FROM bx_messenger_jots WHERE lot_id = 2",
    ] {
        source.run(change).await;
    }
    // Every run knows which talks UNA has: the thread is gone, and the
    // talk Ada wrote in here keeps her message alone. Messages UNA removed
    // from talks it still has, and its edits, wait for a full run.
    let before = texts(&app, &ada, &talk(3)).await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(texts(&app, &ada, &talk(3)).await, before, "an ordinary run");
    assert_eq!(counts(&report, "talk").removed, 1, "{report}");
    assert_eq!(counts(&report, "jot").removed, 6, "{report}");
    assert!(!inbox(&app, &ada).await.contains_key(&talk(5)));

    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "jot").removed, 1, "{report}");
    assert_eq!(counts(&report, "talk").removed, 0, "{report}");
    assert_eq!(counts(&report, "convo_message").removed, 1, "{report}");
    let now = texts(&app, &ada, &talk(3)).await;
    assert!(!now.iter().any(|m| m.0 == jot(8)), "{now:?}");
    let of = |id: String| now.iter().find(|m| m.0 == id).unwrap().clone();
    assert_eq!(of(jot(6)).1, "Coffee at the slipway?");
    assert_eq!((of(jot(7)).1.as_str(), of(jot(7)).2), ("", true));
    let mine = inbox(&app, &ada).await;
    assert!(!mine.contains_key(&talk(5)));
    // The talk Ada wrote in here stays, with her message alone.
    let two: Vec<String> = texts(&app, &ada, &talk(2))
        .await
        .into_iter()
        .map(|m| m.1)
        .collect();
    assert_eq!(two, ["Written here"]);
    let supper: Vec<String> = texts(&app, &ada, &convo(1))
        .await
        .into_iter()
        .map(|m| m.1)
        .collect();
    assert_eq!(supper, ["Supper menu?", "Soup, please."]);
    // The crew's last message moved back to what is left.
    assert_eq!(mine[&talk(3)]["last_message"]["id"], jot(7).as_str());
    if std::env::var_os("UNA_IMPORT_FILES").is_some() {
        // A file of a message UNA deleted is let go.
        let held: i64 = sqlx::query_scalar("SELECT count(*) FROM message_media")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(held, 2);
    }
}

/// A message sent here at the moment the importer takes back the talk UNA
/// removed: the run waits for it, sees it and leaves the talk with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_message_sent_as_its_talk_is_taken_back_stays(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "talk_race", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    for change in [
        "DELETE FROM bx_messenger_lots WHERE id = 2",
        "DELETE FROM bx_messenger_jots WHERE lot_id = 2",
    ] {
        source.run(change).await;
    }
    // What sending one does, stopped before it is saved. It names no author:
    // the run would wait for whoever is named long before it comes to talks.
    let talk = talk(2).parse::<i64>().unwrap();
    let mut sending = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM conversations WHERE id = $1 FOR UPDATE")
        .bind(talk)
        .execute(&mut *sending)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO messages (id, conversation_id, body_html, body_text)
         VALUES (1, $1, '<p>Still there?</p>', 'Still there?')",
    )
    .bind(talk)
    .execute(&mut *sending)
    .await
    .unwrap();
    let url = source.url();
    let (report, ()) = tokio::join!(import(&app, &url, false), async {
        una_testkit::blocked(&mut sending, 1).await;
        sending.commit().await.unwrap();
    });
    assert_eq!(counts(&report, "talk").removed, 0, "{report}");
    let left: Vec<String> =
        sqlx::query_scalar("SELECT body_text FROM messages WHERE conversation_id = $1")
            .bind(talk)
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(left, ["Still there?"]);
}

/// Counts the statements this thread sends about messages, to UNA and to
/// una-rs.
struct MessageStatements(Arc<std::sync::atomic::AtomicUsize>);

impl tracing::Subscriber for MessageStatements {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata.target() == "sqlx::query"
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Statement(bool);
        impl tracing::field::Visit for Statement {
            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                const NAMES: [&str; 7] = [
                    "bx_messenger",
                    "messages",
                    "conversation",
                    "import_ids",
                    "message_media",
                    "INTO media",
                    "INTO jobs",
                ];
                if field.name() == "db.statement" && NAMES.iter().any(|t| value.contains(t)) {
                    self.0 = true;
                }
            }

            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.record_str(field, &format!("{value:?}"));
            }
        }
        let mut statement = Statement(false);
        event.record(&mut statement);
        if statement.0 {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

/// A batch of messages costs a fixed number of statements, on both sides:
/// forty new messages, each with a file, and a change of what a member has
/// read, cost what four do, on runs that read what is new and on full
/// runs.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_batch_of_messages_costs_a_fixed_number_of_statements(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "message_statements", None).await;
    let app = app(&pool).await;
    let statements = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let _second = tracing::Dispatch::new(MessageStatements(Arc::default()));
    let counted = async |full: bool| {
        let before = statements.load(std::sync::atomic::Ordering::Relaxed);
        let guard = tracing::subscriber::set_default(MessageStatements(statements.clone()));
        let report = import(&app, &source.url(), full).await;
        drop(guard);
        (
            statements.load(std::sync::atomic::Ordering::Relaxed) - before,
            report,
        )
    };
    let (first, _) = counted(false).await;
    assert!(first > 10, "the statements are counted: {first}");
    let add = |from: i64, n: i64| {
        [
            format!(
                "SET SESSION sql_mode = '';
                 INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id)
                 SELECT {from} + seq, 3, CONCAT('Note ', seq), 1751800000 + {from} + seq, 1 + seq MOD 3 FROM seq_1_to_{n}"
            ),
            format!(
                "INSERT INTO bx_messenger_files (id, profile_id, jot_id, remote_id, path, file_name, mime_type, ext, size,
                                                 dimensions, added, modified, private)
                 SELECT {from} + seq, 1 + seq MOD 3, {from} + seq, CONCAT('jotfile', {from} + seq), 'a/b/rope.png',
                        CONCAT('note-', seq, '.png'), 'image/png', 'png', 90, '12x12', 1751800000 + {from} + seq,
                        1751800000 + {from} + seq, 1
                 FROM seq_1_to_{n}"
            ),
            format!(
                "UPDATE bx_messenger_unread_jots SET first_jot_id = {from} + 1, unread_count = {n}
                 WHERE lot_id = 3 AND user_id = 1"
            ),
        ]
    };
    let apply = async |changes: [String; 3]| {
        for change in changes {
            source.run(&change).await;
        }
    };
    apply(add(100, 4)).await;
    let (few, report) = counted(false).await;
    assert_eq!(counts(&report, "jot").imported, 4, "{report}");
    apply(add(200, 40)).await;
    let (many, report) = counted(false).await;
    assert_eq!(counts(&report, "jot").imported, 40, "{report}");
    assert_eq!(many, few, "forty new messages cost what four do");
    // Full runs read every message; forty more cost nothing more either.
    let (full_few, _) = counted(true).await;
    apply(add(300, 40)).await;
    counted(false).await;
    let (full_many, report) = counted(true).await;
    balanced_messages(&report);
    assert_eq!(full_many, full_few, "a full run's batch costs the same");
}

/// A site without the messenger, the conversations module or events
/// imports cleanly: their entities are absent from the report, and
/// whichever module it has comes alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_without_messages_or_events_imports_cleanly(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::without(
        &fixture,
        "no_messages",
        &["bx_messenger", "bx_convos", "bx_events"],
    )
    .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    for absent in [
        "talk",
        "jot",
        "convo",
        "convo_message",
        "event",
        "event_comment",
        "event_activity",
        "event_rsvp",
        "event_cover",
        "event_picture",
        "message_file",
        "convo_file",
    ] {
        assert!(!report.entities.contains_key(absent), "{absent}: {report}");
    }
    assert!(!report.entities.contains_key("message_reaction"));
    assert!(!report.not_imported.contains_key("message_reaction_votes"));
    let rows: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM conversations) + (SELECT count(*) FROM events)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(rows, 0);
    let report = import(&app, &source.url(), true).await;
    balanced(&report);
}

/// A site with UNA's conversations module and not its messenger has its
/// conversations, and no talks.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn conversations_come_without_the_messenger(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::without(&fixture, "convos_only", &["bx_messenger"]).await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    assert!(!report.entities.contains_key("talk"), "{report}");
    assert!(!report.entities.contains_key("jot"), "{report}");
    assert_eq!(counts(&report, "convo").imported, 3, "{report}");
    balanced_messages_of(&report, &["convo", "convo_message"]);
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    assert_eq!(
        unread(&inbox(&app, &ada).await),
        ids_with(&[(convo(1), 2), (convo(2), 0), (convo(4), 0)])
    );
    // Ada and Cyrus's is direct here: no talk of theirs took the pair.
    assert_eq!(inbox(&app, &ada).await[&convo(2)]["kind"], "direct");
}

/// A direct conversation is between its two alone. UNA adding someone to a
/// talk of two, or taking one of a conversation's two out, makes it a
/// group here: a direct message sent here between the two afterwards
/// starts a direct conversation of theirs that reaches nobody else.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_direct_conversation_una_changes_becomes_a_group(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "regrouped", None).await;
    cyrus_signs_in(&source).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let cyrus = sign_in(&app, "cyrus@example.test", "correct horse").await;
    assert_eq!(inbox(&app, &ada).await[&talk(2)]["kind"], "direct");
    assert_eq!(inbox(&app, &ada).await[&convo(2)]["kind"], "direct");
    // UNA adds Cyrus to Ada and Brook's talk, where he hasn't read Ada's
    // last two, and Cyrus deletes his conversation with Ada.
    for change in [
        "UPDATE bx_messenger_lots SET participants = '1,2,3' WHERE id = 2",
        "INSERT INTO bx_messenger_unread_jots (lot_id, first_jot_id, unread_count, user_id) VALUES (2, 3, 2, 3)",
        "DELETE FROM bx_convos_conv2folder WHERE conv_id = 2 AND collaborator = 3",
    ] {
        source.run(change).await;
    }
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&report, "talk").notes.get("direct_became_group"),
        Some(&1),
        "{report}"
    );
    assert_eq!(
        counts(&report, "convo").notes.get("direct_became_group"),
        Some(&1),
        "{report}"
    );
    let mine = inbox(&app, &ada).await;
    assert_eq!(mine[&talk(2)]["kind"], "group");
    assert_eq!(mine[&talk(2)]["member_count"], 3);
    assert_eq!(mine[&talk(2)]["viewer"]["role"], "owner");
    assert_eq!(mine[&convo(2)]["kind"], "group");
    assert_eq!(mine[&convo(2)]["member_count"], 1);
    // Cyrus has the whole talk, as UNA gives an added member, read as UNA
    // has it: unread from jot 3 on, Brook's deleted one not counted.
    assert_eq!(texts(&app, &cyrus, &talk(2)).await.len(), 5);
    let his = &inbox(&app, &cyrus).await[&talk(2)];
    assert_eq!(his["unread"], 2, "{his}");
    assert_eq!(his["viewer"]["last_read_message_id"], jot(2).as_str());
    // Brook, there all along with nothing new, keeps his count.
    assert_eq!(inbox(&app, &brook).await[&talk(2)]["unread"], 1);

    // Ada writes to Brook directly here, and to Cyrus: each a direct
    // conversation of the two, new, and nobody else's.
    for (to, other) in [(member(BROOK), &cyrus), (member(CYRUS), &brook)] {
        let started = app
            .post(
                "/api/v1/conversations",
                &ada,
                serde_json::json!({ "member_ids": [to.to_string()], "text": "Just us" }),
            )
            .await;
        assert_eq!(started.status, StatusCode::CREATED, "{}", started.body);
        let id = started.body["id"].as_str().unwrap().to_owned();
        assert!(id != talk(2) && id != convo(2), "{id}");
        assert_eq!(started.body["kind"], "direct");
        assert_eq!(started.body["member_count"], 2);
        assert!(!inbox(&app, other).await.contains_key(&id));
        let mut members: Vec<String> = started.body["members"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["id"].as_str().unwrap().to_owned())
            .collect();
        members.sort();
        let mut pair = vec![member(ADA).to_string(), to.to_string()];
        pair.sort();
        assert_eq!(members, pair);
    }
    // Later runs leave it so.
    import(&app, &source.url(), true).await;
    assert_eq!(inbox(&app, &ada).await[&talk(2)]["kind"], "group");
}

/// UNA shows a timeline post only to whoever may see the profile whose
/// timeline it is on: one on an event's timeline is its author's alone
/// here, and one on the timeline of someone whose profile is for their
/// friends is its author's alone too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_post_on_a_timeline_is_never_wider_than_the_timeline(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &fixture, false).await;
    let posts = counts(&report, "feed_post");
    assert_eq!(
        posts.notes.get("event_context_made_private"),
        Some(&1),
        "{posts:?}"
    );
    assert_eq!(
        posts.notes.get("owner_profile_narrowed"),
        Some(&1),
        "{posts:?}"
    );
    let zed = app.member("zed").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let slipway = format!(
        "/api/v1/feed-posts/{}",
        Entity::FeedPost.id(24, 1_751_301_000).get()
    );
    let loaf = format!(
        "/api/v1/feed-posts/{}",
        Entity::FeedPost.id(25, 1_751_302_000).get()
    );
    for path in [&slipway, &loaf] {
        assert_eq!(
            app.get(path, &Auth::None).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
        assert_eq!(
            app.get(path, &zed.auth).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(app.get(&slipway, &brook).await.status, StatusCode::OK);
    // Brook, whose timeline it is, isn't its author.
    assert_eq!(app.get(&loaf, &brook).await.status, StatusCode::NOT_FOUND);
}

/// UNA gives the id of a deleted talk to a new one, and of a deleted jot
/// to a new jot, as an older MySQL does after a restart: the new ones are
/// brought as new, into the conversation that is theirs, and the old ones,
/// gone in UNA, are taken back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn ids_una_gives_out_again_are_new_rows(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "reused_ids", None).await;
    cyrus_signs_in(&source).await;
    // The last jot is one the import brings, so that the next run starts
    // after it.
    source
        .run("INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES (15, 2, 'Last for now', 1751700000, 1)")
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let cyrus = sign_in(&app, "cyrus@example.test", "correct horse").await;
    let last = Entity::Jot.id(15, 1_751_700_000).to_string();
    assert!(
        texts(&app, &ada, &talk(2))
            .await
            .iter()
            .any(|m| m.0 == last)
    );
    // The thread and jot 15 go; a new talk of Ada and Brook takes the
    // thread's id, and a jot in it jot 15's.
    for change in [
        "DELETE FROM bx_messenger_lots WHERE id = 5",
        "DELETE FROM bx_messenger_jots WHERE id IN (11, 15)",
        "INSERT INTO bx_messenger_lots (id, title, type, created, author, participants, hash)
         VALUES (5, 'Second talk', 2, 1751900000, 2, '1,2', 'gggggggggg')",
        "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES (15, 5, 'In the new talk', 1751900100, 2)",
    ] {
        source.run(change).await;
    }
    let report = import(&app, &source.url(), false).await;
    balanced_messages(&report);
    let second = Entity::Talk.id(5, 1_751_900_000).to_string();
    let mine = inbox(&app, &ada).await;
    assert!(!mine.contains_key(&talk(5)), "the old thread is gone");
    assert!(!inbox(&app, &cyrus).await.contains_key(&talk(5)));
    assert_eq!(mine[&second]["title"], "Second talk");
    let new: Vec<String> = texts(&app, &brook, &second)
        .await
        .into_iter()
        .map(|m| m.1)
        .collect();
    assert_eq!(new, ["In the new talk"]);
    assert!(
        !texts(&app, &ada, &talk(2))
            .await
            .iter()
            .any(|m| m.0 == last)
    );
    // And again, writing nothing.
    let before = messages_snapshot(&pool).await;
    import(&app, &source.url(), false).await;
    unchanged(&messages_snapshot(&pool).await, &before, "a second run");
}

/// An older messenger: its members' settings without stars, and no table
/// of what each hasn't read. The mutes come; UNA showed nothing unread, so
/// everything is read, and the report says so.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_older_messenger_reads_as_all_read(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::without(&fixture, "old_messenger", &["bx_messenger_unread_jots"]).await;
    source
        .alter("ALTER TABLE bx_messenger_users_info DROP COLUMN star")
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    balanced_messages(&report);
    assert_eq!(
        counts(&report, "talk").notes.get("no_unread_state"),
        // The Walkers' talk too.
        Some(&4),
        "{report}"
    );
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let his = inbox(&app, &brook).await;
    assert_eq!(his[&talk(2)]["viewer"]["muted"], true);
    assert_eq!(his[&talk(3)]["unread"], 0);
    let mine = inbox(&app, &ada).await;
    assert_eq!(mine[&talk(2)]["unread"], 0);
    assert_eq!(mine[&talk(3)]["unread"], 0);
    assert_eq!(mine[&talk(3)]["viewer"]["starred"], false);
    // Conversations keep their own read state.
    assert_eq!(mine[&convo(1)]["unread"], 2);
}

/// UNA keeps an event's times as UTC instants, with its zone to show them
/// in: an event in summer arrives at the instant UNA stored, whatever the
/// zone's offset then, and is shown in its zone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn event_times_are_unas_instants(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "event_times", None).await;
    // Saved in January for a July morning in London: 04:53:20 UTC, 05:53
    // British Summer Time.
    source
        .run("INSERT INTO sys_profiles (id, account_id, type, content_id, status) VALUES (18, 1, 'bx_events', 16, 'active')")
        .await;
    source
        .run(
            "INSERT INTO bx_events_data (id, author, added, changed, published, event_name, event_desc, date_start, date_end, timezone, allow_view_to)
             VALUES (16, 1, 1751340000, 1751340000, 1751340000, 'Dawn swim', '', 1815800000, 1815803600, 'Europe/London', '3')",
        )
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let swim = app
        .get(
            &format!(
                "/api/v1/events/{}",
                Entity::Event.id(16, 1_751_340_000).get()
            ),
            &Auth::None,
        )
        .await;
    assert_eq!(swim.status, StatusCode::OK, "{}", swim.body);
    assert_eq!(swim.body["starts_at"], "2027-07-17T04:53:20Z");
    assert_eq!(swim.body["ends_at"], "2027-07-17T05:53:20Z");
    assert_eq!(swim.body["timezone"], "Europe/London");
}

/// Once someone wrote in a conversation here, UNA's changes of who is in it
/// stop applying: whoever UNA adds doesn't read what was written here, and
/// whoever UNA takes out keeps it and what they wrote. From then on who is
/// in it here isn't UNA's list, and UNA's later jots, written for its
/// list, aren't brought, a member's neither.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_conversation_written_in_here_keeps_its_members(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "written_here", None).await;
    cyrus_signs_in(&source).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let cyrus = sign_in(&app, "cyrus@example.test", "correct horse").await;
    for id in [talk(2), talk(3)] {
        let sent = app
            .post(
                &format!("/api/v1/conversations/{id}/messages"),
                &ada,
                serde_json::json!({ "text": "Between us, here" }),
            )
            .await;
        assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    }
    // In UNA: Cyrus is added to Ada and Brook's talk and writes there,
    // Brook writes too; Brook is taken out of the crew's talk, and Eli is
    // let in.
    for change in [
        "UPDATE bx_messenger_lots SET participants = '1,2,3' WHERE id = 2",
        "UPDATE bx_messenger_lots SET participants = '3,5' WHERE id = 3",
        "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES
           (20, 2, 'Hello both', 1751700000, 3), (21, 2, 'Hi Cyrus', 1751700100, 2)",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        balanced_messages(&report);
        let talks = counts(&report, "talk");
        assert!(
            talks
                .notes
                .get("written_in_una_rs")
                .is_some_and(|n| *n >= 3),
            "{talks:?}"
        );
        assert!(
            !inbox(&app, &cyrus).await.contains_key(&talk(2)),
            "full: {full}"
        );
        assert_eq!(
            app.get(&format!("/api/v1/conversations/{}", talk(2)), &cyrus)
                .await
                .status,
            StatusCode::NOT_FOUND
        );
        let two = inbox(&app, &ada).await;
        assert_eq!(two[&talk(2)]["kind"], "direct", "full: {full}");
        assert_eq!(two[&talk(3)]["member_count"], 3, "full: {full}");
        // Brook keeps the crew's talk and what he wrote in it.
        let his = texts(&app, &brook, &talk(3)).await;
        assert!(his.iter().any(|m| m.1 == "Me too"), "full: {full}");
        assert!(his.iter().any(|m| m.1 == "Between us, here"));
        let theirs: Vec<String> = texts(&app, &brook, &talk(2))
            .await
            .into_iter()
            .map(|m| m.1)
            .collect();
        assert!(!theirs.contains(&"Hi Cyrus".to_owned()), "{theirs:?}");
        assert!(
            theirs.contains(&"Between us, here".to_owned()),
            "{theirs:?}"
        );
        assert!(!theirs.contains(&"Hello both".to_owned()), "{theirs:?}");
    }
    let eli: i64 =
        sqlx::query_scalar("SELECT count(*) FROM conversation_members WHERE profile_id = $1")
            .bind(member(ELI))
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(eli, 0);
    let report = import(&app, &source.url(), false).await;
    assert_eq!(counts(&report, "jot").read, 0, "{report}");
}

/// A run reads each source row once: rows a run read and left out (jots
/// of a page's or a group's talk, a draft) aren't read again by the next
/// one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_left_out_are_not_read_again(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "read_once", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    for change in [
        "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES
           (30, 4, 'On the front page', 1751800000, 1), (31, 6, 'With the walkers', 1751800100, 3),
           (32, 4, 'Again', 1751800200, 1)",
        "INSERT INTO bx_convos_conversations (id, author, added, changed, text) VALUES (5, 2, 1751800300, 1751800300, 'A draft')",
        "INSERT INTO bx_convos_conv2folder (id, conv_id, folder_id, collaborator, read_comments) VALUES (9, 5, 2, 2, 0)",
    ] {
        source.run(change).await;
    }
    let report = import(&app, &source.url(), false).await;
    assert_eq!(counts(&report, "jot").read, 3, "{report}");
    assert_eq!(counts(&report, "convo_message").read, 1, "{report}");
    let report = import(&app, &source.url(), false).await;
    assert_eq!(counts(&report, "jot").read, 0, "{report}");
    assert_eq!(counts(&report, "convo_message").read, 0, "{report}");
}

/// A member UNA takes out of a conversation written in here stays in it
/// here, so what UNA's remaining members write to each other later isn't
/// brought: he would read it. It is counted, and what the conversation has
/// here stays as it is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn una_messages_after_the_lists_part_stay_out(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "diverged", None).await;
    cyrus_signs_in(&source).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let cyrus = sign_in(&app, "cyrus@example.test", "correct horse").await;
    let sent = app
        .post(
            &format!("/api/v1/conversations/{}/messages", talk(3)),
            &ada,
            serde_json::json!({ "text": "Crew, here" }),
        )
        .await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    let before = texts(&app, &cyrus, &talk(3)).await;
    // In UNA Ada takes Cyrus out and goes on with Brook.
    for change in [
        "UPDATE bx_messenger_lots SET participants = '2' WHERE id = 3",
        "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES
           (20, 3, 'Just the two of us now', 1751700000, 1), (21, 3, 'Good', 1751700100, 2)",
    ] {
        source.run(change).await;
    }
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        balanced_messages(&report);
        if !full {
            assert_eq!(
                counts(&report, "jot").skipped.get("diverged_in_una_rs"),
                Some(&2),
                "{report}"
            );
        }
        assert_eq!(texts(&app, &cyrus, &talk(3)).await, before, "full: {full}");
        assert_eq!(texts(&app, &ada, &talk(3)).await, before, "full: {full}");
    }
}

// Pages and menu items the site made in UNA's Studio.

/// The una-rs id of one of the fixture's pages.
fn una_page(legacy: i64) -> i64 {
    let added = match legacy {
        10 => 1_751_700_000,
        11 => 1_751_700_100,
        12 => 1_751_700_200,
        13 => 1_751_700_300,
        other => panic!("no fixture page {other}"),
    };
    Entity::Page.id(legacy, added).get()
}

async fn resolve(app: &TestApp, path: &str, auth: &Auth) -> una_testkit::Reply {
    app.get(&format!("/api/v1/layout/resolve?path={path}"), auth)
        .await
}

/// The blocks of a resolved page's cell.
fn cell<'a>(page: &'a serde_json::Value, name: &str) -> Vec<&'a serde_json::Value> {
    page["cells"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == name)
        .unwrap_or_else(|| panic!("no cell {name} in {page}"))["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .collect()
}

/// `(label, target)` of a menu's items as `auth` sees them.
async fn menu_items(app: &TestApp, menu: &str, auth: &Auth) -> Vec<(String, serde_json::Value)> {
    let reply = app.get(&format!("/api/v1/layout/menus/{menu}"), auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["label"].as_str().unwrap().to_owned(), i["target"].clone()))
        .collect()
}

/// Everything about pages, blocks, menu items and their words that a
/// write would change: block ids are new on every save of a page.
async fn layout_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(id || ':' || uri || ':' || title || ':' || updated_at, ';' ORDER BY id) FROM pages),
            (SELECT string_agg(id || ':' || page_id || ':' || cell || position || kind || params::text, ';' ORDER BY id) FROM page_blocks),
            (SELECT string_agg(id || ':' || menu || position || label || target::text, ';' ORDER BY id) FROM menu_items),
            (SELECT string_agg(locale || ':' || key || ':' || message || ':' || updated_at, ';' ORDER BY locale, key)
             FROM i18n_messages WHERE key LIKE 'custom.una.%'),
            (SELECT string_agg(entity || ':' || legacy_id || ':' || imported_at, ';' ORDER BY entity, legacy_id)
             FROM import_ids WHERE entity IN ('page', 'menu_item')))",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The harbour guide comes as UNA showed it: its blocks by cell and in
/// order, the HTML without its script, the lang block in each language,
/// the service block una-rs has a kind for, the menu; the members' block
/// for members alone. What can't come is counted, and so is what the site
/// changed of UNA's own pages, menus and words.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_sites_pages_come_with_their_blocks(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &fixture, false).await;
    let pages = counts(&report, "page");
    assert_eq!((pages.read, pages.imported), (4, 3), "{pages:?}");
    assert_eq!(skipped(pages), [("uri_taken", 1)]);
    assert_eq!(notes(pages), [("meta_not_held", 1)]);
    assert_eq!((pages.source_total, pages.imported_total), (4, 3));
    let blocks = counts(&report, "page_block");
    assert_eq!((blocks.read, blocks.imported), (11, 7), "{blocks:?}");
    assert_eq!(
        skipped(blocks),
        [
            ("image_not_imported", 1),
            ("no_block_kind", 1),
            ("page_not_brought", 1),
            ("raw_not_imported", 1)
        ]
    );
    let changes = &report.site_changes;
    assert_eq!(
        changes.unmapped_services.iter().collect::<Vec<_>>(),
        [(&"bx_market:browse_featured".to_owned(), &1)]
    );
    assert_eq!(
        changes.module_pages.iter().collect::<Vec<_>>(),
        [(&"bx_market".to_owned(), &1)]
    );
    assert_eq!(
        (
            changes.stock_page_blocks_added,
            changes.stock_page_blocks_off,
            changes.stock_menu_items_off
        ),
        (1, 1, 1)
    );
    // `_bx_posts_page_title_home`; the welcome email's body, also filed
    // under Custom, is the notification settings step's.
    assert_eq!(changes.custom_strings, 1);
    assert_eq!(report.notification_settings.edited_email_templates, 1);

    // A guest sees the page without the members' block.
    let reply = resolve(&app, "/harbour-guide", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let page = &reply.body;
    assert_eq!(page["id"], una_page(10).to_string());
    assert_eq!(page["layout"], "sidebar_right");
    assert_eq!(page["title"], "Harbour guide");
    assert_eq!(page["title_key"], "custom.una.page_10");
    let main = cell(page, "main");
    assert_eq!(main.len(), 2, "{main:#?}");
    let tides = main[0];
    assert_eq!(tides["kind"], "layout.text");
    assert_eq!(tides["title"], "Tides");
    assert_eq!(tides["title_key"], "custom.una.block_101");
    assert_eq!(tides["description"], "Updated every morning");
    assert_eq!(tides["icon"], "waves");
    let body = tides["data"]["body_html"].as_str().unwrap();
    assert!(body.contains("<strong>harbour office</strong>"), "{body}");
    assert!(
        !body.contains("script") && !body.contains("alert"),
        "{body}"
    );
    // Links to UNA's pages lead to theirs here; another `{url_root}` link
    // is left, and noted.
    assert!(body.contains(r#"<a href="/old-regatta""#), "{body}");
    assert!(body.contains(r#"<a href="/about""#), "{body}");
    assert!(
        !body.contains("page.php") && !body.contains("page/old"),
        "{body}"
    );
    assert_eq!(blocks.notes.get("url_root_left"), Some(&1), "{blocks:?}");
    let rules = main[1];
    assert_eq!(rules["kind"], "layout.text");
    assert_eq!(
        rules["data"]["body_html"],
        "<p>Moor <em>bow</em> first.</p>"
    );
    assert_eq!(
        rules["data"]["translations"],
        serde_json::json!({ "ru": "<p>Швартуйтесь <em>носом</em>.</p>" })
    );
    // Design box 0: no title, background or padding.
    assert_eq!(
        rules["design"]["frame"],
        serde_json::json!({ "title": false, "bg": false, "padding": false })
    );
    let side = cell(page, "side");
    let kinds: Vec<&str> = side.iter().map(|b| b["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["posts.list", "layout.menu"]);
    assert_eq!(side[0]["title"], "Popular posts");
    assert!(side[0]["title_key"].is_null());
    assert!(
        side[0]["endpoint"]
            .as_str()
            .unwrap()
            .contains("sort=popular"),
        "{}",
        side[0]
    );
    assert!(side[0]["data"]["items"].is_array(), "{}", side[0]);
    let footer: Vec<&str> = side[1]["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert!(footer.contains(&"Tide times"), "{footer:?}");

    // A member sees it too, hidden on phones.
    let member = app.member("deckhand").await;
    let reply = resolve(&app, "/harbour-guide", &member.auth).await;
    let main = cell(&reply.body, "main");
    assert_eq!(main.len(), 3, "{main:#?}");
    assert_eq!(
        main[2]["data"]["body_html"],
        "<p>Members moor free on Sundays.</p>"
    );
    assert_eq!(main[2]["design"]["hidden_on"], serde_json::json!(["phone"]));

    // The title in each language UNA words it in; Hebrew, which it
    // doesn't, falls back to English.
    let words: Vec<(String, String)> = sqlx::query_as(
        "SELECT locale, message FROM i18n_messages WHERE key = 'custom.una.page_10' ORDER BY locale",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let words: Vec<(&str, &str)> = words
        .iter()
        .map(|(l, m)| (l.as_str(), m.as_str()))
        .collect();
    assert_eq!(
        words,
        [("en", "Harbour guide"), ("ru", "Путеводитель по гавани")]
    );
    // What clients are served.
    let ru = app.get("/api/v1/i18n/ru", &Auth::None).await;
    assert_eq!(
        ru.body["messages"]["custom.una.page_10"], "Путеводитель по гавани",
        "{}",
        ru.body
    );
    let he = app.get("/api/v1/i18n/he", &Auth::None).await;
    assert_eq!(he.body["messages"]["custom.una.page_10"], "Harbour guide");

    // The page for moderators and admins is theirs alone.
    assert_eq!(
        resolve(&app, "/crew-notes", &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        resolve(&app, "/crew-notes", &member.auth).await.status,
        StatusCode::NOT_FOUND
    );
    let moderator = app.member("bosun").await;
    app.grant(&moderator, "moderator").await;
    let reply = resolve(&app, "/crew-notes", &moderator.auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // `old_regatta` is at `/old-regatta`.
    let reply = resolve(&app, "/old-regatta", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(cell(&reply.body, "main").len(), 1);

    // `/groups` is still una-rs's.
    let reply = resolve(&app, "/groups", &Auth::None).await;
    assert_eq!(cell(&reply.body, "main")[0]["kind"], "groups.list");
    let ours: i64 = sqlx::query_scalar("SELECT count(*) FROM pages WHERE id = $1")
        .bind(una_page(11))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(ours, 0);
}

/// The site's own items join the menus after una-rs's, which stay as they
/// were: a link to a page it brought leads to that page, another site's
/// address is as it was, and an item for moderators is theirs.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_sites_menu_items_join_the_menus(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    // una-rs's own items, as stored.
    let shipped = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT string_agg(row(m.*)::text, ';' ORDER BY id) FROM menu_items m
             WHERE id NOT IN (SELECT id FROM import_ids WHERE entity = 'menu_item')",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = shipped().await;
    let report = import(&app, &fixture, false).await;
    let items = counts(&report, "menu_item");
    assert_eq!((items.read, items.imported), (6, 4), "{items:?}");
    assert_eq!(skipped(items), [("no_menu", 1), ("page_not_brought", 1)]);
    assert_eq!(
        notes(items),
        [("icon_dropped", 1), ("new_window_not_held", 1)]
    );
    assert_eq!((items.source_total, items.imported_total), (6, 4));
    assert_eq!(shipped().await, before);

    // After the menus' own items, in UNA's order.
    let main = menu_items(&app, "main", &Auth::None).await;
    assert_eq!(
        main[main.len() - 2..],
        [
            (
                "Harbour guide".to_owned(),
                serde_json::json!({ "type": "route", "path": "/harbour-guide" })
            ),
            (
                "Old regatta".to_owned(),
                serde_json::json!({ "type": "route", "path": "/old-regatta" })
            ),
        ]
    );
    let footer = menu_items(&app, "footer", &Auth::None).await;
    assert_eq!(
        footer.last().unwrap(),
        &(
            "Tide times".to_owned(),
            serde_json::json!({ "type": "url", "href": "https://tides.example.org/porthleven" })
        )
    );
    let reply = app.get("/api/v1/layout/menus/main", &Auth::None).await;
    let guide = reply.body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "Harbour guide")
        .unwrap();
    assert_eq!(guide["icon"], "anchor");
    assert_eq!(guide["label_key"], "custom.una.menu_311");

    // The crew's item: moderators and admins.
    let member = app.member("deckhand").await;
    assert!(
        !menu_items(&app, "main", &member.auth)
            .await
            .iter()
            .any(|(l, _)| l == "Crew")
    );
    let moderator = app.member("bosun").await;
    app.grant(&moderator, "moderator").await;
    let theirs = menu_items(&app, "main", &moderator.auth).await;
    assert!(
        theirs.contains(&(
            "Crew".to_owned(),
            serde_json::json!({ "type": "route", "path": "/crew-notes" })
        )),
        "{theirs:?}"
    );
}

/// A second run, and a full one, write nothing to pages, blocks, menu
/// items and their words.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_and_menus_import_again_unchanged(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let first = import(&app, &fixture, false).await;
    layout_balanced(&first);
    let before = layout_snapshot(&pool).await;
    for full in [false, true] {
        let report = import(&app, &fixture, full).await;
        unchanged(&layout_snapshot(&pool).await, &before, "again");
        layout_balanced(&report);
        // What stands is counted as the first run brought it.
        for entity in ["page", "menu_item", "page_block"] {
            let (now, then) = (counts(&report, entity), counts(&first, entity));
            assert_eq!(
                (now.read, now.imported, now.removed, &now.skipped),
                (then.read, then.imported, 0, &then.skipped),
                "{entity}"
            );
        }
    }
}

/// Every page, block and menu item a run read was brought, stands or was
/// left out for a reason.
#[track_caller]
fn layout_balanced(report: &Report) {
    for kind in ["page", "page_block", "menu_item"] {
        let c = counts(report, kind);
        assert_eq!(
            c.imported + c.skipped.values().sum::<u64>(),
            c.read,
            "{kind}: {c:?}"
        );
    }
}

/// An admin who may change pages and menus in Studio.
async fn studio_admin(app: &TestApp) -> una_testkit::Member {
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
    let admin = app.member("harbourmaster").await;
    app.grant(&admin, "admin").await;
    app.grant_studio(&admin, "owner").await;
    app.confirm(&admin).await;
    admin
}

/// A page an admin edited here stays as they left it on every kind of
/// run, while one nobody touched follows UNA.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_admins_page_holds_through_every_run(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "admin_page", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let admin = studio_admin(&app).await;
    let at = format!("/api/v1/admin/layout/pages/{}", una_page(10));
    let mut page = app.get(&at, &admin.auth).await.body;
    page["title"] = "Harbour notes".into();
    page["title_key"] = serde_json::Value::Null;
    let saved = app.put(&at, &admin.auth, page).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    source
        .run("UPDATE sys_pages_blocks SET content = '<p>Tides change at noon.</p>' WHERE id IN (101, 121)")
        .await;
    source
        .run("UPDATE sys_localization_strings SET `String` = 'Harbour handbook' WHERE IDKey = 100 AND IDLanguage = 1")
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        let pages = counts(&report, "page");
        assert_eq!(
            notes(pages),
            [("changed_in_una_rs", 1), ("meta_not_held", 1)]
        );
        assert_eq!(pages.removed, 0);
        let guide = resolve(&app, "/harbour-guide", &Auth::None).await.body;
        assert_eq!(guide["title"], "Harbour notes");
        let tides = &cell(&guide, "main")[0]["data"]["body_html"];
        assert!(
            tides.as_str().unwrap().contains("harbour office"),
            "{tides}"
        );
        // The untouched page follows UNA.
        let old = resolve(&app, "/old-regatta", &Auth::None).await.body;
        assert_eq!(
            cell(&old, "main")[0]["data"]["body_html"],
            "<p>Tides change at noon.</p>"
        );
    }
}

/// A full run takes away a page and an item UNA deleted, with their
/// words, but not a page an admin changed here; a run that isn't full
/// takes nothing away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_full_run_removes_the_pages_una_deleted(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "deleted_pages", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    sqlx::query("UPDATE pages SET title = 'Crew room' WHERE id = $1")
        .bind(una_page(13))
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    source
        .run("DELETE FROM sys_objects_page WHERE id IN (12, 13)")
        .await;
    source
        .run("DELETE FROM sys_pages_blocks WHERE id IN (121, 131)")
        .await;
    // A link to the old regatta someone made here.
    sqlx::query(
        "INSERT INTO menu_items (id, menu, position, label, target)
         VALUES (9001, 'footer', 50, 'Regatta', '{\"type\": \"route\", \"path\": \"/old-regatta\"}')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let report = import(&app, &source.url(), false).await;
    assert_eq!(counts(&report, "page").removed, 0);
    assert_eq!(
        resolve(&app, "/old-regatta", &Auth::None).await.status,
        StatusCode::OK
    );

    let report = import(&app, &source.url(), true).await;
    let pages = counts(&report, "page");
    assert_eq!(pages.removed, 1, "{pages:?}");
    assert_eq!(
        notes(pages),
        [
            ("kept_changed_in_una_rs", 1),
            ("links_to_removed_page", 1),
            ("meta_not_held", 1)
        ]
    );
    assert_eq!((pages.source_total, pages.imported_total), (2, 1));
    // The importer's item to it went with it; UNA's item, still there,
    // leads nowhere here now, nor does the crew's, whose page UNA dropped.
    let items = counts(&report, "menu_item");
    assert_eq!(items.removed, 1, "{items:?}");
    assert_eq!(items.skipped.get("link_not_mapped"), Some(&2), "{items:?}");
    layout_balanced(&report);
    assert_eq!(
        resolve(&app, "/old-regatta", &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    let blocks: i64 = sqlx::query_scalar("SELECT count(*) FROM page_blocks WHERE page_id = $1")
        .bind(una_page(12))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(blocks, 0);
    assert!(
        !menu_items(&app, "main", &Auth::None)
            .await
            .iter()
            .any(|(l, _)| l == "Old regatta")
    );
    // The admin's page stays, as theirs: no longer the importer's.
    let crew: String = sqlx::query_scalar("SELECT title FROM pages WHERE id = $1")
        .bind(una_page(13))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(crew, "Crew room");
    let recorded: Vec<i64> = sqlx::query_scalar(
        "SELECT legacy_id FROM import_ids WHERE entity = 'page' ORDER BY legacy_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(recorded, [10]);
}

/// An older UNA without the builders' tables, or without some of their
/// columns, doesn't stop the run: what is there comes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_and_menus_of_an_older_una(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let without = Scratch::without(
        &fixture,
        "no_builders",
        &["sys_objects_page", "sys_pages_blocks", "sys_menu_items"],
    )
    .await;
    let app = app(&pool).await;
    let report = import(&app, &without.url(), false).await;
    assert!(!report.entities.contains_key("page"), "{report}");
    assert!(!report.entities.contains_key("menu_item"), "{report}");
}

/// A link the site made to UNA's contact form leads to una-rs's own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_link_to_the_contact_form_leads_to_it_here(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "contact_link", None).await;
    source
        .run("UPDATE sys_menu_items SET link = 'page.php?i=contact' WHERE id = 314")
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let main = menu_items(&app, "main", &Auth::None).await;
    assert!(
        main.iter().any(|(_, target)| target["path"] == "/contact"),
        "{main:?}"
    );
}

/// Blocks and items of an older UNA, without columns UNA added since,
/// come as far as they go: a block without levels is everyone's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocks_and_items_without_newer_columns(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let older = Scratch::new(&fixture, "older_builders", None).await;
    older
        .alter(
            "ALTER TABLE sys_pages_blocks DROP COLUMN visible_for_levels, DROP COLUMN title_hidden_on,
                 DROP COLUMN header_icon, DROP COLUMN description",
        )
        .await;
    older
        .alter("ALTER TABLE sys_menu_items DROP COLUMN visibility_custom, DROP COLUMN hidden_on")
        .await;
    let app = app(&pool).await;
    let report = import(&app, &older.url(), false).await;
    assert_eq!(counts(&report, "page").imported, 3, "{report}");
    assert_eq!(counts(&report, "menu_item").imported, 4, "{report}");
    // Without levels on blocks, every block is everyone's.
    let reply = resolve(&app, "/harbour-guide", &Auth::None).await;
    assert_eq!(cell(&reply.body, "main").len(), 3, "{}", reply.body);
}

/// A page keeps its first 40 blocks and a menu holds 100 items: what is
/// past either is counted, the page kept. A page over a path the app or
/// the server answers isn't brought.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn limits_and_reserved_paths(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "limits", None).await;
    let blocks: Vec<String> = (0..41)
        .map(|n| {
            format!(
                "({}, 'old-regatta', 1, 'custom', '', '', '', '', '', 11, 2147483647, '', 'html', '<p>Race {n}</p>', '', 0, '', '', 1, 0, 1, {})",
                1000 + n,
                10 + n
            )
        })
        .collect();
    source
        .run(&format!(
            "INSERT INTO sys_pages_blocks (id, object, cell_id, module, title_system, title, description, icon, header_icon, designbox_id, visible_for_levels, hidden_on, type, content, text, text_updated, help, config_api, deletable, copyable, active, `order`) VALUES {}",
            blocks.join(", ")
        ))
        .await;
    let items: Vec<String> = (0..100)
        .map(|n| {
            format!(
                "({}, 0, 'sys_site', 'custom', 'link-{n}', '', '', 'https://example.org/{n}', '', '', '', '', '', '', 2147483647, '', '', '', 1, 1, {})",
                2000 + n,
                100 + n
            )
        })
        .collect();
    source
        .run(&format!(
            "INSERT INTO sys_menu_items (id, parent_id, set_name, module, name, title_system, title, link, onclick, target, icon, addon, markers, submenu_object, visible_for_levels, visibility_custom, hidden_on, config_api, active, copyable, `order`) VALUES {}",
            items.join(", ")
        ))
        .await;
    source
        .run("UPDATE sys_menu_items SET title = '_custom_menu_old_regatta' WHERE id >= 2000")
        .await;
    source
        .run(
            "INSERT INTO sys_objects_page (id, author, added, object, uri, title_system, title, module, layout_id, visible_for_levels, url, content_info, meta_title, meta_description, meta_keywords, meta_robots, inj_head, inj_footer, config_api, deletable, override_class_name, override_class_file) VALUES
             (14, 1, 1751700400, 'chat', 'messenger', '', '_custom_page_crew_notes', 'custom', 5, 2147483647, 'page.php?i=messenger', '', '', '', '', '', '', '', '', 1, '', '')",
        )
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    layout_balanced(&report);
    let pages = counts(&report, "page");
    assert_eq!(pages.skipped.get("uri_reserved"), Some(&1), "{pages:?}");
    assert_eq!(
        resolve(&app, "/messenger", &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    let blocks = counts(&report, "page_block");
    assert_eq!(blocks.skipped.get("over_limit"), Some(&2), "{blocks:?}");
    let old = resolve(&app, "/old-regatta", &Auth::None).await.body;
    let main = cell(&old, "main");
    assert_eq!(main.len(), 40);
    // In UNA's order: its own block first, then the first 39 races.
    assert_eq!(main[39]["data"]["body_html"], "<p>Race 38</p>");
    let items = counts(&report, "menu_item");
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM menu_items WHERE menu = 'main'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(held, 100);
    assert!(
        items.skipped.get("over_limit").is_some_and(|n| *n > 0),
        "{items:?}"
    );
    // A menu at its limit still saves in Studio.
    let admin = studio_admin(&app).await;
    let menus = app
        .get("/api/v1/admin/layout/menus", &admin.auth)
        .await
        .body;
    let main = menus
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "main")
        .unwrap();
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/main",
            &admin.auth,
            serde_json::json!({ "items": main["items"] }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
}

/// The admin's save of a menu that only moves an item gives every item a
/// new id: the importer finds its items again and goes on following UNA,
/// the moved one where the admin put it. One whose label the admin
/// changed is theirs.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn menu_items_survive_a_studio_save(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "menu_save", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let admin = studio_admin(&app).await;
    let main = || async {
        let menus = app
            .get("/api/v1/admin/layout/menus", &admin.auth)
            .await
            .body;
        menus
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == "main")
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .clone()
    };
    // The old regatta's item moves to the top, nothing else changes.
    let mut items = main().await;
    let at = items
        .iter()
        .position(|i| i["label"] == "Old regatta")
        .unwrap();
    let moved = items.remove(at);
    items.insert(0, moved);
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/main",
            &admin.auth,
            serde_json::json!({ "items": items }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);

    source
        .run("UPDATE sys_localization_strings SET `String` = 'Regatta archive' WHERE IDKey = 114")
        .await;
    let report = import(&app, &source.url(), false).await;
    layout_balanced(&report);
    let brought = counts(&report, "menu_item");
    assert_eq!(brought.imported, 4, "{brought:?}");
    assert!(
        !brought.notes.contains_key("changed_in_una_rs"),
        "{brought:?}"
    );
    let now = menu_items(&app, "main", &Auth::None).await;
    assert_eq!(
        now[0],
        (
            "Regatta archive".to_owned(),
            serde_json::json!({ "type": "route", "path": "/old-regatta" })
        )
    );

    // The admin words the harbour guide's item their way.
    let mut items = main().await;
    let guide = items
        .iter_mut()
        .find(|i| i["label"] == "Harbour guide")
        .unwrap();
    guide["label"] = "Harbour".into();
    let saved = app
        .put(
            "/api/v1/admin/layout/menus/main",
            &admin.auth,
            serde_json::json!({ "items": items }),
        )
        .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    source
        .run("UPDATE sys_localization_strings SET `String` = 'Harbour handbook' WHERE IDKey = 109 AND IDLanguage = 1")
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        layout_balanced(&report);
        let brought = counts(&report, "menu_item");
        assert_eq!(
            brought.notes.get("changed_in_una_rs"),
            Some(&1),
            "{brought:?}"
        );
        let labels: Vec<String> = menu_items(&app, "main", &Auth::None)
            .await
            .into_iter()
            .map(|(l, _)| l)
            .collect();
        assert!(labels.contains(&"Harbour".to_owned()), "{labels:?}");
        assert!(
            !labels.iter().any(|l| l.starts_with("Harbour h")),
            "{labels:?}"
        );
        assert_eq!(labels[0], "Regatta archive");
    }
}

/// `(audience, picked profiles, picked roles)` of an item.
async fn picks(pool: &PgPool, id: i64) -> (String, Vec<i64>, Vec<String>) {
    sqlx::query_as(
        "SELECT c.audience::text, ARRAY(SELECT p.profile_id FROM content_picks p WHERE p.content_id = c.id
                                        ORDER BY p.profile_id),
                c.selected_roles
         FROM content c WHERE c.id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn picked(audience: &str, profiles: &[i64], roles: &[&str]) -> (String, Vec<i64>, Vec<String>) {
    let mut profiles = profiles.to_vec();
    profiles.sort_unstable();
    (
        audience.to_owned(),
        profiles,
        roles.iter().map(|r| (*r).to_owned()).collect(),
    )
}

/// UNA's "Specific friends" (6) and "Specific membership levels" (9) are
/// the audience `selected` with UNA's picks, never wider: people who are
/// the author's friends here, levels that have a role here. Relations and
/// custom groups stay the author's. A run follows UNA while an item is as
/// it was written, and a member's change here holds.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn specific_friends_and_levels_come_as_picks(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "picks", None).await;
    // Ada's posts: 11 for moderators and premium members; 12 for a level
    // of the site's own; 13 a custom group, which UNA shows to nobody but
    // her; 14 for specific relations; 15 for standard and premium members;
    // 16 for standard members alone. The standard level is `member` here,
    // which can't be picked: it would reach moderators and admins, whom
    // UNA left out. 15 keeps premium; 16 has nothing left. 11 keeps
    // premium too: UNA's administrators (8), whom it leaves out, are
    // moderators here.
    for change in [
        "INSERT INTO bx_posts_posts (id, author, added, changed, published, thumb, thumb_data, title, cat, multicat, abstract, text, labels, location, views, featured, allow_view_to, allow_comments, status, status_admin) VALUES
           (11, 1, 1750110000, 1750110000, 1750110000, 0, '', 'Crew and patrons', 1, '', '', '<p>Levels.</p>', '', '', 0, 0, '9', 1, 'active', 'active'),
           (12, 1, 1750120000, 1750120000, 1750120000, 0, '', 'Sponsors only', 1, '', '', '<p>A level of our own.</p>', '', '', 0, 0, '9', 1, 'active', 'active'),
           (13, 1, 1750130000, 1750130000, 1750130000, 0, '', 'Custom', 1, '', '', '<p>Custom.</p>', '', '', 0, 0, '99', 1, 'active', 'active'),
           (14, 1, 1750140000, 1750140000, 1750140000, 0, '', 'Family', 1, '', '', '<p>Relations.</p>', '', '', 0, 0, '8', 1, 'active', 'active'),
           (15, 1, 1750150000, 1750150000, 1750150000, 0, '', 'Standard and premium', 1, '', '', '<p>Levels.</p>', '', '', 0, 0, '9', 1, 'active', 'active'),
           (16, 1, 1750160000, 1750160000, 1750160000, 0, '', 'Standard', 1, '', '', '<p>Levels.</p>', '', '', 0, 0, '9', 1, 'active', 'active')",
        "INSERT INTO sys_privacy_groups_custom (id, profile_id, content_id, object, group_id) VALUES
           (2, 1, 11, 'bx_posts_allow_view_to', 9), (3, 1, 12, 'bx_posts_allow_view_to', 9),
           (4, 1, 13, 'bx_posts_allow_view_to', 99), (5, 1, 14, 'bx_posts_allow_view_to', 8),
           (6, 1, 15, 'bx_posts_allow_view_to', 9), (7, 1, 16, 'bx_posts_allow_view_to', 9)",
        "INSERT INTO sys_privacy_groups_custom_memberships (group_id, membership_id) VALUES
           (2, 7), (2, 9), (3, 10), (6, 3), (6, 9), (7, 3)",
        "INSERT INTO sys_privacy_groups_custom_members (group_id, member_id) VALUES (4, 2), (5, 2)",
    ] {
        source.run(change).await;
    }
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let posts = counts(&report, "post");
    // 8 keeps Brook, 11 and 15 premium members.
    assert_eq!(posts.notes.get("picks_narrowed"), Some(&3), "{report}");
    // 12, 13, 14 and 16.
    assert_eq!(
        posts.notes.get("privacy_made_private"),
        Some(&4),
        "{report}"
    );
    assert_eq!(
        picks(&pool, post(8)).await,
        picked("selected", &[of(BROOK)], &[])
    );
    assert_eq!(
        picks(&pool, post(11)).await,
        picked("selected", &[], &["premium"])
    );
    assert_eq!(
        picks(&pool, post(15)).await,
        picked("selected", &[], &["premium"])
    );
    for legacy in [12, 13, 14, 16] {
        assert_eq!(
            picks(&pool, post(legacy)).await,
            picked("private", &[], &[]),
            "{legacy}"
        );
    }
    // Brook, Ada's friend and a premium member, sees both; a guest neither.
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    for legacy in [8, 11] {
        let path = format!("/api/v1/posts/{}", post(legacy));
        assert_eq!(
            app.get(&path, &brook).await.status,
            StatusCode::OK,
            "{legacy}"
        );
        assert_eq!(
            app.get(&path, &Auth::None).await.status,
            StatusCode::NOT_FOUND,
            "{legacy}"
        );
    }

    // Settled: a run writes nothing more.
    let snapshot = || async {
        sqlx::query_as::<_, (i64, String, chrono::DateTime<chrono::Utc>)>(
            "SELECT id, audience::text, updated_at FROM content WHERE kind = 'post' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let settled = (snapshot().await, picks(&pool, post(8)).await);
    for full in [false, true] {
        import(&app, &source.url(), full).await;
        assert_eq!(
            (snapshot().await, picks(&pool, post(8)).await),
            settled,
            "full: {full}"
        );
    }

    // Unchanged here, an item follows UNA: Cyrus becomes Ada's friend.
    let (a, b) = (of(ADA).min(of(CYRUS)), of(ADA).max(of(CYRUS)));
    sqlx::query("INSERT INTO friendships (a_id, b_id) VALUES ($1, $2)")
        .bind(a)
        .bind(b)
        .execute(&pool)
        .await
        .unwrap();
    import(&app, &source.url(), true).await;
    assert_eq!(
        picks(&pool, post(8)).await,
        picked("selected", &[of(BROOK), of(CYRUS)], &[])
    );

    // Ada opens post 11 to moderators here too; UNA adds its
    // administrators later. Hers holds, on every run.
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let edited = app
        .patch(
            &format!("/api/v1/posts/{}", post(11)),
            &ada,
            serde_json::json!({ "selected_roles": ["moderator", "premium"] }),
        )
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    source
        .run("INSERT INTO sys_privacy_groups_custom_memberships (group_id, membership_id) VALUES (2, 8)")
        .await;
    source
        .run("UPDATE bx_posts_posts SET changed = 1760000000 WHERE id = 11")
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        assert_eq!(
            picks(&pool, post(11)).await,
            picked("selected", &[], &["moderator", "premium"]),
            "full: {full}"
        );
        assert_eq!(
            counts(&report, "post")
                .notes
                .get("audience_changed_in_una_rs"),
            Some(&1),
            "full: {full}"
        );
    }

    // UNA takes its picks back: nobody is left, and the post is Ada's.
    source
        .run("DELETE FROM sys_privacy_groups_custom_members WHERE group_id = 1")
        .await;
    import(&app, &source.url(), true).await;
    assert_eq!(picks(&pool, post(8)).await, picked("private", &[], &[]));

    // As an import before picks left it: private and nothing remembered.
    // The next full run brings the picks.
    source
        .run("INSERT INTO sys_privacy_groups_custom_members (group_id, member_id) VALUES (1, 2)")
        .await;
    sqlx::query("DELETE FROM import_picks")
        .execute(&pool)
        .await
        .unwrap();
    import(&app, &source.url(), true).await;
    assert_eq!(
        picks(&pool, post(8)).await,
        picked("selected", &[of(BROOK)], &[])
    );
}

/// An event a member opened to members here, which UNA then keeps to
/// specific friends: UNA's picks are the narrower, and come with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_event_opened_here_narrows_to_unas_picks(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "event_picks", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let cleanup = format!("/api/v1/events/{}", event(11));
    let edited = app
        .patch(&cleanup, &ada, serde_json::json!({ "audience": "members" }))
        .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.body);
    for change in [
        "INSERT INTO sys_privacy_groups_custom (id, profile_id, content_id, object, group_id) VALUES
           (2, 1, 11, 'bx_events_allow_view_to', 6)",
        "INSERT INTO sys_privacy_groups_custom_members (group_id, member_id) VALUES (2, 2), (2, 3)",
        "UPDATE bx_events_data SET allow_view_to = '6', changed = 1751500000 WHERE id = 11",
    ] {
        source.run(change).await;
    }
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&report, "event").notes.get("narrowed_as_in_una"),
        Some(&1),
        "{report}"
    );
    // Brook, Ada's friend, is picked; Cyrus, who isn't, isn't.
    assert_eq!(
        picks(&pool, event(11)).await,
        picked("selected", &[of(BROOK)], &[])
    );
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    assert_eq!(app.get(&cleanup, &brook).await.status, StatusCode::OK);
    assert_eq!(
        app.get(&cleanup, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    // Settled: a full run leaves it so.
    import(&app, &source.url(), true).await;
    assert_eq!(
        picks(&pool, event(11)).await,
        picked("selected", &[of(BROOK)], &[])
    );
}

/// The roles accounts hold, themselves or through a profile, by UNA's
/// account id: each role with its end and whether an admin gave it here.
async fn held_roles(
    pool: &PgPool,
) -> Vec<(i64, String, Option<chrono::DateTime<chrono::Utc>>, bool)> {
    sqlx::query_as(
        "SELECT i.legacy_id, r.role, r.expires_at, r.granted_by IS NOT NULL
         FROM (SELECT account_id, role, expires_at, granted_by FROM account_roles
               UNION ALL
               SELECT account_id, role, expires_at, granted_by FROM profile_roles) r
         JOIN import_ids i ON i.entity = 'account' AND i.id = r.account_id
         ORDER BY i.legacy_id, r.role, r.expires_at",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// A role where it is held: UNA's account, UNA's profile (`None` for the
/// account's own), the role and its end.
type Placed = (
    i64,
    Option<i64>,
    String,
    Option<chrono::DateTime<chrono::Utc>>,
);

/// Where each role is held: `None` for an account's own (by UNA's account
/// id), `Some` of UNA's profile id for a profile's, with its end.
async fn placed_roles(pool: &PgPool) -> Vec<Placed> {
    sqlx::query_as(
        "SELECT a.legacy_id, NULL::bigint, r.role, r.expires_at
         FROM account_roles r JOIN import_ids a ON a.entity = 'account' AND a.id = r.account_id
         UNION ALL
         SELECT a.legacy_id, p.legacy_id, r.role, r.expires_at
         FROM profile_roles r
         JOIN import_ids a ON a.entity = 'account' AND a.id = r.account_id
         JOIN import_ids p ON p.entity = 'profile' AND p.id = r.profile_id
         ORDER BY 1, 2 NULLS FIRST, 3",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// Just the account and the role of `held_roles`.
async fn who_holds(pool: &PgPool) -> Vec<(i64, String)> {
    held_roles(pool)
        .await
        .into_iter()
        .map(|(account, role, _, _)| (account, role))
        .collect()
}

fn until(date: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    Some(
        chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(0, 0, 0)
            .unwrap()
            .and_utc(),
    )
}

/// A una-rs account id of a fixture account.
fn account_of(legacy: i64) -> i64 {
    let added = match legacy {
        1 => 1_750_000_000,
        2 => 1_750_000_200,
        3 => 1_750_000_300,
        4 => 1_750_000_400,
        5 => 1_750_000_500,
        7 => 1_750_000_700,
        other => panic!("no fixture account {other}"),
    };
    Entity::Account.id(legacy, added).get()
}

/// Roles come never wider than UNA's access, where UNA gives them:
/// Studio's Master (Ada) is `admin` of her account, an operator without it
/// (Eli) nothing, counted, and so is the level on his account profile,
/// which UNA doesn't count; level 8 (staff among members, with no Studio:
/// Cyrus) is a moderator on that profile, as level 7 is; Brook's premium is
/// his person's alone, not his organizations'; and level 6 suspends that
/// profile, not the account. A second run writes nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_come_never_wider_than_una(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    let report = import(&app, &source, false).await;
    assert_eq!(
        held_roles(&pool).await,
        [
            (1, "admin".to_owned(), None, false),
            (2, "premium".to_owned(), until("2099-01-01"), false),
            (3, "moderator".to_owned(), None, false),
        ]
    );
    assert_eq!(
        placed_roles(&pool).await,
        [
            (ADA, None, "admin".to_owned(), None),
            (BROOK, Some(2), "premium".to_owned(), until("2099-01-01")),
            (CYRUS, Some(3), "moderator".to_owned(), None),
        ]
    );
    let roles = counts(&report, "account_role");
    assert_eq!((roles.read, roles.imported, roles.removed), (1, 1, 0));
    assert_eq!(
        notes(roles),
        [
            ("level_on_account_profile", 1),
            ("operator_without_master", 1)
        ]
    );
    let roles = counts(&report, "profile_role");
    assert_eq!((roles.read, roles.imported, roles.removed), (2, 2, 0));
    assert_eq!(notes(roles), []);
    // Flo's profile is suspended by her level; her account isn't. Dana's
    // account is, by `locked`.
    let status = |sql: &'static str, id: i64| {
        let pool = &pool;
        async move {
            sqlx::query_scalar::<_, String>(sql)
                .bind(id)
                .fetch_one(pool)
                .await
                .unwrap()
        }
    };
    let account_status = "SELECT status::text FROM accounts WHERE id = $1";
    let profile_status = "SELECT status::text FROM profiles WHERE id = $1";
    assert_eq!(status(account_status, account_of(7)).await, "active");
    assert_eq!(
        status(profile_status, profile(10, 1_750_000_700)).await,
        "suspended"
    );
    assert_eq!(status(account_status, account_of(4)).await, "suspended");
    assert_eq!(status(profile_status, member(ELI)).await, "pending");

    let snapshot = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT concat_ws(' | ',
                (SELECT string_agg(concat_ws(',', account_id, role, expires_at, xmin::text), ';' ORDER BY account_id, role)
                   FROM account_roles),
                (SELECT string_agg(concat_ws(',', profile_id, role, expires_at, xmin::text), ';' ORDER BY profile_id, role)
                   FROM profile_roles),
                (SELECT string_agg(concat_ws(',', entity, legacy_id, written::text, xmin::text), ';' ORDER BY entity, legacy_id)
                   FROM import_ids WHERE entity IN ('account_role', 'profile_role')),
                (SELECT string_agg(concat_ws(',', id, status, xmin::text), ';' ORDER BY id) FROM accounts),
                (SELECT string_agg(concat_ws(',', id, status, xmin::text), ';' ORDER BY id) FROM profiles))",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let first = snapshot().await;
    let again = import(&app, &source, false).await;
    assert_eq!(snapshot().await, first);
    assert_eq!(counts(&again, "account_role").imported, 0);
    assert_eq!(counts(&again, "profile_role").imported, 0);
    let full = import(&app, &source, true).await;
    assert_eq!(snapshot().await, first);
    assert_eq!(counts(&full, "account_role").removed, 0);
    assert_eq!(counts(&full, "profile_role").removed, 0);

    // An `admin` an earlier version gave Eli, whom UNA doesn't make
    // Master: counted, and left for an admin to take away.
    sqlx::query("INSERT INTO account_roles (account_id, role) VALUES ($1, 'admin')")
        .bind(account_of(ELI))
        .execute(&pool)
        .await
        .unwrap();
    for full in [false, true] {
        let report = import(&app, &source, full).await;
        assert_eq!(
            counts(&report, "account_role")
                .notes
                .get("admin_wider_than_una"),
            Some(&1),
            "{report}"
        );
        assert!(who_holds(&pool).await.contains(&(ELI, "admin".to_owned())));
    }
}

/// An operator with no Studio role at all gets none here either, and is
/// counted, as is one with Operator alone; a moderator (level 7) is one
/// here. A site left with no permanent admin is counted.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_operator_without_studio_roles_gets_no_role(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "no_studio_row", None).await;
    source
        .run("DELETE FROM sys_std_roles_members WHERE account_id = 5")
        .await;
    source
        .run("UPDATE sys_accounts SET role = 3 WHERE id = 3")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 2 WHERE account_id = 1")
        .await;
    source
        .run(
            "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID)
             VALUES (4, 7, '2025-06-01 00:00:00', NULL, '', '')",
        )
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        notes(counts(&report, "account_role")),
        [
            ("level_on_account_profile", 1),
            ("no_permanent_admin", 1),
            ("operator_without_master", 3)
        ]
    );
    assert_eq!(
        who_holds(&pool).await,
        [
            (2, "premium".to_owned()),
            (3, "moderator".to_owned()),
            (4, "moderator".to_owned()),
        ]
    );
}

/// A UNA too old to have Studio roles gave every operator all of Studio:
/// each is `admin`, and the report says why.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn without_studio_roles_every_operator_is_admin(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "old_studio", Some("sys_std_roles")).await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        notes(counts(&report, "account_role")),
        [
            ("level_on_account_profile", 1),
            ("operator_without_studio_roles", 2)
        ]
    );
    assert_eq!(
        who_holds(&pool).await,
        [
            (1, "admin".to_owned()),
            (2, "premium".to_owned()),
            (3, "moderator".to_owned()),
            (5, "admin".to_owned()),
        ]
    );
}

/// Each profile holds its own level, with its own end: several profiles of
/// one account with the same level each hold the role, and the account's
/// other profiles hold nothing of it. A profile's level that UNA ends goes
/// from that profile alone, with `--full`.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn each_profile_holds_its_own_level(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "own_levels", None).await;
    // Brook's organizations: one premium until 2030, after his own until
    // 2099; the other a moderator with no end.
    source
        .run(
            "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID) VALUES
               (11, 9, '2025-06-01 00:00:00', '2030-01-01 00:00:00', '', ''),
               (12, 7, '2025-06-01 00:00:00', NULL, '', '')",
        )
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let brook = |placed: Vec<Placed>| {
        placed
            .into_iter()
            .filter(|h| h.0 == BROOK)
            .map(|h| (h.1, h.2, h.3))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        brook(placed_roles(&pool).await),
        [
            (Some(2), "premium".to_owned(), until("2099-01-01")),
            (Some(11), "premium".to_owned(), until("2030-01-01")),
            (Some(12), "moderator".to_owned(), None),
        ]
    );
    assert_eq!(counts(&report, "profile_role").imported, 4, "{report}");
    // Brook acting as his person is premium, not a moderator; as the
    // second organization a moderator, not premium.
    let roles = |profile: i64| {
        let app = &app;
        async move {
            una_identity::profile_roles(app.state(), una_core::Id::from_raw(profile))
                .await
                .unwrap()
        }
    };
    let person = roles(member(BROOK)).await;
    assert!(person.contains("premium") && !person.contains("moderator"));
    let second = roles(profile(12, 1_750_001_200)).await;
    assert!(second.contains("moderator") && !second.contains("premium"));

    // UNA ends the first organization's premium: a plain run leaves it, a
    // full run takes it from that organization alone.
    source
        .run("DELETE FROM sys_acl_levels_members WHERE IDMember = 11")
        .await;
    import(&app, &source.url(), false).await;
    assert_eq!(brook(placed_roles(&pool).await).len(), 3);
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "profile_role").removed, 1, "{report}");
    assert_eq!(
        brook(placed_roles(&pool).await),
        [
            (Some(2), "premium".to_owned(), until("2099-01-01")),
            (Some(12), "moderator".to_owned(), None),
        ]
    );
}

/// A run with `--full` takes away the roles the importer granted that UNA
/// no longer gives. A role an admin gave here, or gave again, stays; so
/// does the site's last permanent admin's. Other runs never take away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_full_run_takes_away_what_una_took_away(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "roles_gone", None).await;
    // Dana is a moderator too, to begin with.
    source
        .run(
            "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID)
             VALUES (4, 7, '2025-06-01 00:00:00', NULL, '', '')",
        )
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = account_of(ADA);
    // An admin here gives Brook's account moderator and gives Cyrus's
    // profile his again.
    sqlx::query(
        "INSERT INTO account_roles (account_id, role, granted_by) VALUES ($1, 'moderator', $2)",
    )
    .bind(account_of(BROOK))
    .bind(ada)
    .execute(&pool)
    .await
    .unwrap();
    una_acl::assign_profile_role(
        app.state().db(),
        una_core::Id::from_raw(member(CYRUS)),
        "moderator",
        None,
        Some(una_core::Id::from_raw(ada)),
    )
    .await
    .unwrap();
    // UNA takes away Brook's premium, Cyrus's and Dana's levels, and Ada's
    // Master.
    source
        .run("DELETE FROM sys_acl_levels_members WHERE IDMember IN (2, 3, 4)")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 2 WHERE account_id = 1")
        .await;
    let held = [
        (1, "admin".to_owned()),
        (2, "moderator".to_owned()),
        (2, "premium".to_owned()),
        (3, "moderator".to_owned()),
        (4, "moderator".to_owned()),
    ];
    let report = import(&app, &source.url(), false).await;
    assert_eq!(who_holds(&pool).await, held);
    assert_eq!(counts(&report, "account_role").removed, 0);
    assert_eq!(counts(&report, "profile_role").removed, 0);

    let report = import(&app, &source.url(), true).await;
    // Brook's premium and Dana's moderator, from their profiles.
    assert_eq!(counts(&report, "profile_role").removed, 2, "{report}");
    let roles = counts(&report, "account_role");
    assert_eq!(roles.removed, 0, "{report}");
    // Ada is the site's only permanent admin: she keeps it, for now.
    assert_eq!(roles.notes.get("last_admin_kept"), Some(&1), "{report}");
    assert_eq!(
        who_holds(&pool).await,
        [
            (1, "admin".to_owned()),
            (2, "moderator".to_owned()),
            (3, "moderator".to_owned()),
        ]
    );
    // Once the site has another, the next full run takes hers.
    sqlx::query(
        "INSERT INTO account_roles (account_id, role, granted_by) VALUES ($1, 'admin', $2)",
    )
    .bind(account_of(BROOK))
    .bind(ada)
    .execute(&pool)
    .await
    .unwrap();
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "account_role").removed, 1, "{report}");
    assert_eq!(
        who_holds(&pool).await,
        [
            (2, "admin".to_owned()),
            (2, "moderator".to_owned()),
            (3, "moderator".to_owned()),
        ]
    );
    // Nothing of the importer's is left to take away.
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "account_role").removed, 0, "{report}");
    let remembered: Vec<i64> = sqlx::query_scalar(
        "SELECT legacy_id FROM import_ids WHERE entity IN ('account_role', 'profile_role') ORDER BY legacy_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert!(remembered.is_empty(), "{remembered:?}");
}

/// A level query that fails fails the run, rather than importing nobody's
/// roles.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_failing_level_query_fails_the_run(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "broken_levels", None).await;
    // Only the level query reads `DateStarts`.
    source
        .alter("ALTER TABLE sys_acl_levels_members RENAME COLUMN DateStarts TO Starts")
        .await;
    let app = app(&pool).await;
    let options = Options {
        source: source.url(),
        full: false,
        files: None,
    };
    let failed = una_importer::run(app.state(), &options).await;
    let error = format!("{:#}", failed.expect_err("the run fails"));
    assert!(
        error.starts_with("reading UNA's membership levels") && error.contains("DateStarts"),
        "{error}"
    );
}

/// Gives a role to a member's person profile as `una admin grant-role
/// --profile` does: no account behind it.
async fn cli_grant(app: &TestApp, legacy: i64, role: &str) {
    una_acl::assign_profile_role(
        app.state().db(),
        una_core::Id::from_raw(member(legacy)),
        role,
        None,
        None,
    )
    .await
    .unwrap();
}

/// A role someone took away here isn't given again while UNA gives it, on
/// any kind of run.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_role_taken_away_here_stays_away(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    // An admin here makes Brook one and takes Ada's admin role.
    let ada = una_core::Id::from_raw(account_of(ADA));
    una_acl::assign_role(
        app.state().db(),
        una_core::Id::from_raw(account_of(BROOK)),
        "admin",
        None,
        Some(ada),
    )
    .await
    .unwrap();
    una_acl::revoke_role(app.state().db(), ada, "admin")
        .await
        .unwrap();
    for full in [false, true, false] {
        let report = import(&app, &source, full).await;
        assert_eq!(
            counts(&report, "account_role")
                .skipped
                .get("role_removed_in_una_rs"),
            Some(&1),
            "full: {full}: {report}"
        );
        assert_eq!(
            who_holds(&pool).await,
            [
                (2, "admin".to_owned()),
                (2, "premium".to_owned()),
                (3, "moderator".to_owned()),
            ],
            "full: {full}"
        );
    }
}

/// A row the importer didn't insert isn't its: a role given here (by
/// `una admin`, with no account behind it) that UNA gives too keeps its
/// end and survives UNA dropping it; and giving an imported role again here
/// takes it out of the importer's hands.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn roles_given_here_are_not_the_importers(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "cli_roles", None).await;
    source
        .run("DELETE FROM sys_acl_levels_members WHERE IDMember = 2")
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    // Brook is given premium here, with no end; then UNA gives it to him
    // until 2099.
    cli_grant(&app, BROOK, "premium").await;
    source
        .run(
            "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID)
             VALUES (2, 9, '2025-06-01 00:00:00', '2099-01-01 00:00:00', '', '')",
        )
        .await;
    // Cyrus's moderator role, the importer's, is given again here.
    cli_grant(&app, CYRUS, "moderator").await;
    // And UNA ends Cyrus's level in 2098.
    source
        .run("UPDATE sys_acl_levels_members SET DateExpires = '2098-01-01 00:00:00' WHERE IDMember = 3")
        .await;
    let ends = |pool: PgPool| async move {
        held_roles(&pool)
            .await
            .into_iter()
            .filter(|h| h.0 == BROOK || h.0 == CYRUS)
            .map(|h| (h.0, h.1, h.2))
            .collect::<Vec<_>>()
    };
    let theirs = vec![
        (BROOK, "premium".to_owned(), None),
        (CYRUS, "moderator".to_owned(), None),
    ];
    import(&app, &source.url(), false).await;
    assert_eq!(ends(pool.clone()).await, theirs);
    // UNA drops both: a full run leaves them.
    source
        .run("DELETE FROM sys_acl_levels_members WHERE IDMember IN (2, 3)")
        .await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "profile_role").removed, 0, "{report}");
    assert_eq!(ends(pool.clone()).await, theirs);
}

/// The importer doesn't suspend or delete the site's last permanent admin
/// when UNA locks or loses the account: it stays active and is counted,
/// until the site has another.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_importer_keeps_the_last_admins_account(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "last_account", None).await;
    let app = app(&pool).await;
    let status = || async {
        sqlx::query_scalar::<_, String>("SELECT status::text FROM accounts WHERE id = $1")
            .bind(account_of(ADA))
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    import(&app, &source.url(), false).await;
    // UNA locks Ada, the site's only admin here.
    source
        .run("UPDATE sys_accounts SET locked = 1, changed = changed + 1000 WHERE id = 1")
        .await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        counts(&report, "account").notes.get("last_admin_kept"),
        Some(&1),
        "{report}"
    );
    assert_eq!(status().await, "active");

    // UNA loses Ada's account: a full run keeps it, and remembers it.
    source.run("DELETE FROM sys_accounts WHERE id = 1").await;
    let report = import(&app, &source.url(), true).await;
    let accounts = counts(&report, "account");
    assert_eq!(accounts.notes.get("last_admin_kept"), Some(&1), "{report}");
    assert_eq!(accounts.removed, 0, "{report}");
    assert_eq!(status().await, "active");
    // Her admin role, which UNA no longer gives, stays too.
    assert_eq!(
        counts(&report, "account_role").notes.get("last_admin_kept"),
        Some(&1),
        "{report}"
    );

    // With another permanent admin and owner, the next full run deletes it.
    una_acl::assign_role(
        app.state().db(),
        una_core::Id::from_raw(account_of(BROOK)),
        "admin",
        None,
        Some(una_core::Id::from_raw(account_of(ADA))),
    )
    .await
    .unwrap();
    // And another owner, as Ada is the site's only one too.
    owner(&app, BROOK).await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "account").removed, 1, "{report}");
    assert_eq!(status().await, "deleted");
}

/// The same with UNA locking the account: suspended once the site has
/// another permanent admin and another owner.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_admin_is_suspended_once_another_exists(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "last_locked", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    source
        .run("UPDATE sys_accounts SET locked = 1, changed = changed + 1000 WHERE id = 1")
        .await;
    import(&app, &source.url(), false).await;
    una_acl::assign_role(
        app.state().db(),
        una_core::Id::from_raw(account_of(BROOK)),
        "admin",
        None,
        Some(una_core::Id::from_raw(account_of(ADA))),
    )
    .await
    .unwrap();
    // And another owner, as Ada is the site's only one too.
    owner(&app, BROOK).await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(
        counts(&report, "account").notes.get("last_admin_kept"),
        None
    );
    let status: String = sqlx::query_scalar("SELECT status::text FROM accounts WHERE id = $1")
        .bind(account_of(ADA))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "suspended");
}

/// A level counts as UNA counts it: begun (a queued paid level isn't in
/// effect), not ended (an end of zero has, as UNA compares it with now), on
/// an active profile of an account the site counts confirmed; and its end
/// runs on through rows of the same level that follow it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn levels_count_as_una_counts_them(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "levels_in_effect", None).await;
    for change in [
        // Dana: premium to 2030 and again to 2040, then a moderator level
        // queued for 2098.
        "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID) VALUES
           (4, 9, '2025-06-01 00:00:00', '2030-01-01 00:00:00', '', ''),
           (4, 9, '2030-01-01 00:00:00', '2040-01-01 00:00:00', '', ''),
           (4, 7, '2098-01-01 00:00:00', NULL, '', '')",
        // Ada's organization: premium ended at zero and at the epoch. Her
        // group, which nobody acts as: premium with no end.
        "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID) VALUES
           (7, 9, '2025-06-01 00:00:00', '0000-00-00 00:00:00', '', ''),
           (7, 9, '2025-07-01 00:00:00', '1970-01-01 00:00:00', '', ''),
           (8, 9, '2025-06-01 00:00:00', NULL, '', '')",
        // Flo's email isn't confirmed: her suspension still holds.
        "UPDATE sys_accounts SET email_confirmed = 0 WHERE id = 7",
        // Eli's profile waits for approval: his level doesn't count.
        "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID) VALUES
           (5, 7, '2025-06-01 00:00:00', NULL, '', '')",
        // Accounts count confirmed by their email alone: Cyrus isn't.
        "UPDATE sys_options SET value = 'email' WHERE name = 'sys_account_confirmation_type'",
    ] {
        source.run(change).await;
    }
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    assert_eq!(
        held_roles(&pool).await,
        [
            (1, "admin".to_owned(), None, false),
            (2, "premium".to_owned(), until("2099-01-01"), false),
            (4, "premium".to_owned(), until("2040-01-01"), false),
        ]
    );
    let flo: String = sqlx::query_scalar("SELECT status::text FROM profiles WHERE id = $1")
        .bind(profile(10, 1_750_000_700))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(flo, "suspended");
    // By phone: Cyrus is.
    source
        .run("UPDATE sys_options SET value = 'phone' WHERE name = 'sys_account_confirmation_type'")
        .await;
    import(&app, &source.url(), false).await;
    assert!(
        who_holds(&pool)
            .await
            .contains(&(CYRUS, "moderator".to_owned()))
    );
    // A site without the option asks for email, UNA's default.
    source
        .run("DELETE FROM sys_options WHERE name = 'sys_account_confirmation_type'")
        .await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "profile_role").removed, 1, "{report}");
    assert!(
        !who_holds(&pool)
            .await
            .contains(&(CYRUS, "moderator".to_owned()))
    );
}

/// Master is Studio role 1, as UNA has it: a role named `master` with
/// another id isn't, and the bit of role 1 is, whatever its name.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn master_is_role_1(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "master_id", None).await;
    source
        .run("UPDATE sys_std_roles SET id = 5 WHERE name = 'master'")
        .await;
    // Ada holds the role named `master` (now 5, bit 16) and Operator (2);
    // Eli role 1's bit.
    source
        .run("UPDATE sys_std_roles_members SET role = 18 WHERE account_id = 1")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 1 WHERE account_id = 5")
        .await;
    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    assert_eq!(
        notes(counts(&report, "account_role")),
        [
            ("level_on_account_profile", 1),
            ("operator_without_master", 1)
        ]
    );
    assert_eq!(
        who_holds(&pool)
            .await
            .into_iter()
            .filter(|h| h.1 == "admin")
            .collect::<Vec<_>>(),
        [(ELI, "admin".to_owned())]
    );
}

/// An account deleted here (`POST /me/delete`) is never written again,
/// whatever UNA's copy says: not made active, its email and UNA password
/// not brought back, its profiles left hidden. An admin's account, which
/// kept its roles, too.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_deleted_here_stays_deleted(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "deleted_here", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    // Brook, a member, deletes his account. So does Ada, the admin, once
    // Cyrus is another.
    una_acl::assign_role(
        app.state().db(),
        una_core::Id::from_raw(account_of(CYRUS)),
        "admin",
        None,
        Some(una_core::Id::from_raw(account_of(ADA))),
    )
    .await
    .unwrap();
    owner(&app, CYRUS).await;
    app.sync().await;
    for (email, password) in [
        ("brook@example.test", "battery staple"),
        ("ada@example.test", "correct horse"),
    ] {
        let auth = sign_in(&app, email, password).await;
        let deleted = app
            .post(
                "/api/v1/me/delete",
                &auth,
                serde_json::json!({ "current_password": password }),
            )
            .await;
        assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    }
    app.kernel.run_pending().await.unwrap();
    // UNA changes both, and makes Brook an operator with the editors' role.
    source
        .run("UPDATE sys_accounts SET changed = changed + 1000 WHERE id IN (1, 2)")
        .await;
    source
        .run("UPDATE sys_accounts SET role = role | 2 WHERE id = 2")
        .await;
    source
        .run("INSERT INTO sys_std_roles_members (account_id, role) VALUES (2, 4)")
        .await;
    let state = || async {
        sqlx::query_as::<_, (String, String)>(
            "SELECT status::text, email::text FROM accounts WHERE id = ANY($1) ORDER BY id",
        )
        .bind(vec![account_of(ADA), account_of(BROOK)])
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let before = state().await;
    assert!(before.iter().all(|s| s.0 == "deleted"), "{before:?}");
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        assert_eq!(
            counts(&report, "account").notes.get("deleted_here"),
            Some(&2),
            "full: {full}: {report}"
        );
        assert_eq!(state().await, before, "full: {full}");
        let held = studio_held(&pool).await;
        assert!(
            !held.iter().any(|(who, _)| *who == ADA || *who == BROOK),
            "full: {full}: {held:?}"
        );
        // Ada's two, and Brook's.
        assert_eq!(
            counts(&report, "account_studio_role")
                .skipped
                .get("deleted_in_una_rs"),
            Some(&3),
            "full: {full}: {report}"
        );
        let hidden: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT status::text FROM profiles WHERE account_id = ANY($1) AND kind <> 'group'",
        )
        .bind(vec![account_of(ADA), account_of(BROOK)])
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(hidden, ["suspended"], "full: {full}");
        for (email, password) in [
            ("brook@example.test", "battery staple"),
            ("ada@example.test", "correct horse"),
        ] {
            let login = app
                .post(
                    "/api/v1/auth/login",
                    &Auth::None,
                    serde_json::json!({ "email": email, "password": password, "client": "native" }),
                )
                .await;
            assert_eq!(
                login.status,
                StatusCode::UNAUTHORIZED,
                "{email}: {}",
                login.body
            );
        }
    }
}

/// The importer doesn't delete the site's last admin of any kind either:
/// an admin until next month whom UNA lost stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_last_temporary_admin_is_kept(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "last_temporary", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    sqlx::query(
        "UPDATE account_roles SET expires_at = now() + interval '30 days' WHERE account_id = $1",
    )
    .bind(account_of(ADA))
    .execute(&pool)
    .await
    .unwrap();
    source.run("DELETE FROM sys_accounts WHERE id = 1").await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(
        counts(&report, "account").notes.get("last_admin_kept"),
        Some(&1),
        "{report}"
    );
    let status: String = sqlx::query_scalar("SELECT status::text FROM accounts WHERE id = $1")
        .bind(account_of(ADA))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "active");
}

/// A record of what the importer granted that can't be read stops the
/// run, rather than disowning every role it gave that account.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unreadable_record_of_roles_fails_the_run(pool: PgPool) {
    let Some(source) = fixture() else {
        return;
    };
    let app = app(&pool).await;
    import(&app, &source, false).await;
    sqlx::query(
        "UPDATE import_ids SET written = '{\"roles\": 5}' WHERE entity = 'profile_role' AND legacy_id = 2",
    )
    .execute(&pool)
    .await
    .unwrap();
    let options = Options {
        source: source.clone(),
        full: true,
        files: None,
    };
    let failed = una_importer::run(app.state(), &options).await;
    let error = format!("{:#}", failed.expect_err("the run fails"));
    assert!(
        error.starts_with("reading what the importer granted UNA's profile 2"),
        "{error}"
    );
    // Brook's premium is as it was.
    assert!(
        who_holds(&pool)
            .await
            .contains(&(BROOK, "premium".to_owned()))
    );
}

/// Makes one of the fixture's accounts an owner here, as an owner would.
async fn owner(app: &TestApp, legacy: i64) {
    let mut tx = app.state().db().rw().begin().await.unwrap();
    una_acl::grant_studio_role_in(
        &mut tx,
        una_core::Id::from_raw(account_of(legacy)),
        "owner",
        None,
        Some(una_core::Id::from_raw(account_of(ADA))),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

/// The Studio roles accounts hold, by UNA's account id.
async fn studio_held(pool: &PgPool) -> Vec<(i64, String)> {
    sqlx::query_as(
        "SELECT i.legacy_id, r.role
         FROM account_studio_roles r JOIN import_ids i ON i.entity = 'account' AND i.id = r.account_id
         ORDER BY i.legacy_id, r.role",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// What a Studio role holds here.
async fn studio_role_holds(pool: &PgPool, role: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT permission FROM studio_role_permissions WHERE role = $1 ORDER BY permission",
    )
    .bind(role)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// UNA's Studio roles come never wider than UNA's: Master (Ada) is `owner`
/// as well as `admin`, UNA's `operator` the built-in `operator` and a role
/// the site made (`editors`) a Studio role of its name, each holding the
/// parts of Studio its actions name (`use mcp` has none here, counted). An
/// operator with no Studio role (Flo) gets none, counted. A second run
/// changes nothing; a `--full` run follows UNA, except where a role was
/// changed here, takes away the roles UNA took away, and keeps the site's
/// last owner. Nobody is emailed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_roles_come_as_una_gives_them(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "studio", None).await;
    // UNA's actions as its install has them, also in a fixture loaded
    // before it had them.
    source
        .alter(
            "CREATE TABLE IF NOT EXISTS sys_std_roles_actions (
               id int(11) unsigned NOT NULL AUTO_INCREMENT, name varchar(64) NOT NULL DEFAULT '',
               title varchar(255) NOT NULL DEFAULT '', description varchar(255) NOT NULL DEFAULT '',
               PRIMARY KEY (id))",
        )
        .await;
    source
        .alter(
            "CREATE TABLE IF NOT EXISTS sys_std_roles_actions2roles (
               role_id int(11) unsigned NOT NULL DEFAULT 0, action_id int(11) unsigned NOT NULL DEFAULT 0,
               PRIMARY KEY (role_id, action_id))",
        )
        .await;
    source.alter("DELETE FROM sys_std_roles_actions").await;
    source
        .alter("DELETE FROM sys_std_roles_actions2roles")
        .await;
    source
        .alter(
            "INSERT INTO sys_std_roles_actions (id, name, title, description) VALUES
               (1, 'manage roles', '', ''), (2, 'manage apps', '', ''), (3, 'use appearance', '', ''),
               (4, 'use structure', '', ''),
               (5, 'use content', '', ''), (6, 'use users', '', ''), (7, 'use configuration', '', ''),
               (8, 'use extensions', '', ''),
               (9, 'use integrations', '', ''), (10, 'use mcp', '', '')",
        )
        .await;
    source
        .alter(
            "INSERT INTO sys_std_roles_actions2roles (role_id, action_id) VALUES
               (1, 1), (1, 2), (1, 3), (1, 4), (1, 5), (1, 6), (1, 7), (1, 8), (1, 9), (1, 10),
               (2, 3), (2, 4), (2, 5), (2, 6), (2, 7), (2, 8), (2, 9), (2, 10), (3, 3), (3, 5)",
        )
        .await;
    source
        .alter(
            "INSERT IGNORE INTO sys_std_roles (id, name, title, description, active, `order`)
             VALUES (3, 'editors', 'Editors', '', 1, 3)",
        )
        .await;
    // Cyrus is an operator with the editors' role, Flo one with none.
    source
        .run("UPDATE sys_accounts SET role = role | 2 WHERE id IN (3, 7)")
        .await;
    source
        .alter("REPLACE INTO sys_std_roles_members (account_id, role) VALUES (3, 4)")
        .await;

    let app = app(&pool).await;
    let report = import(&app, &source.url(), false).await;
    let held = |pairs: &[(i64, &str)]| -> Vec<(i64, String)> {
        pairs.iter().map(|(a, r)| (*a, (*r).to_owned())).collect()
    };
    assert_eq!(
        studio_held(&pool).await,
        held(&[
            (1, "operator"),
            (1, "owner"),
            (3, "editors"),
            (5, "operator")
        ])
    );
    assert!(who_holds(&pool).await.contains(&(1, "admin".to_owned())));
    assert_eq!(
        studio_role_holds(&pool, "editors").await,
        ["studio.appearance", "studio.content"]
    );
    assert_eq!(studio_role_holds(&pool, "operator").await.len(), 7);
    let roles = counts(&report, "studio_role");
    assert_eq!((roles.read, roles.imported), (2, 1));
    assert_eq!(notes(roles), [("studio_action_unmapped", 2)]);
    let grants = counts(&report, "account_studio_role");
    assert_eq!((grants.read, grants.imported, grants.removed), (4, 4, 0));
    assert_eq!(
        notes(grants),
        [("operator_without_studio_role", 1), ("owner_given", 1)]
    );
    let title: String = sqlx::query_scalar("SELECT title FROM studio_roles WHERE key = 'editors'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(title, "Editors");

    // Again, nothing changes.
    let again = import(&app, &source.url(), false).await;
    assert_eq!(counts(&again, "studio_role").imported, 0);
    let grants = counts(&again, "account_studio_role");
    assert_eq!((grants.imported, grants.removed), (0, 0));

    // UNA takes appearance from the editors and Cyrus's role from him, and
    // makes Eli a Master; it narrows its operator, which una-rs narrowed
    // its own way meanwhile.
    source
        .run("DELETE FROM sys_std_roles_actions2roles WHERE role_id = 3 AND action_id = 3")
        .await;
    source
        .run("DELETE FROM sys_std_roles_actions2roles WHERE role_id = 2 AND action_id = 6")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 0 WHERE account_id = 3")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 3 WHERE account_id = 5")
        .await;
    sqlx::query(
        "DELETE FROM studio_role_permissions WHERE role = 'operator' AND permission = 'studio.integrations'",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let full = import(&app, &source.url(), true).await;
    assert_eq!(
        studio_held(&pool).await,
        held(&[(1, "operator"), (1, "owner"), (5, "operator"), (5, "owner")])
    );
    assert_eq!(
        studio_role_holds(&pool, "editors").await,
        ["studio.content"]
    );
    let operator = studio_role_holds(&pool, "operator").await;
    assert!(
        operator.contains(&"studio.users".to_owned()),
        "{operator:?}"
    );
    assert!(!operator.contains(&"studio.integrations".to_owned()));
    let roles = counts(&full, "studio_role");
    assert!(
        notes(roles).contains(&("studio_role_changed_in_una_rs", 1)),
        "{roles:?}"
    );
    let grants = counts(&full, "account_studio_role");
    assert_eq!((grants.imported, grants.removed), (1, 1));

    // UNA takes Master from both: one stays, the site's last owner.
    source
        .run("UPDATE sys_std_roles_members SET role = 2 WHERE account_id IN (1, 5)")
        .await;
    let full = import(&app, &source.url(), true).await;
    let owners: Vec<i64> = studio_held(&pool)
        .await
        .into_iter()
        .filter(|(_, role)| role == "owner")
        .map(|(account, _)| account)
        .collect();
    assert_eq!(owners, [5]);
    let grants = counts(&full, "account_studio_role");
    assert!(
        notes(grants).contains(&("last_owner_kept", 1)),
        "{grants:?}"
    );
    assert!(notes(grants).contains(&("owner_taken", 1)), "{grants:?}");
    let owner_mail = app
        .emails()
        .await
        .into_iter()
        .filter(|e| e.subject.contains("an owner of"))
        .count();
    assert_eq!(owner_mail, 0);
}

/// The owners of a site, by UNA's account id.
async fn studio_owners(pool: &PgPool) -> Vec<i64> {
    studio_held(pool)
        .await
        .into_iter()
        .filter(|(_, role)| role == "owner")
        .map(|(account, _)| account)
        .collect()
}

/// An owner UNA locks doesn't count: when UNA moves Master from the site's
/// only active owner to an account it has locked, a `--full` run gives the
/// locked one `owner` and keeps it for the active one too, the site's last
/// owner it can rely on. Each change of the owners is in the audit log.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_locked_master_doesnt_replace_the_last_owner(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "locked_master", None).await;
    // Eli is Master, Ada an operator.
    source
        .run("UPDATE sys_std_roles_members SET role = 2 WHERE account_id = 1")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 3 WHERE account_id = 5")
        .await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    assert_eq!(studio_owners(&pool).await, [ELI]);

    // UNA makes Ada Master in Eli's place, and locks her.
    source
        .run("UPDATE sys_std_roles_members SET role = 3 WHERE account_id = 1")
        .await;
    source
        .run("UPDATE sys_std_roles_members SET role = 2 WHERE account_id = 5")
        .await;
    source
        .run("UPDATE sys_accounts SET locked = 1, changed = changed + 1000 WHERE id = 1")
        .await;
    let report = import(&app, &source.url(), true).await;
    let status: String = sqlx::query_scalar("SELECT status::text FROM accounts WHERE id = $1")
        .bind(account_of(ADA))
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "suspended");
    assert_eq!(studio_owners(&pool).await, [ADA, ELI]);
    let grants = counts(&report, "account_studio_role");
    assert!(
        notes(grants).contains(&("last_owner_kept", 1)),
        "{grants:?}"
    );
    assert!(notes(grants).contains(&("owner_given", 1)), "{grants:?}");
    let audited: Vec<(String, String)> = sqlx::query_as(
        "SELECT action, target FROM admin_audit
         WHERE action LIKE 'studio_role.%' AND details->>'by' = 'import' ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        audited,
        [
            ("studio_role.grant".to_owned(), account_of(ELI).to_string()),
            ("studio_role.grant".to_owned(), account_of(ADA).to_string()),
        ]
    );
}

/// A Studio role of UNA's role's name that the site made itself is the
/// site's: while it holds more than UNA's role, UNA's holders don't get it
/// (`studio_role_not_ours_not_granted`) and what it holds stays; once it
/// holds no more, they do.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_wider_role_of_the_same_name_is_not_given(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "site_editors", None).await;
    // Cyrus is an operator with UNA's editors' role (appearance, content).
    source
        .run("UPDATE sys_accounts SET role = role | 2 WHERE id = 3")
        .await;
    source
        .run("INSERT INTO sys_std_roles_members (account_id, role) VALUES (3, 4)")
        .await;
    let app = app(&pool).await;
    // The site has its own `editors`, managing Studio roles and settings.
    let mut tx = app.state().db().rw().begin().await.unwrap();
    app.state()
        .ext::<una_acl::Acl>()
        .create_studio_role_in(
            &mut tx,
            "editors",
            &una_acl::StudioRoleProps {
                title: "Editors".into(),
                ..Default::default()
            },
            &["studio.roles", "studio.configuration"]
                .map(str::to_owned)
                .into(),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    app.state()
        .ext::<una_acl::Acl>()
        .reload(app.state().db())
        .await
        .unwrap();

    let report = import(&app, &source.url(), false).await;
    assert!(
        !studio_held(&pool)
            .await
            .contains(&(CYRUS, "editors".to_owned()))
    );
    assert_eq!(
        studio_role_holds(&pool, "editors").await,
        ["studio.configuration", "studio.roles"]
    );
    let roles = counts(&report, "studio_role");
    assert_eq!(
        roles.skipped.get("studio_role_not_ours_not_granted"),
        Some(&1),
        "{roles:?}"
    );

    // The site narrows it to content, which UNA's role holds: Cyrus gets it,
    // and it stays as the site made it.
    sqlx::query(
        "DELETE FROM studio_role_permissions WHERE role = 'editors' AND permission <> 'studio.roles'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE studio_role_permissions SET permission = 'studio.content' WHERE role = 'editors'",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    import(&app, &source.url(), false).await;
    assert!(
        studio_held(&pool)
            .await
            .contains(&(CYRUS, "editors".to_owned()))
    );
    assert_eq!(
        studio_role_holds(&pool, "editors").await,
        ["studio.content"]
    );
}

/// The importer doesn't suspend or delete the site's only owner when UNA
/// locks or loses the account, also when the site has another admin: it
/// stays active (`last_owner_kept`) until the site has another owner.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_importer_keeps_the_last_owners_account(pool: PgPool) {
    let Some(fixture) = fixture() else {
        return;
    };
    let source = Scratch::new(&fixture, "last_owner_account", None).await;
    let app = app(&pool).await;
    let status = || async {
        sqlx::query_scalar::<_, String>("SELECT status::text FROM accounts WHERE id = $1")
            .bind(account_of(ADA))
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    // UNA's operator Eli isn't Master: Ada is the site's only owner.
    import(&app, &source.url(), false).await;
    assert_eq!(studio_owners(&pool).await, [ADA]);
    // Brook is a permanent admin too, so Ada isn't the last admin.
    una_acl::assign_role(
        app.state().db(),
        una_core::Id::from_raw(account_of(BROOK)),
        "admin",
        None,
        Some(una_core::Id::from_raw(account_of(ADA))),
    )
    .await
    .unwrap();

    // UNA locks Ada.
    source
        .run("UPDATE sys_accounts SET locked = 1, changed = changed + 1000 WHERE id = 1")
        .await;
    let report = import(&app, &source.url(), false).await;
    let accounts = counts(&report, "account");
    assert_eq!(accounts.notes.get("last_owner_kept"), Some(&1), "{report}");
    assert_eq!(accounts.notes.get("last_admin_kept"), None, "{report}");
    assert_eq!(status().await, "active");

    // UNA loses Ada's account: a full run keeps it.
    source.run("DELETE FROM sys_accounts WHERE id = 1").await;
    let report = import(&app, &source.url(), true).await;
    let accounts = counts(&report, "account");
    assert_eq!(accounts.notes.get("last_owner_kept"), Some(&1), "{report}");
    assert_eq!(accounts.removed, 0, "{report}");
    assert_eq!(status().await, "active");
    assert_eq!(studio_owners(&pool).await, [ADA]);

    // With another owner, the next full run deletes it.
    owner(&app, BROOK).await;
    let report = import(&app, &source.url(), true).await;
    assert_eq!(counts(&report, "account").removed, 1, "{report}");
    assert_eq!(status().await, "deleted");
}

/// What a site may lack: a module never installed has no tables at all.
const OPTIONAL_MODULES: [&str; 13] = [
    "bx_albums",
    "bx_convos",
    "bx_events",
    "bx_files",
    "bx_forum",
    "bx_groups",
    "bx_inv",
    "bx_messenger",
    "bx_notifications",
    "bx_organizations",
    "bx_photos",
    "bx_posts",
    "bx_videos",
];

/// Imports a copy of the fixture without the tables of `modules`, once and
/// in full, and holds every row that is left to being here or explained.
async fn imports_without(pool: &PgPool, test: &str, modules: &[&str]) {
    let Some(fixture) = fixture() else { return };
    let app = app(pool).await;
    let source = Scratch::without(&fixture, test, modules).await;
    // Nor has it profiles of theirs.
    for module in modules {
        source
            .alter(&format!("DELETE FROM sys_profiles WHERE type = '{module}'"))
            .await;
    }
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        for kind in ["account", "profile", "feed_post"] {
            assert!(counts(&report, kind).imported_total > 0, "{kind}: {report}");
        }
        // Polls are in a table of each module's: the one a site lacks
        // doesn't hide the others'.
        assert!(counts(&report, "poll").source_total > 0, "{report}");
        balanced(&report);
        // As `every_row_is_imported_or_explained` holds a whole site to.
        for (name, c) in report.entities.iter().filter(|(_, c)| c.source_total > 0) {
            let here = c.imported_total + c.skipped.values().sum::<u64>() as i64;
            assert_eq!(here, c.source_total, "{name}, full {full}: {c:?}");
        }
    }
}

/// A small site: people and a timeline, and nothing else installed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_of_people_and_a_timeline_is_imported(pool: PgPool) {
    imports_without(&pool, "small_site", &OPTIONAL_MODULES).await;
}

/// Any one of the modules may be the one a site never installed.
macro_rules! without_a_module {
    ($($test:ident: $module:literal,)*) => {
        $(
            #[sqlx::test(migrator = "una_db::MIGRATOR")]
            async fn $test(pool: PgPool) {
                assert!(OPTIONAL_MODULES.contains(&$module));
                imports_without(&pool, stringify!($test), &[$module]).await;
            }
        )*
    };
}

without_a_module! {
    without_albums: "bx_albums",
    without_convos: "bx_convos",
    without_events: "bx_events",
    without_files: "bx_files",
    without_forum: "bx_forum",
    without_groups: "bx_groups",
    without_invites: "bx_inv",
    without_messenger: "bx_messenger",
    without_notifications: "bx_notifications",
    without_organizations: "bx_organizations",
    without_photos: "bx_photos",
    without_posts: "bx_posts",
    without_videos: "bx_videos",
}

/// A table that is gone though its rows were brought isn't a module never
/// installed: a full run says so and deletes none of them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_table_that_vanished_deletes_nothing(pool: PgPool) {
    let Some(fixture) = fixture() else { return };
    let app = app(&pool).await;
    let source = Scratch::new(&fixture, "vanished", None).await;
    import(&app, &source.url(), false).await;
    let shown = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM content WHERE kind = 'post' AND state = 'published'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = shown().await;
    assert!(before > 0);
    source.alter("DROP TABLE bx_posts_posts").await;
    let options = Options {
        source: source.url(),
        full: true,
        files: None,
    };
    let refused = una_importer::run(app.state(), &options).await.unwrap_err();
    assert!(format!("{refused:#}").contains("`post`"), "{refused:#}");
    assert_eq!(shown().await, before);
}

/// A source table that can't be read stops the run. Taken for an empty one,
/// it would delete what was brought from it, make a group's admins members,
/// and open the categories UNA shows some people alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_table_that_cannot_be_read_changes_nothing(pool: PgPool) {
    let Some(fixture) = fixture() else { return };
    let app = app(&pool).await;
    let source = Scratch::new(&fixture, "unreadable", None).await;
    import(&app, &source.url(), false).await;
    let held = || async {
        sqlx::query_as::<_, (i64, i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM polls),
                    (SELECT count(*) FROM group_members WHERE role IN ('admin', 'moderator')),
                    (SELECT count(*) FROM discussion_categories WHERE visible_to IS NOT NULL),
                    (SELECT count(*) FROM poll_votes)",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = held().await;
    assert!(
        before.0 > 0 && before.1 > 0 && before.2 > 0 && before.3 > 0,
        "{before:?}"
    );
    for (table, column) in [
        ("bx_groups_admins", "role"),
        ("bx_forum_categories", "visible_for_levels"),
        ("bx_forum_polls", "text"),
        ("bx_forum_polls_answers", "title"),
        ("bx_forum_polls_answers_votes_track", "author_id"),
        ("bx_forum_links2content", "content_id"),
        ("sys_seo_links", "uri"),
    ] {
        source
            .alter(&format!(
                "ALTER TABLE {table} RENAME COLUMN `{column}` TO `was_{column}`"
            ))
            .await;
        for full in [false, true] {
            let options = Options {
                source: source.url(),
                full,
                files: None,
            };
            let refused = una_importer::run(app.state(), &options).await;
            assert!(refused.is_err(), "{table}, full {full}");
            assert_eq!(held().await, before, "{table}, full {full}");
        }
        source
            .alter(&format!(
                "ALTER TABLE {table} RENAME COLUMN `was_{column}` TO `{column}`"
            ))
            .await;
    }
    // Nor does one that is gone, though polls of it were brought.
    source.alter("DROP TABLE bx_forum_polls").await;
    let options = Options {
        source: source.url(),
        full: true,
        files: None,
    };
    let refused = una_importer::run(app.state(), &options).await.unwrap_err();
    assert!(
        format!("{refused:#}").contains("bx_forum_polls"),
        "{refused:#}"
    );
    assert_eq!(held().await, before);
}

/// Invitations and requests for one, from the tables UNA had before 15,
/// which gave a code a `multi`, and since.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn invitations_come_from_every_version(pool: PgPool) {
    let Some(fixture) = fixture() else { return };
    let app = app(&pool).await;
    let source = Scratch::new(&fixture, "invitations", None).await;
    for table in [
        "CREATE TABLE bx_inv_invites (
             id int(11) NOT NULL auto_increment PRIMARY KEY,
             account_id int(11) NOT NULL,
             profile_id int(11) NOT NULL,
             `key` varchar(128) NOT NULL,
             redirect varchar(255) NOT NULL DEFAULT '',
             email varchar(128) NOT NULL,
             date int(11) NOT NULL DEFAULT 0,
             date_seen int(11) DEFAULT NULL,
             date_joined int(11) DEFAULT NULL,
             joined_account_id int(11) DEFAULT NULL,
             request_id int(11) DEFAULT NULL)",
        "CREATE TABLE bx_inv_requests (
             id int(11) NOT NULL auto_increment PRIMARY KEY,
             name varchar(255) NOT NULL,
             email varchar(128) NOT NULL,
             text text NOT NULL,
             nip int(11) unsigned NOT NULL DEFAULT 0,
             date int(11) NOT NULL DEFAULT 0,
             status tinyint(4) DEFAULT 0)",
    ] {
        source.alter(table).await;
    }
    source
        .run(
            "INSERT INTO bx_inv_requests (id, name, email, text, date, status) VALUES
                 (1, 'Gale', 'gale@una.example', 'Let me in, please.', 1750005000, 1),
                 (2, 'Hana', 'hana@una.example', '', 1750005100, 0)",
        )
        .await;
    source
        .run(
            "INSERT INTO bx_inv_invites (id, account_id, profile_id, `key`, email, date, request_id) VALUES
                 (1, 1, 1, 'code-one', 'iris@una.example', 1750005000, NULL),
                 (2, 0, 0, 'code-two', 'gale@una.example', 1750005050, 1),
                 (3, 1, 1, '', 'nocode@una.example', 1750005060, NULL)",
        )
        .await;
    let held = |report: &Report, invites: i64| {
        let c = counts(report, "invite");
        assert_eq!(
            (c.source_total, c.imported_total),
            (invites + 1, invites),
            "{report}"
        );
        let c = counts(report, "invite_request");
        assert_eq!((c.source_total, c.imported_total), (2, 2), "{report}");
    };
    let report = import(&app, &source.url(), false).await;
    held(&report, 2);
    assert_eq!(counts(&report, "invite").skipped["no_code"], 1, "{report}");
    let approved: Vec<(String, bool)> = sqlx::query_as(
        "SELECT status::text, invite_id IS NOT NULL FROM invite_requests ORDER BY created_at",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        approved,
        [("approved".to_owned(), true), ("pending".to_owned(), false)]
    );

    // A run that stopped after the invitations, one of which is deleted since,
    // goes on with the requests.
    for sql in [
        "DELETE FROM invites WHERE id = (SELECT invite_id FROM invite_requests WHERE invite_id IS NOT NULL)",
        "DELETE FROM import_marks WHERE entity = 'bx_inv_requests:id'",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    import(&app, &source.url(), false).await;
    let led: i64 = sqlx::query_scalar("SELECT count(invite_id) FROM invite_requests")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(led, 0);

    // The site moves to UNA 15 and makes a link anyone may use.
    source
        .alter("ALTER TABLE bx_inv_invites ADD multi tinyint(4) DEFAULT 0 AFTER `key`, DROP COLUMN redirect")
        .await;
    source
        .run(
            "INSERT INTO bx_inv_invites (id, account_id, profile_id, `key`, multi, email, date)
             VALUES (4, 1, 1, 'code-four', 1, '', 1750005070)",
        )
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        held(&report, 3);
        assert_eq!(
            counts(&report, "invite").notes["shared_link_now_single_use"],
            1,
            "{report}"
        );
    }
}

/// What is lost of these kinds shows: here, and left out for a reason, come
/// to UNA's number on every run that reads everything, a second one too.
/// UNA's number is what was read for those that aren't rows of its by
/// themselves (roles in a mask, fields' values and labels, list values).
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_loss_of_any_kind_shows(pool: PgPool) {
    let Some(fixture) = fixture() else { return };
    let app = app(&pool).await;
    let source = Scratch::new(&fixture, "losses", None).await;
    // A vote and a link given twice, a link without its page, a question a
    // group asked that nobody has answered, a page of no layout with a
    // block, and a role with no name an operator holds.
    for sql in [
        "INSERT INTO bx_forum_polls_answers_votes_track (object_id, author_id, date)
         SELECT object_id, author_id, date FROM bx_forum_polls_answers_votes_track LIMIT 1",
        "INSERT INTO bx_posts_links (id, profile_id, media_id, url, title, text, added)
         SELECT 901, profile_id, media_id, url, title, text, added FROM bx_posts_links LIMIT 1",
        "INSERT INTO bx_posts_links2content (id, content_id, link_id)
         SELECT 901, j.content_id, 901 FROM bx_posts_links2content j
         JOIN bx_posts_links l ON l.id = j.link_id ORDER BY l.id LIMIT 1",
        "INSERT INTO bx_posts_links2content (id, content_id, link_id) VALUES (902, 1, 999)",
        "INSERT INTO bx_groups_fans (initiator, content, mutual, added) VALUES (8, 4, 0, 1750004400)",
        "INSERT INTO sys_std_roles (id, name, title) VALUES (20, '9', 'Nine')",
        "UPDATE sys_std_roles_members SET role = role | (1 << 19) | 4",
    ] {
        source.run(sql).await;
    }
    source
        .copy_page("custom_nowhere", "layout_id", "9999")
        .await;
    // A date no calendar has, which is no value, and a column whose type
    // isn't read.
    source
        .alter(
            "SET SESSION sql_mode = '';
             UPDATE bx_persons_data SET birthday = '0000-00-00' WHERE id = 1;
             ALTER TABLE bx_persons_data MODIFY boat_length DECIMAL(10, 2) NOT NULL DEFAULT 0",
        )
        .await;
    let held = |report: &Report, name: &str| {
        for kind in COUNTED {
            let c = counts(report, kind);
            assert!(c.source_total > 0, "{kind}, {name}: {c:?}");
            let accounted = c.imported_total + c.skipped.values().sum::<u64>() as i64;
            assert_eq!(accounted, c.source_total, "{kind}, {name}: {c:?}");
        }
    };
    let report = import(&app, &source.url(), false).await;
    held(&report, "first");
    for (kind, reason) in [
        ("poll_vote", "already_voted"),
        ("link", "same_link"),
        ("link", "not_a_web_address"),
        ("group_member", "invited_by_group"),
        ("page_block", "page_not_brought"),
        ("studio_role", "unnamed"),
        ("account_studio_role", "role_not_brought"),
        ("field_value", "unreadable"),
    ] {
        assert!(
            counts(&report, kind).skipped.contains_key(reason),
            "{kind}, {reason}: {report}"
        );
    }
    held(&import(&app, &source.url(), true).await, "full");
    held(&import(&app, &source.url(), true).await, "full again");

    // A block an admin took off a page here is left out, not here.
    let blocks: i64 = sqlx::query_scalar(
        "WITH gone AS (DELETE FROM page_blocks WHERE id = (
             SELECT b.id FROM page_blocks b JOIN import_ids i ON i.entity = 'page' AND i.id = b.page_id
             ORDER BY b.id LIMIT 1) RETURNING 1)
         SELECT count(*) FROM gone",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(blocks, 1);
    let changed = import(&app, &source.url(), true).await;
    held(&changed, "a block gone");
    assert_eq!(
        counts(&changed, "page_block")
            .skipped
            .get("changed_in_una_rs"),
        Some(&1),
        "{changed}"
    );

    // A vote and a link that go missing here come up short on the next run,
    // which doesn't read them again.
    let whole = import(&app, &source.url(), false).await;
    for (kind, table) in [("poll_vote", "poll_votes"), ("link", "content_links")] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "DELETE FROM {table} WHERE ctid = (SELECT min(ctid) FROM {table})"
        )))
        .execute(&pool)
        .await
        .unwrap();
        let short = import(&app, &source.url(), false).await;
        assert_eq!(
            counts(&short, kind).imported_total,
            counts(&whole, kind).imported_total - 1,
            "{kind}"
        );
    }
}

/// A member deleted here has no choices of what to be told of: what they
/// change in UNA afterwards brings none back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_members_choices_are_not_brought(pool: PgPool) {
    let Some(fixture) = fixture() else { return };
    let source = Scratch::new(&fixture, "deleted_choices", None).await;
    let app = app(&pool).await;
    import(&app, &source.url(), false).await;
    let ada = profile(ADA, 1_750_000_000);
    let held = || async {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT (SELECT count(*) FROM notification_prefs WHERE profile_id = $1),
                    (SELECT count(*) FROM import_ids WHERE entity = 'notification_pref' AND id = $1)",
        )
        .bind(ada)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = held().await;
    assert!(before.0 > 0 && before.1 > 0, "{before:?}");
    // As `POST /me/delete` and its cleanup leave an account.
    sqlx::query("UPDATE accounts SET status = 'deleted' WHERE id = $1")
        .bind(account_of(ADA))
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM notification_prefs WHERE profile_id = $1")
        .bind(ada)
        .execute(&pool)
        .await
        .unwrap();
    // Ada switches push about reposts on in UNA, which is off by default.
    source
        .run("INSERT INTO bx_notifications_settings2users (user_id, setting_id, active) VALUES (1, 45, 1)")
        .await;
    for full in [false, true] {
        let report = import(&app, &source.url(), full).await;
        assert_eq!(held().await, (0, 0), "full {full}: {report}");
        assert_eq!(
            report.notification_settings.choices_left_out["deleted_in_una_rs"], 5,
            "full {full}: {report}"
        );
    }
}

/// A picture the importer replaces, or removes once UNA has none, stays
/// while anything else of the site shows it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_replaced_picture_something_else_shows_stays(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "held", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    sqlx::query(
        "INSERT INTO site_images (slot, media_id)
         SELECT 'cover', avatar_media_id FROM profiles WHERE id = $1
         UNION ALL SELECT 'logo', cover_media_id FROM profiles WHERE id = $1",
    )
    .bind(member(BROOK))
    .execute(&pool)
    .await
    .unwrap();
    for change in [
        "INSERT INTO bx_persons_pictures (id, profile_id, remote_id, path, file_name, mime_type, ext, size, dimensions, added, modified, private) VALUES
           (11, 2, 'personpic0011', 'a/b/ada-cover.png', 'brook-new.jpg', 'image/jpeg', 'jpg', 96, '48x16', 1751000020, 1751000020, 0)",
        "UPDATE bx_persons_data SET picture = 11, cover = 0 WHERE id = 2",
    ] {
        source.run(change).await;
    }
    import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(
        picture_of(&pool, member(BROOK), "avatar_media_id")
            .await
            .as_deref(),
        Some("brook-new.jpg")
    );
    assert_eq!(
        picture_of(&pool, member(BROOK), "cover_media_id").await,
        None
    );
    let expiring: Vec<bool> = sqlx::query_scalar(
        "SELECT m.expires_at IS NOT NULL FROM site_images s JOIN media m ON m.id = s.media_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(expiring, [false, false]);
}

/// A member who deleted their account gets no picture from UNA: not one
/// back that the deletion let go, nor one the import hadn't brought yet.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_members_pictures_are_not_brought(pool: PgPool) {
    let Some((source, files)) = fixture_files() else {
        return;
    };
    let app = app(&pool).await;
    // The files come with a later run than the members.
    import_from(&app, &source, false, None).await;
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let gone = app
        .post(
            "/api/v1/me/delete",
            &brook,
            serde_json::json!({ "current_password": "battery staple" }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    for full in [false, true] {
        let report = import_from(&app, &source, full, Some(&files)).await;
        for column in ["avatar_media_id", "cover_media_id"] {
            assert_eq!(picture_of(&pool, member(BROOK), column).await, None);
        }
        assert!(
            counts(&report, "profile_picture").skipped["deleted_in_una_rs"] >= 1,
            "{report}"
        );
    }
    assert!(
        picture_of(&pool, member(ADA), "avatar_media_id")
            .await
            .is_some()
    );
}

/// An account UNA no longer has is deleted by a full run, and the pictures
/// its member set in una-rs, which the importer never brought, go with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_una_dropped_takes_its_own_pictures(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "dropped_pictures", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let png = std::fs::read(files.join("bx_photos_photos/a/b/lighthouse.png")).unwrap();
    let mine = app.upload(&brook, "mine.png", &png).await;
    let set = app
        .put(
            &format!("/api/v1/profiles/{}/avatar", member(BROOK)),
            &brook,
            serde_json::json!({ "media_id": mine.body["id"] }),
        )
        .await;
    assert_eq!(set.status, StatusCode::OK, "{}", set.body);
    let expiring = async || -> bool {
        sqlx::query_scalar(
            "SELECT expires_at IS NOT NULL FROM media WHERE original_name = 'mine.png'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    assert!(!expiring().await);

    source.run("DELETE FROM sys_accounts WHERE id = 2").await;
    source
        .run("DELETE FROM sys_profiles WHERE account_id = 2 AND type <> 'bx_groups'")
        .await;
    import_from(&app, &source.url(), true, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    for column in ["avatar_media_id", "cover_media_id"] {
        assert_eq!(picture_of(&pool, member(BROOK), column).await, None);
    }
    assert!(expiring().await);
    // Ada is still there, with hers.
    assert!(
        picture_of(&pool, member(ADA), "avatar_media_id")
            .await
            .is_some()
    );
}

/// How many rows each table of what a deletion takes has of `profile`:
/// its fields, ties, memberships, roles and marks.
async fn holdings(pool: &PgPool, profile: i64) -> Vec<(&'static str, i64)> {
    let mut found = Vec::new();
    for (what, sql) in [
        (
            "fields",
            "SELECT count(*) FROM profile_field_values WHERE profile_id = $1",
        ),
        (
            "follows",
            "SELECT count(*) FROM follows WHERE follower_id = $1 OR followee_id = $1",
        ),
        (
            "friendships",
            "SELECT count(*) FROM friendships WHERE a_id = $1 OR b_id = $1",
        ),
        (
            "friend requests",
            "SELECT count(*) FROM friend_requests WHERE from_id = $1 OR to_id = $1",
        ),
        ("mutes", "SELECT count(*) FROM mutes WHERE muter_id = $1"),
        (
            "memberships",
            "SELECT count(*) FROM group_members WHERE profile_id = $1 AND role <> 'owner'",
        ),
        (
            "roles",
            "SELECT count(*) FROM profile_roles WHERE profile_id = $1",
        ),
        (
            "reactions",
            "SELECT count(*) FROM reactions WHERE profile_id = $1",
        ),
        ("votes", "SELECT count(*) FROM votes WHERE profile_id = $1"),
        (
            "favorites",
            "SELECT count(*) FROM favorites WHERE profile_id = $1",
        ),
        (
            "poll votes",
            "SELECT count(*) FROM poll_votes WHERE profile_id = $1",
        ),
        (
            "message reactions",
            "SELECT count(*) FROM message_reactions WHERE profile_id = $1",
        ),
        (
            "saved messages",
            "SELECT count(*) FROM message_saves WHERE profile_id = $1",
        ),
        (
            "pictures",
            "SELECT count(*) FROM profiles
             WHERE id = $1 AND (avatar_media_id IS NOT NULL OR cover_media_id IS NOT NULL)",
        ),
    ] {
        let n: i64 = sqlx::query_scalar(sql)
            .bind(profile)
            .fetch_one(pool)
            .await
            .unwrap();
        if n > 0 {
            found.push((what, n));
        }
    }
    found
}

async fn profile_status(pool: &PgPool, profile: i64) -> String {
    sqlx::query_scalar("SELECT status::text FROM profiles WHERE id = $1")
        .bind(profile)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// What UNA's member does in [`busy_in_una`]: whom they tie themselves to
/// and what they mark. Two that share no pair, as the importer keeps a pair
/// it brought before as una-rs has it.
struct Busy {
    /// The first of the ids the rows take.
    base: i64,
    friend: i64,
    asked: i64,
    asked_by: i64,
    group: i64,
    post: i64,
    discussion: i64,
    jots: [i64; 2],
}

const BUSY: Busy = Busy {
    base: 500,
    friend: ELI,
    asked: FLO,
    asked_by: DANA,
    group: 8,
    post: 2,
    discussion: 1,
    jots: [3, 7],
};
const BUSIER: Busy = Busy {
    base: 600,
    friend: CYRUS,
    asked: DANA,
    asked_by: FLO,
    group: 9,
    post: 3,
    discussion: 2,
    jots: [5, 8],
};

/// UNA's member `who` marks, joins and befriends more: rows no import has
/// read.
async fn busy_in_una(source: &Scratch, who: i64, busy: &Busy) {
    let Busy {
        base,
        friend,
        asked,
        asked_by,
        group,
        post,
        discussion,
        jots: [reacted, saved],
    } = busy;
    for change in [
        format!(
            "INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES
               ({base}, {who}, {friend}, 1751000000), ({base} + 1, {friend}, {who}, 1751000000)"
        ),
        format!(
            "INSERT INTO sys_profiles_conn_friends (id, initiator, content, mutual, added) VALUES
               ({base}, {who}, {friend}, 1, 1751000000), ({base} + 1, {friend}, {who}, 1, 1751000000),
               ({base} + 2, {who}, {asked}, 0, 1751000000), ({base} + 3, {asked_by}, {who}, 0, 1751000000)"
        ),
        format!(
            "INSERT INTO bx_groups_fans (id, initiator, content, mutual, added) VALUES
               ({base}, {who}, {group}, 1, 1751000000), ({base} + 1, {group}, {who}, 1, 1751000000)"
        ),
        format!(
            "INSERT INTO bx_timeline_mute (id, initiator, content, mutual, added) VALUES
               ({base}, {who}, {friend}, 0, 1751000000)"
        ),
        format!(
            "INSERT INTO bx_posts_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
               ({base}, {post}, {who}, 'love', 1, 1751000000)"
        ),
        format!(
            "INSERT INTO bx_posts_scores_track (id, object_id, author_id, type, date) VALUES
               ({base}, {post}, {who}, 'up', 1751000000)"
        ),
        format!(
            "INSERT INTO bx_forum_favorites_track (id, object_id, author_id, list_id, date) VALUES
               ({base}, {discussion}, {who}, 0, 1751000000)"
        ),
        format!(
            "INSERT INTO bx_posts_polls_answers_votes_track (id, object_id, author_id, value, date) VALUES
               ({base}, 1, {who}, 1, 1751000000)"
        ),
        format!(
            "INSERT INTO bx_messenger_jot_reactions (id, jot_id, native, emoji_id, user_id, added) VALUES
               ({base}, {reacted}, '👍', '+1', {who}, 1751500650)"
        ),
        format!(
            "INSERT INTO bx_messenger_saved_jots (jot_id, profile_id) VALUES ({saved}, {who})"
        ),
    ] {
        source.run(&change).await;
    }
}

/// A profile deleted on its own here (`DELETE /profiles/{id}`) stays
/// deleted, whatever UNA's copy says and whichever way the import runs: no
/// run makes it active or suspends it, writes what UNA says of it, or
/// brings back what its deletion took, not what UNA gained since either.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_deleted_here_stays_deleted(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "profile_deleted_here", None).await;
    let app = app(&pool).await;
    let org = member(ORG);
    busy_in_una(&source, ORG, &BUSY).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    // It had some of everything, or the test would say nothing. A saved
    // message needs a seat in its talk, which it has none of.
    let had: Vec<&str> = holdings(&pool, org).await.iter().map(|h| h.0).collect();
    assert_eq!(
        had,
        [
            "fields",
            "follows",
            "friendships",
            "friend requests",
            "mutes",
            "memberships",
            "reactions",
            "votes",
            "favorites",
            "poll votes",
            "message reactions",
            "pictures",
        ]
    );

    let ada = sign_in(&app, "ada@example.test", "correct horse").await;
    let confirmed = app
        .post(
            "/api/v1/me/confirm",
            &ada,
            serde_json::json!({ "password": "correct horse" }),
        )
        .await;
    assert_eq!(confirmed.status, StatusCode::OK, "{}", confirmed.body);
    let gone = app
        .delete(&format!("/api/v1/profiles/{org}?delete_content=true"), &ada)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(holdings(&pool, org).await, []);
    let row = async || -> (String, String, Option<String>, Option<String>) {
        sqlx::query_as(
            "SELECT status::text, display_name, about, handle::text FROM profiles WHERE id = $1",
        )
        .bind(org)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let before = row().await;
    assert_eq!(before.0, "deleted");

    // UNA changes its copy, gives it a level and marks more for it.
    source
        .run(
            "UPDATE bx_organizations_data
             SET org_name = 'Quill Ltd', org_desc = 'Moved.', motto = 'North', changed = 1752000000
             WHERE id = 1",
        )
        .await;
    source
        .run(
            "INSERT INTO sys_acl_levels_members (IDMember, IDLevel, DateStarts, DateExpires, State, TransactionID)
             VALUES (7, 9, '2025-06-01 00:00:00', NULL, '', '')",
        )
        .await;
    busy_in_una(&source, ORG, &BUSIER).await;
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(row().await, before, "full: {full}: {report}");
        assert_eq!(holdings(&pool, org).await, [], "full: {full}: {report}");
        assert_eq!(
            counts(&report, "profile").notes.get("deleted_here"),
            Some(&1),
            "full: {full}: {report}"
        );
        for entity in [
            "field_value",
            "follow",
            "friend",
            "friend_request",
            "mute",
            "group_member",
            "profile_role",
            "reaction",
            "vote",
            "favorite",
            "poll_vote",
            "message_reaction",
        ] {
            assert!(
                counts(&report, entity)
                    .skipped
                    .contains_key("deleted_in_una_rs"),
                "{entity}, full: {full}: {report}"
            );
        }
        app.kernel.run_pending().await.unwrap();
        assert_eq!(holdings(&pool, org).await, [], "full: {full}");
        // The others' counts have nothing of it.
        let counted: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM profile_stats s
             WHERE s.followers <> (SELECT count(*) FROM follows WHERE followee_id = s.profile_id)
                OR s.following <> (SELECT count(*) FROM follows WHERE follower_id = s.profile_id)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(counted, 0, "full: {full}");
    }

    // Nor is it hidden instead, as profiles UNA no longer has are.
    source.run("DELETE FROM sys_profiles WHERE id = 7").await;
    import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(profile_status(&pool, org).await, "deleted");
}

/// An account UNA no longer has loses in a full run what an account
/// deleted here does (`POST /me/delete`): its email, password and
/// sessions, what its profiles said and marked, their ties and pictures.
/// UNA's leftovers of it bring nothing back, nor does the account when UNA
/// has it again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_account_una_dropped_is_erased(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "dropped_erased", None).await;
    let app = app(&pool).await;
    busy_in_una(&source, BROOK, &BUSY).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let had: Vec<&str> = holdings(&pool, member(BROOK))
        .await
        .iter()
        .map(|h| h.0)
        .collect();
    for what in [
        "fields",
        "follows",
        "memberships",
        "roles",
        "saved messages",
    ] {
        assert!(had.contains(&what), "{what}: {had:?}");
    }

    // UNA deletes the account and leaves its profiles and their rows.
    source
        .run("CREATE TABLE kept_account AS SELECT * FROM sys_accounts WHERE id = 2")
        .await;
    source.run("DELETE FROM sys_accounts WHERE id = 2").await;
    let report = import_from(&app, &source.url(), true, Some(&files)).await;
    assert_eq!(counts(&report, "account").removed, 1, "{report}");
    let account = async || -> (String, String, Option<String>, bool) {
        sqlx::query_as(
            "SELECT status::text, email::text, password_hash, email_verified_at IS NOT NULL
             FROM accounts WHERE id = $1",
        )
        .bind(account_of(BROOK))
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let erased = (
        "deleted".to_owned(),
        format!("deleted-{}@deleted.invalid", account_of(BROOK)),
        None,
        false,
    );
    assert_eq!(account().await, erased);
    app.sync().await;
    assert_eq!(
        app.get("/api/v1/me", &brook).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Each of its profiles is said to be gone, once; the group it made
    // isn't one of them.
    let told = async || -> Vec<(i64, bool, bool)> {
        sqlx::query_as(
            "SELECT (payload->>'profile_id')::bigint, (payload->>'account_deleted')::boolean,
                    (payload->>'delete_content')::boolean
             FROM outbox WHERE event_type = 'identity.profile_deleted' ORDER BY 1",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let mut profiles = [of(BROOK), of(BAKERY), of(SOCIETY)];
    profiles.sort_unstable();
    let once = profiles.map(|p| (p, true, false));
    assert_eq!(told().await, once);
    app.kernel.run_pending().await.unwrap();
    let nothing_left = async |when: &str| {
        for profile in profiles {
            assert_eq!(holdings(&pool, profile).await, [], "{when}");
            assert_eq!(profile_status(&pool, profile).await, "suspended", "{when}");
        }
    };
    nothing_left("after the run").await;
    // The group it made keeps its owner, and what it wrote stays.
    let owner: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM group_members WHERE profile_id = $1 AND role = 'owner'",
    )
    .bind(member(BROOK))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(owner, 1);
    let wrote: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM content WHERE author_id = $1 AND state <> 'deleted'",
    )
    .bind(member(BROOK))
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(wrote > 0);

    // Later runs find UNA's leftovers, more of them, and then the account
    // again.
    source
        .run("DELETE FROM bx_groups_fans WHERE (initiator, content) IN ((2, 9), (9, 2))")
        .await;
    busy_in_una(&source, BROOK, &BUSIER).await;
    for full in [false, true] {
        import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(told().await, once, "full: {full}");
        app.kernel.run_pending().await.unwrap();
        nothing_left("on a later run").await;
    }
    source
        .run("INSERT INTO sys_accounts SELECT * FROM kept_account")
        .await;
    source
        .run("UPDATE sys_accounts SET changed = 1799999999 WHERE id = 2")
        .await;
    for full in [false, true] {
        import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(told().await, once, "back in UNA, full: {full}");
        app.kernel.run_pending().await.unwrap();
        nothing_left("with the account back in UNA").await;
        assert_eq!(account().await, erased);
    }
}

/// UNA gets another row like the one whose `key` is `from`, under
/// `to`, with `set` changed.
async fn another(source: &Scratch, table: &str, key: &str, from: i64, to: i64, set: &str) {
    source
        .run(&format!(
            "CREATE TEMPORARY TABLE another AS SELECT * FROM {table} WHERE {key} = {from};
             UPDATE another SET {key} = {to}, {set};
             INSERT INTO {table} SELECT * FROM another;
             DROP TEMPORARY TABLE another"
        ))
        .await;
}

/// UNA's members go on with what Brook wrote, which was erased here:
/// comments, marks, reports, a poll, a link, a photo in the album, a talk
/// of the event and a repost. And Brook writes more.
async fn on_erased_items_in_una(source: &Scratch) {
    for change in [
        // On Brook's post 2, and a reply there. On Ada's post 1: a reply to
        // Brook's comment, which stays without its words, and one of
        // Brook's.
        "INSERT INTO bx_posts_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
           (700, 0, 2, 1, 0, 'How long does the rye take?', 1752000000),
           (701, 700, 2, 3, 1, 'Two days.', 1752000001),
           (702, 1, 1, 3, 1, 'It did.', 1752000002),
           (703, 0, 1, 2, 0, 'One more from me.', 1752000003)",
        // Brook's comment on Ada's photo is gone whole.
        "INSERT INTO bx_photos_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
           (700, 1, 1, 3, 1, 'Agreed.', 1752000004)",
        "INSERT INTO bx_timeline_comments (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
           (700, 0, 9, 1, 0, 'On a timeline post.', 1752000005)",
        "INSERT INTO bx_posts_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
           (700, 2, 3, 'love', 1, 1752000000)",
        "INSERT INTO sys_cmts_reactions_track (id, object_id, author_id, reaction, value, date) VALUES
           (690, 690, 3, 'love', 1, 1752000000)",
        "INSERT INTO bx_posts_scores_track (id, object_id, author_id, type, date) VALUES
           (700, 2, 3, 'up', 1752000000)",
        "INSERT INTO bx_posts_favorites_track (id, object_id, author_id, list_id, date) VALUES
           (700, 2, 3, 0, 1752000000)",
        "INSERT INTO bx_posts_reports_track (id, object_id, author_id, type, text, date) VALUES
           (700, 2, 3, 'spam', '', 1752000000), (701, 1, 2, 'spam', 'From Brook.', 1752000000)",
        "INSERT INTO bx_events_fans (id, initiator, content, mutual, added) VALUES
           (700, 3, 14, 1, 1752000000), (701, 14, 3, 1, 1752000000)",
        // An answer and a vote on the poll that went with post 2, and a
        // new poll on post 9.
        "INSERT INTO bx_posts_polls_answers (id, poll_id, title, `order`) VALUES
           (702, 700, 'Barley', 3), (703, 701, 'Yes', 1)",
        "INSERT INTO bx_posts_polls (id, author_id, content_id, text) VALUES (701, 2, 9, 'Shall we?')",
        "INSERT INTO bx_posts_polls_answers_votes_track (id, object_id, author_id, value, date) VALUES
           (700, 700, 3, 1, 1752000000)",
        "INSERT INTO bx_posts_links2content (id, content_id, link_id) VALUES (700, 2, 1)",
        "INSERT INTO bx_albums_files2albums (id, content_id, file_id, author, title, views, rate, votes, comments, featured, data, exif, `order`) VALUES
           (700, 2, 1, 1, 'Late', 0, 0, 0, 0, 0, '', '', 9)",
        "INSERT INTO bx_messenger_lots (id, title, url, type, created, updated, author, participants, class, parent_jot, hash) VALUES
           (700, 'Supper', 'i=view-event-profile&id=12', 5, 1752000000, 1752000000, 2, '', 'custom', 0, 'erasederas')",
        "INSERT INTO bx_messenger_jots (id, lot_id, message, created, user_id) VALUES
           (700, 3, 'One more from Brook', 1752000000, 2), (701, 3, 'And from Cyrus', 1752000001, 3)",
    ] {
        source.run(change).await;
    }
    let reposted = |id: i64| {
        format!(
            "content = 'a:4:{{s:4:\"type\";s:8:\"bx_posts\";s:6:\"action\";s:5:\"added\";s:9:\"object_id\";i:{id};s:5:\"rdata\";b:0;}}'"
        )
    };
    for (table, from, to, set) in [
        ("bx_timeline_events", 11, 700, reposted(2)),
        (
            "bx_timeline_events",
            11,
            701,
            format!("{}, owner_id = 2, object_id = 2", reposted(8)),
        ),
        ("bx_timeline_events", 9, 702, String::new()),
        ("bx_posts_posts", 2, 700, String::new()),
        ("bx_forum_discussions", 2, 700, String::new()),
        ("bx_events_data", 12, 700, String::new()),
        ("bx_albums_albums", 2, 700, String::new()),
        ("bx_videos_entries", 1, 700, String::new()),
    ] {
        let when = if table == "bx_timeline_events" {
            "date = 1752000000"
        } else {
            "added = 1752000000, changed = 1752000000"
        };
        let set = if set.is_empty() {
            when.to_owned()
        } else {
            format!("{when}, {set}")
        };
        another(source, table, "id", from, to, &set).await;
    }
}

/// What a member erased here with their account (`delete_content`) stays
/// erased while UNA still has it, whichever way the import runs. What
/// UNA's members add to it is left out, as there is nothing here to hang it
/// on, and so is what UNA has more of from the member.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_was_erased_here_stays_erased(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "content_erased", None).await;
    for change in [
        "INSERT INTO bx_posts_polls (id, author_id, content_id, text) VALUES (700, 2, 2, 'Which flour?')",
        "INSERT INTO bx_posts_polls_answers (id, poll_id, title, `order`) VALUES
           (700, 700, 'Rye', 1), (701, 700, 'Spelt', 2)",
        // Ada's comment on Brook's post, which goes with it.
        "INSERT INTO bx_posts_cmts (cmt_id, cmt_parent_id, cmt_object_id, cmt_author_id, cmt_level, cmt_text, cmt_time) VALUES
           (690, 0, 2, 1, 0, 'Lovely crust.', 1751000000)",
        "INSERT INTO sys_cmts_ids (id, system_id, cmt_id, author_id) VALUES (690, 1, 690, 1)",
    ] {
        source.run(change).await;
    }
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let ids = async || -> HashSet<i64> {
        sqlx::query_scalar("SELECT id FROM content")
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .collect()
    };
    // Everything here of Brook's: words, files, what the importer remembers
    // of each file, reposts, reports and messages.
    let brooks = async || -> Vec<String> {
        sqlx::query_scalar(
            "SELECT c.kind::text || ' ' || c.id || ' ' || c.state || ' ' || (m.erased_at IS NOT NULL) || ' ' || m.body
             FROM content c LEFT JOIN comments m ON m.id = c.id WHERE c.author_id = $1
             UNION ALL SELECT 'media ' || id FROM media WHERE owner_id = $1
             UNION ALL SELECT 'upload ' || i.id FROM import_ids i JOIN media m ON m.id = i.id
                       WHERE i.entity = 'upload' AND m.owner_id = $1
             UNION ALL SELECT 'activity ' || id FROM activities WHERE actor_id = $1
             UNION ALL SELECT 'report ' || id FROM reports WHERE reporter_id = $1
             UNION ALL SELECT 'message ' || id FROM messages WHERE author_id = $1 AND deleted_at IS NULL
             ORDER BY 1",
        )
        .bind(member(BROOK))
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let before = ids().await;
    let polls = async || -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM polls")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let polls_before = polls().await;

    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let gone = app
        .post(
            "/api/v1/me/delete",
            &brook,
            serde_json::json!({ "current_password": "battery staple", "delete_content": true }),
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    app.kernel.run_pending().await.unwrap();
    let left = ids().await;
    let erased: HashSet<i64> = before.difference(&left).copied().collect();
    for id in [post(2), post(9), discussion(2), event(12)] {
        assert!(erased.contains(&id), "{id}");
    }
    let kept = brooks().await;
    let placeholders = kept.iter().filter(|r| r.contains(" true ")).count();
    assert_eq!(placeholders, 3, "{kept:?}");
    assert_eq!(polls().await, polls_before - 1);

    // UNA has it all still: neither run brings any of it back.
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        let now = ids().await;
        let back = erased.intersection(&now).count();
        assert_eq!(back, 0, "full: {full}: {report}");
        assert_eq!(brooks().await, kept, "full: {full}: {report}");
    }

    on_erased_items_in_una(&source).await;
    // The replies to Brook's comments on others' items.
    let new: HashSet<i64> = [
        Entity::PostComment.id(702, 1_752_000_002).get(),
        Entity::PhotoComment.id(700, 1_752_000_004).get(),
    ]
    .into();
    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        balanced(&report);
        app.kernel.run_pending().await.unwrap();
        let now = ids().await;
        let back: Vec<&i64> = erased.intersection(&now).collect();
        assert!(back.is_empty(), "full: {full}: {back:?}: {report}");
        assert_eq!(
            now.difference(&left).copied().collect::<HashSet<_>>(),
            new,
            "full: {full}: {report}"
        );
        assert_eq!(brooks().await, kept, "full: {full}: {report}");
        assert_eq!(polls().await, polls_before - 1, "full: {full}: {report}");
        // Nothing is marked that has no words here to mark.
        let marks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM reactions r JOIN content c ON c.id = r.target_id
             WHERE c.kind = 'comment' AND NOT EXISTS (SELECT 1 FROM comments m WHERE m.id = c.id)",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(marks, 0, "full: {full}: {report}");
        for entity in [
            "post",
            "discussion",
            "event",
            "album",
            "video",
            "feed_post",
            "post_comment",
            "feed_comment",
            "reaction",
            "vote",
            "favorite",
            "report",
            "poll",
            "poll_option",
            "poll_vote",
            "link",
            "album_media",
            "repost",
            "talk",
            "jot",
        ] {
            assert!(
                counts(&report, entity)
                    .skipped
                    .contains_key("deleted_in_una_rs"),
                "{entity}, full: {full}: {report}"
            );
        }
        // The reply to a comment that is there without its words is under
        // it; the one to a comment that is gone stands alone.
        let parents: Vec<Option<i64>> =
            sqlx::query_scalar("SELECT parent_id FROM comments WHERE id = ANY($1) ORDER BY id")
                .bind(new.iter().copied().collect::<Vec<_>>())
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(
            parents,
            [Some(Entity::PostComment.id(1, 1_750_011_000).get()), None],
            "full: {full}"
        );
    }
}

/// What was deleted here and erased once its time was over
/// (`social.erase_deleted`) stays gone while UNA still has it, its comments
/// and files with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_was_erased_in_time_stays_erased(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "erased_in_time", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    // Every item and comment there is, and every upload attached to one.
    let there = async || -> (HashSet<i64>, i64) {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM content")
            .fetch_all(&pool)
            .await
            .unwrap();
        let uploads = sqlx::query_scalar("SELECT count(*) FROM media WHERE content_id IS NOT NULL")
            .fetch_one(&pool)
            .await
            .unwrap();
        (ids.into_iter().collect(), uploads)
    };
    let (before, uploads_before) = there().await;
    for sql in [
        "UPDATE content SET state = 'deleted' WHERE kind IN ('post', 'event', 'discussion')",
        "UPDATE content SET state = 'deleted' WHERE id IN (
             SELECT min(id) FROM content WHERE kind = 'album'
             UNION SELECT id FROM file_items
             WHERE album_id = (SELECT min(id) FROM content WHERE kind = 'album'))",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    sqlx::query("UPDATE reports SET status = 'dismissed' WHERE status = 'open'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE content SET deleted_at = now() - interval '31 days' WHERE state = 'deleted'",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO jobs (id, kind, payload) VALUES ($1, 'social.erase_deleted', 'null')")
        .bind(app.state().new_id().unwrap().get())
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left = there().await;
    assert!(!left.0.contains(&post(1)) && !left.0.contains(&post(2)));
    assert!(left.0.len() < before.len() && left.1 < uploads_before);

    for full in [false, true] {
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        app.kernel.run_pending().await.unwrap();
        assert_eq!(there().await, left, "full: {full}: {report}");
        // Only a full run reads again what UNA hasn't changed.
        if !full {
            continue;
        }
        for entity in ["post", "event", "discussion", "album", "post_comment"] {
            assert!(
                counts(&report, entity)
                    .skipped
                    .contains_key("deleted_in_una_rs"),
                "{entity}, full: {full}: {report}"
            );
        }
    }
}

/// A group deleted here, whose row goes with what was posted in it, isn't
/// made again, and what UNA has of it since is left out.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_group_deleted_here_stays_deleted(pool: PgPool) {
    let Some((fixture, files)) = fixture_files() else {
        return;
    };
    let source = Scratch::new(&fixture, "group_deleted", None).await;
    let app = app(&pool).await;
    import_from(&app, &source.url(), false, Some(&files)).await;
    app.kernel.run_pending().await.unwrap();
    let group: i64 =
        sqlx::query_scalar("SELECT id FROM import_ids WHERE entity = 'profile' AND legacy_id = 9")
            .fetch_one(&pool)
            .await
            .unwrap();
    let brook = sign_in(&app, "brook@example.test", "battery staple").await;
    let gone = app.delete(&format!("/api/v1/groups/{group}"), &brook).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);
    let there = async || -> (i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM profiles WHERE id = $1),
                    (SELECT count(*) FROM content) + (SELECT count(*) FROM conversations)",
        )
        .bind(group)
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let since = "added = 1752000000, changed = 1752000000";
    another(&source, "bx_posts_posts", "id", 3, 700, since).await;
    another(
        &source,
        "bx_timeline_events",
        "id",
        9,
        700,
        "date = 1752000000",
    )
    .await;
    for change in [
        "UPDATE bx_groups_data SET group_name = 'Early Bakers', changed = 1752000000 WHERE id = 2",
        "INSERT INTO bx_groups_fans (id, initiator, content, mutual, added) VALUES
           (700, 10, 9, 1, 1752000000), (701, 9, 10, 1, 1752000000)",
        "INSERT INTO sys_profiles_conn_subscriptions (id, initiator, content, added) VALUES (700, 10, 9, 1752000000)",
        "INSERT INTO bx_messenger_lots (id, title, url, type, created, updated, author, participants, class, parent_jot, hash) VALUES
           (700, 'Bakers', 'i=view-group-profile&id=2', 4, 1752000000, 1752000000, 2, '', 'custom', 0, 'groupgroup')",
    ] {
        source.run(change).await;
    }
    // Before the jobs have taken its row, and after.
    for (purged, full) in [(false, false), (true, false), (true, true)] {
        if purged {
            app.kernel.run_pending().await.unwrap();
        }
        let before = there().await;
        assert_eq!(before.0, i64::from(!purged));
        let report = import_from(&app, &source.url(), full, Some(&files)).await;
        assert_eq!(there().await, before, "full: {full}: {report}");
        assert_eq!(
            counts(&report, "profile").notes.get("deleted_here"),
            Some(&1),
            "full: {full}: {report}"
        );
        for entity in ["post", "feed_post", "group_member", "talk"] {
            // Timeline events are read once, but by a full run.
            if entity == "feed_post" && purged && !full {
                continue;
            }
            assert!(
                counts(&report, entity)
                    .skipped
                    .contains_key("deleted_in_una_rs"),
                "{entity}, full: {full}: {report}"
            );
        }
    }
}
