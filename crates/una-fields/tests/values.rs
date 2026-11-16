//! Field values on the writes that make and edit profiles: typed storage,
//! every rule, required fields at sign-up, unique values, audiences, and
//! who may write.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use chrono::{TimeZone, Utc};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_acl::{Acl, Grant};
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_fields::FieldsModule),
        ],
    )
    .await;
    // Ages are counted on the server's today, which tests set.
    app.clock
        .set(Utc.with_ymd_and_hms(2026, 6, 15, 12, 0, 0).unwrap());
    app
}

/// A custom person field shown in the sign-up and edit forms.
struct Def {
    name: &'static str,
    kind: &'static str,
    list: Option<&'static str>,
    rules: Value,
    required: bool,
    unique: bool,
    choosable: bool,
    displays: &'static [&'static str],
    searchable: bool,
}

impl Def {
    fn new(name: &'static str, kind: &'static str) -> Self {
        Self {
            name,
            kind,
            list: None,
            rules: json!({}),
            required: false,
            unique: false,
            choosable: false,
            displays: &["signup", "edit", "info"],
            searchable: false,
        }
    }
}

async fn define(app: &TestApp, pool: &PgPool, defs: &[Def]) {
    sqlx::query(
        "INSERT INTO field_lists (key, module) VALUES ('Colors', 'custom') ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO field_list_values (list_key, value, position)
         VALUES ('Colors', 'red', 1), ('Colors', 'green', 2), ('Colors', 'blue', 3)
         ON CONFLICT DO NOTHING",
    )
    .execute(pool)
    .await
    .unwrap();
    for (i, def) in defs.iter().enumerate() {
        let displays: Vec<String> = def.displays.iter().map(|d| (*d).to_owned()).collect();
        sqlx::query(
            "INSERT INTO field_defs (id, form, name, type, list_key, rules, required, unique_values,
                                     displays, audience_choosable, searchable, position, module)
             VALUES ($1, 'person', $2, $3::field_type, $4, $5, $6, $7, $8, $9, $10, $11, 'custom')",
        )
        .bind(500 + i as i64)
        .bind(def.name)
        .bind(def.kind)
        .bind(def.list)
        .bind(&def.rules)
        .bind(def.required)
        .bind(def.unique)
        .bind(&displays)
        .bind(def.choosable)
        .bind(def.searchable)
        .bind(20 + i as i32)
        .execute(pool)
        .await
        .unwrap();
    }
    app.sync().await;
}

async fn edit(
    app: &TestApp,
    who: &Member,
    profile: una_core::Id,
    fields: Value,
) -> una_testkit::Reply {
    app.patch(
        &format!("/api/v1/profiles/{profile}"),
        &who.auth,
        json!({ "fields": fields }),
    )
    .await
}

/// Each problem's field path and code.
fn problems(reply: &una_testkit::Reply) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = reply.body["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no errors in {}", reply.body))
        .iter()
        .map(|e| {
            (
                e["field"].as_str().unwrap().to_owned(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    found.sort();
    found
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut expected: Vec<(String, String)> = expected
        .iter()
        .map(|(f, c)| ((*f).to_owned(), (*c).to_owned()))
        .collect();
    expected.sort();
    expected
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Row {
    name: String,
    ord: i16,
    t: Option<String>,
    n: Option<f64>,
    d: Option<chrono::NaiveDate>,
    ts: Option<chrono::DateTime<Utc>>,
    b: Option<bool>,
    audience: String,
    searchable: bool,
}

async fn rows(pool: &PgPool, profile: una_core::Id) -> Vec<Row> {
    sqlx::query_as::<_, Row>(
        "SELECT f.name, v.ord, v.t, v.n, v.d, v.ts, v.b, v.audience::text AS audience, v.searchable
         FROM profile_field_values v JOIN field_defs f ON f.id = v.field_id
         WHERE v.profile_id = $1 ORDER BY f.name, v.ord",
    )
    .bind(profile.get())
    .fetch_all(pool)
    .await
    .unwrap()
}

fn row(name: &str, ord: i16) -> Row {
    Row {
        name: name.into(),
        ord,
        t: None,
        n: None,
        d: None,
        ts: None,
        b: None,
        audience: "public".into(),
        searchable: false,
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_type_is_kept_in_its_own_column(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def::new("nickname", "text"),
            Def::new("motto", "textarea"),
            Def::new("bio", "rich_text"),
            Def::new("height", "number"),
            Def::new("joined", "date"),
            Def::new("seen", "datetime"),
            Def::new("smoker", "boolean"),
            Def {
                list: Some("Colors"),
                ..Def::new("color", "select")
            },
            Def {
                list: Some("Colors"),
                ..Def::new("shade", "radio")
            },
            Def {
                list: Some("Colors"),
                ..Def::new("likes", "multi_select")
            },
            Def {
                list: Some("Colors"),
                ..Def::new("wears", "checkboxes")
            },
            Def::new("budget", "range"),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "nickname", "value": { "type": "text", "value": "  Annie  " } },
            { "field": "motto", "value": { "type": "textarea", "value": "One\r\ntwo" } },
            { "field": "bio", "value": { "type": "rich_text",
                "value_html": "<p>Hi <script>alert(1)</script><b onclick=\"x()\">there</b></p>" } },
            { "field": "height", "value": { "type": "number", "value": 1.72 } },
            { "field": "joined", "value": { "type": "date", "value": "2001-02-03" } },
            { "field": "seen", "value": { "type": "datetime", "value": "2026-01-02T03:04:05Z" } },
            { "field": "smoker", "value": { "type": "boolean", "value": false } },
            { "field": "color", "value": { "type": "select", "value": "green" } },
            { "field": "shade", "value": { "type": "radio", "value": "blue" } },
            { "field": "likes", "value": { "type": "multi_select", "values": ["blue", "red"] } },
            { "field": "wears", "value": { "type": "checkboxes", "values": ["green"] } },
            { "field": "budget", "value": { "type": "range", "min": 10, "max": 20.5 } },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["id"], json!(ana.profile_id.to_string()));

    let text = |name: &str, ord: i16, t: &str| Row {
        t: Some(t.into()),
        ..row(name, ord)
    };
    let number = |name: &str, ord: i16, n: f64| Row {
        n: Some(n),
        ..row(name, ord)
    };
    assert_eq!(
        rows(&pool, ana.profile_id).await,
        vec![
            text("bio", 0, "<p>Hi <b>there</b></p>"),
            number("budget", 0, 10.0),
            number("budget", 1, 20.5),
            text("color", 0, "green"),
            number("height", 0, 1.72),
            Row {
                d: Some(chrono::NaiveDate::from_ymd_opt(2001, 2, 3).unwrap()),
                ..row("joined", 0)
            },
            text("likes", 0, "blue"),
            text("likes", 1, "red"),
            text("motto", 0, "One\ntwo"),
            text("nickname", 0, "Annie"),
            Row {
                ts: Some(Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap()),
                ..row("seen", 0)
            },
            text("shade", 0, "blue"),
            Row {
                b: Some(false),
                ..row("smoker", 0)
            },
            text("wears", 0, "green"),
        ]
    );

    // A new value replaces the old one's rows; `null`, blank text and no
    // choices clear a field; a field left out stays.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "likes", "value": { "type": "multi_select", "values": ["green"] } },
            { "field": "nickname", "value": null },
            { "field": "motto", "value": { "type": "textarea", "value": "   " } },
            { "field": "wears", "value": { "type": "checkboxes", "values": [] } },
            { "field": "bio", "value": { "type": "rich_text", "value_html": "<p> </p><script>x</script>" } },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let left: Vec<(String, i16)> = rows(&pool, ana.profile_id)
        .await
        .into_iter()
        .map(|r| (r.name, r.ord))
        .collect();
    assert_eq!(
        left,
        [
            ("budget", 0),
            ("budget", 1),
            ("color", 0),
            ("height", 0),
            ("joined", 0),
            ("likes", 0),
            ("seen", 0),
            ("shade", 0),
            ("smoker", 0),
        ]
        .map(|(n, o)| (n.to_owned(), o))
    );

    // Editing the name alone leaves the fields as they are.
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "display_name": "Ana B." }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(rows(&pool, ana.profile_id).await.len(), 9);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn values_that_break_a_rule_are_refused_and_nothing_is_kept(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def {
                rules: json!({ "min_length": 3, "max_length": 5 }),
                ..Def::new("code", "text")
            },
            Def {
                rules: json!({ "pattern": "[0-9]{5}" }),
                ..Def::new("zip", "text")
            },
            Def::new("line", "text"),
            Def::new("essay", "textarea"),
            Def {
                rules: json!({ "max_length": 10 }),
                ..Def::new("bio", "rich_text")
            },
            Def {
                rules: json!({ "min": 0, "max": 10, "integer": true }),
                ..Def::new("score", "number")
            },
            Def {
                rules: json!({ "integer": true }),
                ..Def::new("count", "number")
            },
            Def {
                rules: json!({ "min_age": 18, "max_age": 99 }),
                ..Def::new("born", "date")
            },
            Def::new("when", "date"),
            Def {
                list: Some("Colors"),
                ..Def::new("color", "select")
            },
            Def {
                list: Some("Colors"),
                rules: json!({ "min_choices": 2 }),
                ..Def::new("likes", "checkboxes")
            },
            Def {
                list: Some("Colors"),
                rules: json!({ "max_choices": 1 }),
                ..Def::new("one", "multi_select")
            },
            Def {
                list: Some("Colors"),
                ..Def::new("dupes", "multi_select")
            },
            Def {
                rules: json!({ "min": 0, "max": 100 }),
                ..Def::new("budget", "range")
            },
            Def::new("span", "range"),
            Def::new("flag", "boolean"),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "code", "value": { "type": "text", "value": "ab" } },
            { "field": "zip", "value": { "type": "text", "value": "1234a" } },
            { "field": "line", "value": { "type": "text", "value": "two\nlines" } },
            { "field": "essay", "value": { "type": "textarea", "value": "x".repeat(2001) } },
            { "field": "bio", "value": { "type": "rich_text", "value_html": "<p>eleven char</p>" } },
            { "field": "score", "value": { "type": "number", "value": 11 } },
            { "field": "count", "value": { "type": "number", "value": 1.5 } },
            // Eighteen tomorrow, on the server's 2026-06-15.
            { "field": "born", "value": { "type": "date", "value": "2008-06-16" } },
            { "field": "when", "value": { "type": "date", "value": "0000-01-01" } },
            { "field": "color", "value": { "type": "select", "value": "purple" } },
            { "field": "likes", "value": { "type": "checkboxes", "values": ["red"] } },
            { "field": "one", "value": { "type": "multi_select", "values": ["red", "blue"] } },
            { "field": "dupes", "value": { "type": "multi_select", "values": ["red", "red"] } },
            { "field": "budget", "value": { "type": "range", "min": -1, "max": 5 } },
            { "field": "span", "value": { "type": "range", "min": 5, "max": 1 } },
            { "field": "flag", "value": { "type": "text", "value": "yes" } },
        ]),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(reply.code(), Some("invalid_input"));
    assert_eq!(
        problems(&reply),
        pairs(&[
            ("fields.code", "too_short"),
            ("fields.zip", "pattern_mismatch"),
            ("fields.line", "invalid_characters"),
            ("fields.essay", "too_long"),
            ("fields.bio", "too_long"),
            ("fields.score", "out_of_range"),
            ("fields.count", "not_integer"),
            ("fields.born", "age_out_of_range"),
            ("fields.when", "out_of_range"),
            ("fields.color", "not_a_choice"),
            ("fields.likes", "too_few"),
            ("fields.one", "too_many"),
            ("fields.dupes", "duplicate_choice"),
            ("fields.budget", "out_of_range"),
            ("fields.span", "min_above_max"),
            ("fields.flag", "wrong_type"),
        ])
    );
    // A field's problems are answered with the rest of the form's.
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({
                "display_name": "",
                "fields": [{ "field": "code", "value": { "type": "text", "value": "abcdef" } }],
            }),
        )
        .await;
    assert_eq!(
        problems(&reply),
        pairs(&[
            ("display_name", "invalid_length"),
            ("fields.code", "too_long")
        ])
    );
    assert!(rows(&pool, ana.profile_id).await.is_empty());

    // The same fields within their rules are kept.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "code", "value": { "type": "text", "value": "abcde" } },
            { "field": "zip", "value": { "type": "text", "value": "12345" } },
            { "field": "essay", "value": { "type": "textarea", "value": "x".repeat(2000) } },
            { "field": "bio", "value": { "type": "rich_text", "value_html": "<p><i>ten chars!</i></p>" } },
            { "field": "score", "value": { "type": "number", "value": 10 } },
            { "field": "born", "value": { "type": "date", "value": "2008-06-15" } },
            { "field": "likes", "value": { "type": "checkboxes", "values": ["red", "blue"] } },
            { "field": "budget", "value": { "type": "range", "min": 0, "max": 100 } },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(rows(&pool, ana.profile_id).await.len(), 10);

    // Ninety-nine is the oldest: a hundred today is refused.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "born", "value": { "type": "date", "value": "1926-06-15" } }]),
    )
    .await;
    assert_eq!(
        problems(&reply),
        pairs(&[("fields.born", "age_out_of_range")])
    );
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "born", "value": { "type": "date", "value": "1926-06-16" } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fields_are_named_once_and_only_where_the_form_shows_them(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[Def {
            displays: &["signup", "info"],
            ..Def::new("referrer", "text")
        }],
    )
    .await;
    let ana = app.member("ana").await;
    let text = |v: &str| json!({ "type": "text", "value": v });
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "shoe_size", "value": text("42") },
            { "field": "gender", "value": { "type": "select", "value": "1" } },
            { "field": "gender", "value": { "type": "select", "value": "2" } },
            // Hidden everywhere, as UNA has it.
            { "field": "last_name", "value": text("Smith") },
            // Asked at sign-up only.
            { "field": "referrer", "value": text("a friend") },
            // An organization's field on a person.
            { "field": "org_cat", "value": { "type": "select", "value": "1" } },
        ]),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(
        problems(&reply),
        pairs(&[
            ("fields[0].field", "unknown_field"),
            ("fields[2].field", "duplicate"),
            ("fields.last_name", "not_in_form"),
            ("fields.referrer", "not_in_form"),
            ("fields[5].field", "unknown_field"),
        ])
    );
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!(
            (0..101)
                .map(|i| json!({ "field": format!("f{i}"), "value": null }))
                .collect::<Vec<_>>()
        ),
    )
    .await;
    assert_eq!(problems(&reply), pairs(&[("fields", "too_many")]));
    assert!(rows(&pool, ana.profile_id).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn required_fields_come_with_a_new_profile_and_stay(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query("UPDATE field_defs SET required = true WHERE name IN ('gender', 'org_cat')")
        .execute(&pool)
        .await
        .unwrap();
    define(
        &app,
        &pool,
        &[Def {
            required: true,
            displays: &["edit"],
            ..Def::new("edit_only", "text")
        }],
    )
    .await;
    let register = |fields: Value| {
        let app = &app;
        async move {
            app.post(
                "/api/v1/auth/register",
                &Auth::None,
                json!({
                    "email": "cleo@example.com",
                    "password": "a long passphrase",
                    "display_name": "Cleo",
                    "client": "native",
                    "fields": fields,
                }),
            )
            .await
        }
    };
    let refused = register(json!([])).await;
    assert_eq!(
        refused.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        refused.body
    );
    // Required only where the form shows it: not the edit-only field.
    assert_eq!(problems(&refused), pairs(&[("fields.gender", "required")]));
    let refused = register(json!([{ "field": "gender", "value": null }])).await;
    assert_eq!(problems(&refused), pairs(&[("fields.gender", "required")]));
    let accounts = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM accounts"#)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(accounts, 0, "nothing is made when a field is refused");

    let made =
        register(json!([{ "field": "gender", "value": { "type": "select", "value": "2" } }])).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let cleo_profile: una_core::Id =
        serde_json::from_value(made.body["profile"]["id"].clone()).unwrap();
    assert_eq!(
        rows(&pool, cleo_profile).await,
        vec![Row {
            t: Some("2".into()),
            ..row("gender", 0)
        }]
    );
    let cleo = Member {
        auth: Auth::Bearer(made.body["session"]["token"].as_str().unwrap().to_owned()),
        account_id: serde_json::from_value(made.body["account_id"].clone()).unwrap(),
        profile_id: cleo_profile,
    };
    una_identity::mark_email_verified(app.state().db(), cleo.account_id)
        .await
        .unwrap();

    // An edit may leave it out or change it, but not clear it.
    let reply = edit(
        &app,
        &cleo,
        cleo_profile,
        json!([{ "field": "gender", "value": null }]),
    )
    .await;
    assert_eq!(problems(&reply), pairs(&[("fields.gender", "required")]));
    let reply = edit(&app, &cleo, cleo_profile, json!([])).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    // Another profile of the account: an organization's required category.
    let new_profile = |kind: &str, fields: Value| {
        let (app, cleo, kind) = (&app, &cleo, kind.to_owned());
        async move {
            app.post(
                "/api/v1/profiles",
                &cleo.auth,
                json!({ "kind": kind, "display_name": "Cleo Co", "fields": fields }),
            )
            .await
        }
    };
    let refused = new_profile("organization", json!([])).await;
    assert_eq!(problems(&refused), pairs(&[("fields.org_cat", "required")]));
    let refused = new_profile(
        "organization",
        json!([{ "field": "gender", "value": { "type": "select", "value": "1" } }]),
    )
    .await;
    assert_eq!(
        problems(&refused),
        pairs(&[
            ("fields[0].field", "unknown_field"),
            ("fields.org_cat", "required")
        ])
    );
    let made = new_profile(
        "organization",
        json!([{ "field": "org_cat", "value": { "type": "select", "value": "8" } }]),
    )
    .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let org: una_core::Id = serde_json::from_value(made.body["id"].clone()).unwrap();
    assert_eq!(
        rows(&pool, org).await,
        vec![Row {
            t: Some("8".into()),
            ..row("org_cat", 0)
        }]
    );
    let refused = new_profile("person", json!([])).await;
    assert_eq!(problems(&refused), pairs(&[("fields.gender", "required")]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn no_two_profiles_share_a_unique_value(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def {
                unique: true,
                ..Def::new("member_no", "text")
            },
            Def {
                unique: true,
                ..Def::new("badge", "number")
            },
            Def::new("plain", "text"),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let text = |v: &str| json!({ "type": "text", "value": v });
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "member_no", "value": text("Ace-7") },
            { "field": "badge", "value": { "type": "number", "value": 0 } },
            { "field": "plain", "value": text("same") },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    // Compared without case, and -0 is 0.
    let reply = edit(
        &app,
        &bob,
        bob.profile_id,
        json!([
            { "field": "member_no", "value": text("ace-7") },
            { "field": "badge", "value": { "type": "number", "value": -0.0 } },
            { "field": "plain", "value": text("same") },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert_eq!(reply.code(), Some("field_value_taken"));
    assert_eq!(
        problems(&reply),
        pairs(&[("fields.badge", "taken"), ("fields.member_no", "taken")])
    );
    assert!(
        rows(&pool, bob.profile_id).await.is_empty(),
        "the whole write is undone"
    );

    // Ana keeps hers when she saves it again, and frees it by changing it.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "member_no", "value": text("ACE-7") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "member_no", "value": text("Bee-1") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = edit(
        &app,
        &bob,
        bob.profile_id,
        json!([{ "field": "member_no", "value": text("ace-7") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // Clearing frees a value too.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "badge", "value": null }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = edit(
        &app,
        &bob,
        bob.profile_id,
        json!([{ "field": "badge", "value": { "type": "number", "value": 0 } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    // A sign-up with a taken value makes no account.
    let reply = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": "cleo@example.com",
                "password": "a long passphrase",
                "display_name": "Cleo",
                "fields": [{ "field": "member_no", "value": text("Bee-1") }],
            }),
        )
        .await;
    assert_eq!(reply.code(), Some("field_value_taken"), "{}", reply.body);
    let cleo = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM accounts WHERE email = 'cleo@example.com'"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(cleo, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn owners_choose_who_sees_a_value_where_the_field_lets_them(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def {
                choosable: true,
                searchable: true,
                ..Def::new("city", "text")
            },
            Def {
                choosable: true,
                list: Some("Colors"),
                ..Def::new("likes", "checkboxes")
            },
        ],
    )
    .await;
    sqlx::query("UPDATE field_defs SET audience_default = 'members' WHERE name = 'city'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    let text = |v: &str| json!({ "type": "text", "value": v });
    let audiences = || async {
        rows(&pool, ana.profile_id)
            .await
            .into_iter()
            .map(|r| (r.name, r.ord, r.audience, r.searchable))
            .collect::<Vec<_>>()
    };
    let tuple = |name: &str, ord: i16, audience: &str, searchable: bool| {
        (name.to_owned(), ord, audience.to_owned(), searchable)
    };

    // A new value gets the field's default; members may search it.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "city", "value": text("Lyon") },
            { "field": "likes", "value": { "type": "checkboxes", "values": ["red", "blue"] }, "audience": "friends" },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(
        audiences().await,
        [
            tuple("city", 0, "members", true),
            tuple("likes", 0, "friends", false),
            tuple("likes", 1, "friends", false),
        ]
    );

    // Hidden from all but friends, it is no longer searchable; a new value
    // keeps the audience chosen before.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "audience": "friends" }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "value": text("Paris") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(audiences().await[0], tuple("city", 0, "friends", false));
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "audience": "public" }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(audiences().await[0], tuple("city", 0, "public", true));

    // A field whose audience the site sets refuses a choice.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "gender", "value": { "type": "select", "value": "1" }, "audience": "private" }]),
    )
    .await;
    assert_eq!(
        problems(&reply),
        pairs(&[("fields.gender.audience", "audience_fixed")])
    );
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "audience": "context" }]),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );

    // Choosing needs `fields.set_privacy`; values alone don't.
    app.state()
        .ext::<Acl>()
        .set_grant(
            app.state().db(),
            "member",
            "fields.set_privacy",
            Some(Grant {
                allowed: false,
                quota: None,
            }),
        )
        .await
        .unwrap();
    app.sync().await;
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "audience": "private" }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    assert_eq!(reply.code(), Some("permission_denied"));
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "value": text("Nice") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(audiences().await[0], tuple("city", 0, "public", true));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_the_owner_and_staff_write_a_profiles_fields(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let gender = json!([{ "field": "gender", "value": { "type": "select", "value": "2" } }]);

    let reply = edit(&app, &bob, ana.profile_id, gender.clone()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    assert_eq!(reply.code(), Some("permission_denied"));
    let reply = edit(
        &app,
        &bob,
        una_core::Id::from_raw(987_654_321),
        gender.clone(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &Auth::None,
            json!({ "fields": gender }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{}", reply.body);
    // The refusals come before the fields are looked at.
    let reply = edit(
        &app,
        &bob,
        ana.profile_id,
        json!([{ "field": "nope", "value": null }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    assert!(rows(&pool, ana.profile_id).await.is_empty());

    // Staff edit anyone's.
    let mod_ = app.member("mod").await;
    app.grant(&mod_, "moderator").await;
    let reply = edit(&app, &mod_, ana.profile_id, gender).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(rows(&pool, ana.profile_id).await.len(), 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_repeated_write_with_its_idempotency_key_is_replayed(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let body = json!({
        "kind": "organization",
        "display_name": "Ana Co",
        "fields": [{ "field": "org_cat", "value": { "type": "select", "value": "3" } }],
    });
    let create = || async {
        app.call_with(
            Method::POST,
            "/api/v1/profiles",
            &ana.auth,
            Some(body.clone()),
            &[("idempotency-key", "org-1")],
        )
        .await
    };
    let (first, first_headers) = create().await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    assert!(first_headers.get("idempotent-replayed").is_none());
    let (again, headers) = create().await;
    assert_eq!(again.status, StatusCode::CREATED);
    assert_eq!(again.body["id"], first.body["id"]);
    assert_eq!(headers.get("idempotent-replayed").unwrap(), "true");
    let organizations = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM profiles WHERE account_id = $1 AND kind = 'organization'"#,
        ana.account_id.get(),
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(organizations, 1);
    let org: una_core::Id = serde_json::from_value(first.body["id"].clone()).unwrap();
    assert_eq!(rows(&pool, org).await.len(), 1);

    // An edit replayed answers as the first time, and changes nothing
    // made since.
    let patch = |value: &str| {
        let body = json!({ "fields": [{ "field": "org_cat", "value": { "type": "select", "value": value } }] });
        let (app, ana) = (&app, &ana);
        async move {
            app.call_with(
                Method::PATCH,
                &format!("/api/v1/profiles/{org}"),
                &ana.auth,
                Some(body),
                &[("idempotency-key", "edit-1")],
            )
            .await
        }
    };
    let (first, _) = patch("5").await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    let reply = edit(
        &app,
        &ana,
        org,
        json!([{ "field": "org_cat", "value": { "type": "select", "value": "6" } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let (again, headers) = patch("5").await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(headers.get("idempotent-replayed").unwrap(), "true");
    assert_eq!(rows(&pool, org).await[0].t.as_deref(), Some("6"));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_values_go_with_it(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[Def {
            unique: true,
            ..Def::new("member_no", "text")
        }],
    )
    .await;
    let ana = app.member("ana").await;
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "member_no", "value": { "type": "text", "value": "A1" } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let left = sqlx::query_scalar!(
        r#"SELECT (SELECT count(*) FROM profile_field_values) + (SELECT count(*) FROM field_unique_values) AS "n!""#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_accounts_values_go_and_its_unique_ones_are_free(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def {
                unique: true,
                ..Def::new("member_no", "text")
            },
            Def::new("plain", "text"),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let text = |v: &str| json!({ "type": "text", "value": v });
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "member_no", "value": text("A1") },
            { "field": "plain", "value": text("personal") },
        ]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    // Her organization's too.
    let reply = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({
                "kind": "organization",
                "display_name": "Ana Co",
                "fields": [{ "field": "org_cat", "value": { "type": "select", "value": "3" } }],
            }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let org: una_core::Id = serde_json::from_value(reply.body["id"].clone()).unwrap();
    // Bob's stay.
    let reply = edit(
        &app,
        &bob,
        bob.profile_id,
        json!([{ "field": "plain", "value": text("his") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let reply = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.body);
    assert!(rows(&pool, ana.profile_id).await.is_empty());
    assert!(rows(&pool, org).await.is_empty());
    let claims = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM field_unique_values WHERE profile_id = ANY($1)"#,
        &[ana.profile_id.get(), org.get()][..],
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(claims, 0);
    assert_eq!(rows(&pool, bob.profile_id).await.len(), 1);

    let reply = edit(
        &app,
        &bob,
        bob.profile_id,
        json!([{ "field": "member_no", "value": text("a1") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

/// Text of `chars` characters from all over the CJK block, three bytes
/// each, in an order that doesn't compress.
fn scattered_cjk(chars: usize, seed: u32) -> String {
    let mut x = seed;
    (0..chars)
        .map(|_| {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            char::from_u32(0x4E00 + (x >> 8) % 0x5000).unwrap()
        })
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn long_unique_values_are_compared_whatever_their_length(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[Def {
            unique: true,
            ..Def::new("motto", "text")
        }],
    )
    .await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    // 2000 characters, 6000 bytes: more than a btree key may hold.
    let long = scattered_cjk(2000, 7);
    assert_eq!(long.len(), 6000);
    let value = json!([{ "field": "motto", "value": { "type": "text", "value": long } }]);
    let reply = edit(&app, &ana, ana.profile_id, value.clone()).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = edit(&app, &bob, bob.profile_id, value).await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert_eq!(problems(&reply), pairs(&[("fields.motto", "taken")]));
    let other = scattered_cjk(2000, 8);
    let reply = edit(
        &app,
        &bob,
        bob.profile_id,
        json!([{ "field": "motto", "value": { "type": "text", "value": other } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn one_line_text_holds_no_line_breaks_of_any_kind(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def::new("cr", "text"),
            Def::new("line_sep", "text"),
            Def::new("para_sep", "text"),
            Def::new("essay", "textarea"),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    let text = |v: &str| json!({ "type": "text", "value": v });
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "cr", "value": text("one\rtwo") },
            { "field": "line_sep", "value": text("one\u{2028}two") },
            { "field": "para_sep", "value": text("one\u{2029}two") },
        ]),
    )
    .await;
    assert_eq!(
        problems(&reply),
        pairs(&[
            ("fields.cr", "invalid_characters"),
            ("fields.line_sep", "invalid_characters"),
            ("fields.para_sep", "invalid_characters"),
        ])
    );
    // Several lines may break them, each kind kept as `\n`.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "essay", "value": { "type": "textarea", "value": "one\rtwo\r\nthree" } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(
        rows(&pool, ana.profile_id).await[0].t.as_deref(),
        Some("one\ntwo\nthree")
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn values_are_freed_whatever_the_field_says_now(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[Def {
            unique: true,
            ..Def::new("member_no", "text")
        }],
    )
    .await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let set = |value: Value| json!([{ "field": "member_no", "value": value }]);
    let text = |v: &str| json!({ "type": "text", "value": v });
    let unique = |on: bool| {
        let pool = pool.clone();
        let app = &app;
        async move {
            sqlx::query("UPDATE field_defs SET unique_values = $1 WHERE name = 'member_no'")
                .bind(on)
                .execute(&pool)
                .await
                .unwrap();
            app.sync().await;
        }
    };

    // Changed while the field is not unique, and cleared.
    for (claimed, then) in [("A1", text("B2")), ("C3", Value::Null)] {
        let reply = edit(&app, &ana, ana.profile_id, set(text(claimed))).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        unique(false).await;
        let reply = edit(&app, &ana, ana.profile_id, set(then)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        unique(true).await;
        let reply = edit(&app, &bob, bob.profile_id, set(text(claimed))).await;
        assert_eq!(reply.status, StatusCode::OK, "{claimed}: {}", reply.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_field_whose_owner_cant_choose_has_its_default_audience(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[Def {
            choosable: true,
            searchable: true,
            ..Def::new("city", "text")
        }],
    )
    .await;
    let ana = app.member("ana").await;
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "value": { "type": "text", "value": "Lyon" }, "audience": "friends" }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let first = &rows(&pool, ana.profile_id).await[0];
    assert_eq!(
        (first.audience.as_str(), first.searchable),
        ("friends", false)
    );

    // The site takes the choice away: the next value has the default.
    sqlx::query("UPDATE field_defs SET audience_choosable = false WHERE name = 'city'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "value": { "type": "text", "value": "Paris" } }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let now = &rows(&pool, ana.profile_id).await[0];
    assert_eq!(
        (now.t.as_deref(), now.audience.as_str(), now.searchable),
        (Some("Paris"), "public", true)
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn profiles_swapping_unique_values_at_once_wait_for_each_other(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[Def {
            unique: true,
            ..Def::new("member_no", "text")
        }],
    )
    .await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let set =
        |v: String| json!([{ "field": "member_no", "value": { "type": "text", "value": v } }]);
    for round in 0..15 {
        let (x, y) = (format!("x{round}"), format!("y{round}"));
        let reply = edit(&app, &ana, ana.profile_id, set(x.clone())).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let reply = edit(&app, &bob, bob.profile_id, set(y.clone())).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        // Each wants the value the other holds: whichever goes first finds
        // it taken, and so does the other, never a deadlock.
        let (a, b) = tokio::join!(
            edit(&app, &ana, ana.profile_id, set(y.clone())),
            edit(&app, &bob, bob.profile_id, set(x.clone())),
        );
        for reply in [&a, &b] {
            assert_eq!(
                reply.status,
                StatusCode::CONFLICT,
                "round {round}: {}",
                reply.body
            );
            assert_eq!(reply.code(), Some("field_value_taken"));
        }
        assert_eq!(
            rows(&pool, ana.profile_id).await[0].t.as_deref(),
            Some(x.as_str())
        );
        assert_eq!(
            rows(&pool, bob.profile_id).await[0].t.as_deref(),
            Some(y.as_str())
        );
    }
}

/// Choosing who sees a field that has no value is refused by name rather
/// than dropped: there is no value for the audience to go with, and
/// nothing else in the write is kept.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_audience_alone_needs_a_value_to_go_with(pool: PgPool) {
    let app = app(&pool).await;
    define(
        &app,
        &pool,
        &[
            Def {
                choosable: true,
                ..Def::new("city", "text")
            },
            Def {
                choosable: true,
                ..Def::new("motto", "text")
            },
        ],
    )
    .await;
    let ana = app.member("ana").await;
    let text = |v: &str| json!({ "type": "text", "value": v });
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([
            { "field": "motto", "value": text("hi") },
            { "field": "city", "audience": "friends" },
        ]),
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(
        problems(&reply),
        pairs(&[("fields.city.audience", "no_value")])
    );
    assert!(rows(&pool, ana.profile_id).await.is_empty());

    // With a value there, the audience alone changes it.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "value": text("Lyon") }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "audience": "friends" }]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(rows(&pool, ana.profile_id).await[0].audience, "friends");
    // Refused whatever else the write does: city's value is cleared in
    // it, but motto still has none, so neither change is kept.
    let reply = edit(
        &app,
        &ana,
        ana.profile_id,
        json!([{ "field": "city", "value": null }, { "field": "motto", "audience": "members" }]),
    )
    .await;
    assert_eq!(
        problems(&reply),
        pairs(&[("fields.motto.audience", "no_value")])
    );
    assert_eq!(
        rows(&pool, ana.profile_id).await.len(),
        1,
        "nothing changed"
    );

    // A new profile has no values, so an audience alone is refused there too.
    let reply = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            json!({
                "email": "cleo@example.com",
                "password": "a long passphrase",
                "display_name": "Cleo",
                "client": "native",
                "fields": [
                    { "field": "gender", "value": { "type": "select", "value": "1" } },
                    { "field": "birthday", "value": { "type": "date", "value": "1990-01-02" } },
                    { "field": "city", "audience": "friends" },
                ],
            }),
        )
        .await;
    assert_eq!(
        problems(&reply),
        pairs(&[("fields.city.audience", "no_value")])
    );
}
