//! Imports a real UNA database when `UNA_IMPORT_SOURCE` names one, for
//! example the UNA docker stack's `mysql://una:una@localhost:3306/una`.
//! Without it these tests pass without doing anything.

#![allow(clippy::unwrap_used, clippy::expect_used)]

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
        sqlx::query_as("SELECT locale, key, message, source FROM i18n_messages ORDER BY key")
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
/// `xmin`: a write that changes nothing shows. Flo's account is left out:
/// UNA suspends her by a membership level, which the roles step applies
/// after the accounts step on every run.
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
               FROM accounts WHERE email <> 'flo@example.test'))",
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
            .filter(|t| without.is_none_or(|prefix| !t.starts_with(prefix)))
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
/// runs. But Flo's, which the roles step writes on every run
/// (`notify_snapshot`).
async fn languages_snapshot(pool: &PgPool) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(' | ',
            (SELECT string_agg(concat_ws(',', locale, title, direction, enabled, position, updated_at, xmin::text), ';'
                               ORDER BY locale) FROM i18n_languages),
            (SELECT string_agg(concat_ws(',', legacy_id, imported_at, written::text, xmin::text), ';' ORDER BY legacy_id)
               FROM import_ids WHERE entity = 'language'),
            (SELECT string_agg(concat_ws(',', id, locale, xmin::text), ';' ORDER BY id)
               FROM accounts WHERE email <> 'flo@example.test'))",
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
        "SELECT count(*) FROM i18n_messages WHERE locale = 'ru' AND source = 'import'",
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
    app.confirm(&boss).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_admin::AdminSettings {
                require_two_factor: false,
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
    let in_russian: i64 =
        sqlx::query_scalar("SELECT count(*) FROM i18n_messages WHERE locale = 'ru'")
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
            una_admin::AdminSettings {
                require_two_factor: false,
            },
        )
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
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
    let in_russian: i64 =
        sqlx::query_scalar("SELECT count(*) FROM i18n_messages WHERE locale = 'ru'")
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

    // Profiles. Ada's are public; the image is the file UNA kept.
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
        let (status, headers, bytes) = app.raw(url).await;
        assert_eq!(status, StatusCode::OK, "{url}");
        assert_eq!(headers["content-type"], "image/png");
        assert_eq!(bytes, stored(file), "{field}");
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
