//! Field definitions and lists: seeded as UNA has them, listed for
//! anyone, and read again by every server when the database changes them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_fields::FieldsModule),
        ],
    )
    .await
}

async fn fields(app: &TestApp, kind: &str) -> Vec<Value> {
    let reply = app
        .get(&format!("/api/v1/profiles/fields?kind={kind}"), &Auth::None)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body.as_array().unwrap().clone()
}

fn names(fields: &[Value]) -> Vec<&str> {
    fields.iter().map(|f| f["name"].as_str().unwrap()).collect()
}

fn named<'a>(fields: &'a [Value], name: &str) -> &'a Value {
    fields.iter().find(|f| f["name"] == name).unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn guests_see_the_standard_fields_with_their_choices(pool: PgPool) {
    let app = app(&pool).await;
    let person = fields(&app, "person").await;
    assert_eq!(names(&person), ["gender", "birthday", "last_name"]);

    let gender = named(&person, "gender");
    assert_eq!(gender["type"], "select");
    assert_eq!(gender["label_key"], "form.fields.gender");
    assert_eq!(gender["list"], "Sex");
    // Not asked at sign-up since 20261204000100: an account may be a business's.
    assert_eq!(gender["displays"], json!(["edit", "info"]));
    assert_eq!(gender["required"], false);
    assert_eq!(gender["audience_default"], "public");
    assert_eq!(gender["audience_choosable"], false);
    assert_eq!(gender["module"], "identity");
    assert_eq!(
        gender["choices"],
        json!([
            { "value": "1", "label_key": "list.Sex.1" },
            { "value": "2", "label_key": "list.Sex.2" },
        ])
    );

    let birthday = named(&person, "birthday");
    assert_eq!(birthday["type"], "date");
    assert_eq!(birthday["rules"]["min_age"], 18);
    assert_eq!(birthday["rules"]["max_age"], 99);
    // Rules a field doesn't have are sent as nothing, not left out.
    assert!(birthday["rules"]["pattern"].is_null());
    assert!(
        birthday["rules"]
            .as_object()
            .unwrap()
            .contains_key("pattern")
    );
    assert_eq!(birthday["choices"], json!([]));
    assert!(birthday["list"].is_null());

    // UNA's last name: required, but switched off everywhere.
    let last_name = named(&person, "last_name");
    assert_eq!(last_name["required"], true);
    assert_eq!(last_name["displays"], json!([]));

    let organization = fields(&app, "organization").await;
    assert_eq!(names(&organization), ["org_cat", "join_confirmation"]);
    let category = named(&organization, "org_cat");
    let choices = category["choices"].as_array().unwrap();
    assert_eq!(choices.len(), 35);
    assert_eq!(choices[0]["value"], "1");
    assert_eq!(
        choices[34]["label_key"], "list.bx_organizations_cats.35",
        "in UNA's order"
    );
    assert_eq!(named(&organization, "join_confirmation")["type"], "boolean");

    // Every label and choice is worded in the catalog, with UNA's words.
    let catalog = app.get("/api/v1/i18n/en", &Auth::None).await;
    let messages = &catalog.body["messages"];
    for field in person.iter().chain(&organization) {
        let key = field["label_key"].as_str().unwrap();
        assert!(messages[key].is_string(), "{key} has no words");
        for choice in field["choices"].as_array().unwrap() {
            let key = choice["label_key"].as_str().unwrap();
            assert!(messages[key].is_string(), "{key} has no words");
        }
    }
    assert_eq!(messages["list.Sex.1"], "Man");
    assert_eq!(messages["list.Country.CI"], "Cote d'Ivoire");
    assert_eq!(messages["form.fields.birthday"], "Birthday");
    let countries = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM field_list_values WHERE list_key = 'Country'"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(countries, 246);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_kind_must_be_named(pool: PgPool) {
    let app = app(&pool).await;
    for uri in [
        "/api/v1/profiles/fields",
        "/api/v1/profiles/fields?kind=group",
    ] {
        let reply = app.get(uri, &Auth::None).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(reply.code(), Some("invalid_query"));
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_made_in_sql_reaches_the_server(pool: PgPool) {
    let app = app(&pool).await;
    assert_eq!(
        names(&fields(&app, "person").await),
        ["gender", "birthday", "last_name"]
    );

    // A field added and another moved, as an import or a hand edit would.
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, displays, position, module)
         VALUES (100, 'person', 'nickname', 'text', '{edit}', 1, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE field_defs SET position = 10 WHERE name = 'gender'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        names(&fields(&app, "person").await),
        ["nickname", "birthday", "last_name", "gender"]
    );

    // A list's new value is a new choice.
    sqlx::query("INSERT INTO field_list_values (list_key, value, position) VALUES ('Sex', '3', 4)")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let person = fields(&app, "person").await;
    let values: Vec<&str> = named(&person, "gender")["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["value"].as_str().unwrap())
        .collect();
    assert_eq!(values, ["1", "2", "3"]);

    // Rules the server can't read leave the field out, rather than
    // letting values in unchecked; mended, it is back.
    for broken in [
        json!({ "max_lenght": 10 }),
        json!({ "min_age": 18 }),
        json!({ "pattern": "([a-z]" }),
    ] {
        sqlx::query("UPDATE field_defs SET rules = $1 WHERE name = 'nickname'")
            .bind(&broken)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
        assert_eq!(
            names(&fields(&app, "person").await),
            ["birthday", "last_name", "gender"],
            "{broken}"
        );
    }
    sqlx::query("UPDATE field_defs SET rules = '{\"max_length\": 10}' WHERE name = 'nickname'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let person = fields(&app, "person").await;
    assert_eq!(named(&person, "nickname")["rules"]["max_length"], 10);

    // A deleted field is gone at once, though its row stays a while.
    sqlx::query("UPDATE field_defs SET deleted_at = now() WHERE name = 'nickname'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        names(&fields(&app, "person").await),
        ["birthday", "last_name", "gender"]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_form_lists_at_most_a_hundred_fields(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, position, module)
         SELECT 1000 + n, 'person', 'extra_' || n, 'text', 100 + n, 'custom'
         FROM generate_series(1, 120) n",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let person = fields(&app, "person").await;
    assert_eq!(person.len(), 100);
    // The first by position: the three standard ones, then extras up to 97.
    assert_eq!(person[0]["name"], "gender");
    assert_eq!(person[99]["name"], "extra_97");
    assert_eq!(fields(&app, "organization").await.len(), 2);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_database_refuses_malformed_definitions(pool: PgPool) {
    for (what, sql) in [
        (
            "a name clients can't send",
            "INSERT INTO field_defs (id, form, name, type, module) VALUES (200, 'person', 'Nick Name', 'text', 'custom')",
        ),
        (
            "a name over 32 characters",
            "INSERT INTO field_defs (id, form, name, type, module) VALUES (200, 'person', 'a23456789012345678901234567890123', 'text', 'custom')",
        ),
        (
            "a choice field without a list",
            "INSERT INTO field_defs (id, form, name, type, module) VALUES (200, 'person', 'pick', 'select', 'custom')",
        ),
        (
            "a list on a text field",
            "INSERT INTO field_defs (id, form, name, type, list_key, module) VALUES (200, 'person', 'pick', 'text', 'Sex', 'custom')",
        ),
        (
            "a display that doesn't exist",
            "INSERT INTO field_defs (id, form, name, type, displays, module) VALUES (200, 'person', 'pick', 'text', '{profile}', 'custom')",
        ),
        (
            "the content audience `context`",
            "INSERT INTO field_defs (id, form, name, type, audience_default, module) VALUES (200, 'person', 'pick', 'text', 'context', 'custom')",
        ),
        (
            "unique values of several choices",
            "INSERT INTO field_defs (id, form, name, type, list_key, unique_values, module) VALUES (200, 'person', 'pick', 'checkboxes', 'Sex', true, 'custom')",
        ),
        (
            "a second live field of the same name",
            "INSERT INTO field_defs (id, form, name, type, module) VALUES (200, 'person', 'gender', 'text', 'custom')",
        ),
        (
            "rules that aren't an object",
            "INSERT INTO field_defs (id, form, name, type, rules, module) VALUES (200, 'person', 'pick', 'text', '[]', 'custom')",
        ),
    ] {
        assert!(sqlx::query(sql).execute(&pool).await.is_err(), "{what}");
    }
    // Once deleted, a name may be used again.
    sqlx::query("UPDATE field_defs SET deleted_at = now() WHERE name = 'gender'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, module) VALUES (200, 'person', 'gender', 'text', 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
}
