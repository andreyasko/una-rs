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
    TestApp::new(
        pool,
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
            // The profile forms are served by layout, which needs admin.
            Arc::new(una_admin::AdminModule),
            Arc::new(una_layout::LayoutModule),
        ],
    )
    .await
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
    let values = counts(&report, "field_value");
    assert_eq!((values.read, values.imported), (35, 29), "{values:?}");
    assert_eq!(
        skipped(values),
        [
            ("age_out_of_range", 1),
            ("not_a_choice", 1),
            ("profile_restricted", 3),
            ("taken", 1)
        ]
    );
    assert_eq!(values.notes.get("privacy_private"), Some(&1));
    assert_eq!(values.notes.get("profile_privacy"), Some(&1));
    assert_eq!(values.notes.get("unknown_choice"), Some(&1));
    let labels = counts(&report, "field_label");
    assert_eq!(labels.imported, 24, "{labels:?}");
    assert!(
        labels
            .skipped
            .get("unserved_locale")
            .is_some_and(|n| *n > 0)
    );
    assert!(labels.skipped.get("built_in").is_some_and(|n| *n > 0));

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

    // Labels in English only, the importer's; none where the built-in
    // catalog says the same.
    let words: Vec<(String, String, String, String)> =
        sqlx::query_as("SELECT locale, key, message, source FROM i18n_messages ORDER BY key")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        words.iter().all(|w| w.0 == "en" && w.3 == "import"),
        "{words:?}"
    );
    let word = |key: &str| words.iter().find(|w| w.1 == key).map(|w| w.2.as_str());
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
        Some(&1)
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
