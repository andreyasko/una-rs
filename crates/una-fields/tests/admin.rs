//! The admin API for fields and lists: what admins change shows in the
//! forms, the fields' list and the catalog at once; types change only
//! within their group and never under values that wouldn't fit; standard
//! fields and lists stay; a deleted field's values go in the background.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_testkit::{Auth, Member, TestApp, racing};

async fn app(pool: &PgPool) -> (TestApp, Member) {
    let app = TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_fields::FieldsModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_admin::AdminModule),
            Arc::new(una_layout::LayoutModule),
        ],
    )
    .await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            StudioSettings {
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
    (app, boss)
}

fn ok(reply: &una_testkit::Reply, status: StatusCode) -> Value {
    assert_eq!(reply.status, status, "{}", reply.body);
    reply.body.clone()
}

fn codes(reply: &una_testkit::Reply) -> Vec<(String, String)> {
    reply.body["errors"]
        .as_array()
        .unwrap_or_else(|| panic!("no errors in {}", reply.body))
        .iter()
        .map(|e| {
            (
                e["field"].as_str().unwrap().to_owned(),
                e["code"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn public_fields(app: &TestApp, kind: &str) -> Vec<Value> {
    let reply = app
        .get(&format!("/api/v1/profiles/fields?kind={kind}"), &Auth::None)
        .await;
    ok(&reply, StatusCode::OK).as_array().unwrap().clone()
}

fn names(fields: &[Value]) -> Vec<String> {
    fields
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_owned())
        .collect()
}

async fn edit_form(app: &TestApp, who: &Member) -> Value {
    let reply = app
        .get(
            &format!("/api/v1/forms/identity.profile?id={}", who.profile_id),
            &who.auth,
        )
        .await;
    ok(&reply, StatusCode::OK)
}

fn form_fields(form: &Value) -> Vec<String> {
    form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| !h["entry"].is_null())
        .map(|h| h["field"].as_str().unwrap().to_owned())
        .collect()
}

async fn catalog(app: &TestApp) -> Value {
    let reply = app.get("/api/v1/i18n/en", &Auth::None).await;
    ok(&reply, StatusCode::OK)["messages"].clone()
}

async fn audits(pool: &PgPool, action: &str) -> i64 {
    sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM admin_audit WHERE action = $1"#,
        action
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn create(app: &TestApp, boss: &Member, body: Value) -> Value {
    let reply = app.post("/api/v1/admin/fields", &boss.auth, body).await;
    ok(&reply, StatusCode::CREATED)
}

async fn set_value(app: &TestApp, who: &Member, field: &str, value: Value) {
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", who.profile_id),
            &who.auth,
            json!({ "fields": [{ "field": field, "value": value }] }),
        )
        .await;
    ok(&reply, StatusCode::OK);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_field_shows_in_the_forms_the_list_and_the_catalog_at_once(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;

    let city = create(
        &app,
        &boss,
        json!({
            "form": "person",
            "name": "city",
            "type": "text",
            "rules": { "max_length": 80 },
            "displays": ["signup", "edit", "info"],
            "audience_default": "members",
            "audience_choosable": true,
            "searchable": true,
            "labels": { "en": "City" },
            "help": { "en": "Where you live." },
        }),
    )
    .await;
    assert_eq!(city["name"], "city");
    assert_eq!(city["type"], "text");
    assert_eq!(city["types"], json!(["text"]));
    assert_eq!(city["module"], "custom");
    assert_eq!(city["standard"], false);
    assert_eq!(city["position"], 6, "after the standard fields");
    assert_eq!(city["labels"], json!({ "en": "City" }));
    assert_eq!(city["help"], json!({ "en": "Where you live." }));
    assert_eq!(city["rules"]["max_length"], 80);
    assert_eq!(audits(&pool, "fields.create").await, 1);

    // Everyone sees it straight away: the fields' list, the edit form, the catalog.
    let fields = public_fields(&app, "person").await;
    assert_eq!(names(&fields), ["gender", "birthday", "last_name", "city"]);
    let listed = &fields[3];
    assert_eq!(listed["label_key"], "form.fields.city");
    assert_eq!(listed["audience_default"], "members");
    assert_eq!(listed["searchable"], true);
    assert_eq!(
        form_fields(&edit_form(&app, &ana).await),
        ["fields.gender", "fields.birthday", "fields.city"]
    );
    let messages = catalog(&app).await;
    assert_eq!(messages["form.fields.city"], "City");
    assert_eq!(messages["form.fields.city.help"], "Where you live.");

    // A profile can say it now.
    set_value(
        &app,
        &ana,
        "city",
        json!({ "type": "text", "value": "Lisbon" }),
    )
    .await;

    // The admin's view, one field or all of a form.
    let one = app
        .get(
            &format!("/api/v1/admin/fields/{}", city["id"].as_str().unwrap()),
            &boss.auth,
        )
        .await;
    assert_eq!(ok(&one, StatusCode::OK)["name"], "city");
    let all = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    let all = ok(&all, StatusCode::OK);
    assert_eq!(all["locales"], json!(["en"]));
    let all = all["fields"].clone();
    assert_eq!(
        names(all.as_array().unwrap()),
        ["gender", "birthday", "last_name", "city"]
    );
    // Standard fields are worded by the built-in catalog.
    assert_eq!(all[0]["labels"], json!({ "en": "Gender" }));
    assert_eq!(all[0]["standard"], true);
    assert_eq!(all[0]["types"], json!(["select", "radio"]));
    assert_eq!(all[1]["types"], json!(["date", "datetime"]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn new_fields_are_checked(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let bad = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({
                "form": "person",
                "name": "Bad-Name",
                "type": "select",
                "rules": { "min_age": 3 },
                "unique": false,
                "visible_to": ["Not A Role"],
                "labels": { "xx": "Nope", "en": "" },
            }),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", bad.body);
    let mut found = codes(&bad);
    found.sort();
    assert_eq!(
        found,
        [
            ("labels.en".to_owned(), "required".to_owned()),
            ("labels.xx".to_owned(), "unserved_locale".to_owned()),
            ("list".to_owned(), "required".to_owned()),
            ("name".to_owned(), "invalid_name".to_owned()),
            ("rules".to_owned(), "invalid_rules".to_owned()),
            ("visible_to".to_owned(), "invalid_roles".to_owned()),
        ]
    );
    let unknown_list = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "pet", "type": "radio", "list": "Pets" }),
        )
        .await;
    assert_eq!(
        codes(&unknown_list),
        [("list".to_owned(), "unknown_list".to_owned())]
    );
    let not_unique = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "bio", "type": "textarea", "unique": true }),
        )
        .await;
    assert_eq!(
        codes(&not_unique),
        [("unique".to_owned(), "not_allowed".to_owned())]
    );
    // A standard field's name is taken in its form only.
    let taken = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "gender", "type": "text" }),
        )
        .await;
    assert_eq!(taken.status, StatusCode::CONFLICT);
    assert_eq!(taken.body["code"], "field_name_taken");
    // Nor in the other form: both would be worded by `form.fields.gender`.
    let shared = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "organization", "name": "gender", "type": "text" }),
        )
        .await;
    assert_eq!(shared.status, StatusCode::CONFLICT, "{}", shared.body);
    assert_eq!(shared.body["code"], "field_name_in_other_form");
    // Roles the site doesn't have.
    let role = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "motto", "type": "text", "visible_to": ["member", "wizard"] }),
        )
        .await;
    assert_eq!(
        codes(&role),
        [("visible_to".to_owned(), "unknown_role".to_owned())]
    );
    // A label with a brace of its own is written `{{`.
    let brace = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "code", "type": "text", "labels": { "en": "Code {x}" } }),
        )
        .await;
    assert_eq!(
        codes(&brace),
        [("labels.en".to_owned(), "invalid_placeholder".to_owned())]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_form_holds_at_most_a_hundred_fields(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    // The standard three and 97 more, made by SQL to save requests.
    sqlx::query!(
        "INSERT INTO field_defs (id, form, name, type, position, module)
         SELECT 1000 + n, 'person', 'f' || n, 'text', 10 + n, 'custom' FROM generate_series(1, 97) n"
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let full = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "one_more", "type": "text" }),
        )
        .await;
    assert_eq!(full.status, StatusCode::CONFLICT);
    assert_eq!(full.body["code"], "field_limit");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn changes_show_at_once_and_labels_go_to_the_catalog(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let city = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "city", "type": "text", "displays": ["edit"], "labels": { "en": "City" } }),
    )
    .await;
    let id = city["id"].as_str().unwrap();
    let changed = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({
                "required": true,
                "displays": ["info", "edit", "info"],
                "visible_to": ["member"],
                "audience_default": "friends",
                "audience_choosable": true,
                "searchable": true,
                "rules": { "min_length": 2, "pattern": "[A-Za-z ]+" },
                "labels": { "en": "Home town" },
                "help": { "en": "Where you grew up." },
            }),
        )
        .await;
    let changed = ok(&changed, StatusCode::OK);
    assert_eq!(
        changed["displays"],
        json!(["edit", "info"]),
        "each once, in order"
    );
    assert_eq!(changed["labels"], json!({ "en": "Home town" }));
    assert_eq!(changed["help"], json!({ "en": "Where you grew up." }));
    assert_eq!(audits(&pool, "fields.update").await, 1);

    let listed = public_fields(&app, "person").await;
    let city = listed.iter().find(|f| f["name"] == "city").unwrap();
    assert_eq!(city["required"], true);
    assert_eq!(city["displays"], json!(["edit", "info"]));
    assert_eq!(city["audience_default"], "friends");
    assert_eq!(city["audience_choosable"], true);
    assert_eq!(city["rules"]["pattern"], "[A-Za-z ]+");
    let messages = catalog(&app).await;
    assert_eq!(messages["form.fields.city"], "Home town");
    let form = edit_form(&app, &ana).await;
    let hint = form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["field"] == "fields.city")
        .unwrap();
    assert_eq!(hint["label_key"], "form.fields.city");
    assert_eq!(
        form["schema"]["required"]
            .as_array()
            .map(|r| r.contains(&json!("fields.city"))),
        Some(true),
        "{form}"
    );

    // A label set back to nothing has no words but the name.
    let cleared = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "labels": { "en": null } }),
        )
        .await;
    assert_eq!(ok(&cleared, StatusCode::OK)["labels"], json!({}));
    assert!(catalog(&app).await["form.fields.city"].is_null());

    // A standard field's label is overridden, then restored.
    let gender = &public_fields(&app, "person").await[0];
    assert_eq!(gender["name"], "gender");
    let all = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    let gender_id = ok(&all, StatusCode::OK)["fields"].clone()[0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let renamed = app
        .patch(
            &format!("/api/v1/admin/fields/{gender_id}"),
            &boss.auth,
            json!({ "labels": { "en": "Sex" } }),
        )
        .await;
    assert_eq!(
        ok(&renamed, StatusCode::OK)["labels"],
        json!({ "en": "Sex" })
    );
    assert_eq!(catalog(&app).await["form.fields.gender"], "Sex");
    let restored = app
        .patch(
            &format!("/api/v1/admin/fields/{gender_id}"),
            &boss.auth,
            json!({ "labels": { "en": null } }),
        )
        .await;
    assert_eq!(
        ok(&restored, StatusCode::OK)["labels"],
        json!({ "en": "Gender" })
    );
    assert_eq!(catalog(&app).await["form.fields.gender"], "Gender");

    // Unknown changes, such as the name, are refused rather than ignored.
    let renamed = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "name": "town" }),
        )
        .await;
    assert_eq!(
        renamed.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        renamed.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn standard_fields_can_be_hidden_but_not_deleted(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let all = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    let gender = ok(&all, StatusCode::OK)["fields"].clone()[0].clone();
    let id = gender["id"].as_str().unwrap();
    let refused = app
        .delete(&format!("/api/v1/admin/fields/{id}"), &boss.auth)
        .await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], "standard_field");

    let hidden = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "displays": [] }),
        )
        .await;
    assert_eq!(ok(&hidden, StatusCode::OK)["displays"], json!([]));
    assert_eq!(
        form_fields(&edit_form(&app, &ana).await),
        ["fields.birthday"]
    );
    // Still listed, as hidden.
    let listed = public_fields(&app, "person").await;
    assert_eq!(listed[0]["name"], "gender");
    assert_eq!(listed[0]["displays"], json!([]));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn types_change_only_within_their_group_and_never_under_values_that_dont_fit(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let all = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    let all = ok(&all, StatusCode::OK)["fields"].clone();
    let gender = all[0]["id"].as_str().unwrap().to_owned();
    let birthday = all[1]["id"].as_str().unwrap().to_owned();
    let patch = |id: &str, body: Value| {
        let uri = format!("/api/v1/admin/fields/{id}");
        let app = &app;
        let auth = boss.auth.clone();
        async move { app.patch(&uri, &auth, body).await }
    };

    // Outside the group: refused.
    let text = patch(&gender, json!({ "type": "text" })).await;
    assert_eq!(
        codes(&text),
        [("type".to_owned(), "unrelated_type".to_owned())]
    );
    let multi = patch(&gender, json!({ "type": "checkboxes" })).await;
    assert_eq!(
        codes(&multi),
        [("type".to_owned(), "unrelated_type".to_owned())]
    );

    // A dropdown becomes buttons with its values as they are.
    set_value(
        &app,
        &ana,
        "gender",
        json!({ "type": "select", "value": "2" }),
    )
    .await;
    let radio = patch(&gender, json!({ "type": "radio" })).await;
    assert_eq!(ok(&radio, StatusCode::OK)["type"], "radio");
    let info = app
        .get(
            &format!("/api/v1/profiles/{}/info", ana.profile_id),
            &Auth::None,
        )
        .await;
    assert_eq!(
        ok(&info, StatusCode::OK)["fields"][0]["value"],
        json!({ "type": "radio", "value": "2" })
    );

    // Another list the value isn't on: refused; one it is on: taken.
    let off = patch(&gender, json!({ "list": "bx_organizations_cats" })).await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    // "2" is a category too, so it fits. A list without "2" doesn't.
    let made = app
        .post(
            "/api/v1/admin/fields/lists",
            &boss.auth,
            json!({ "key": "Pronouns", "values": [{ "value": "he" }, { "value": "she" }] }),
        )
        .await;
    ok(&made, StatusCode::CREATED);
    let unfit = patch(&gender, json!({ "list": "Pronouns" })).await;
    assert_eq!(unfit.status, StatusCode::CONFLICT, "{}", unfit.body);
    assert_eq!(unfit.body["code"], "field_values_dont_fit");
    let no_list = patch(&gender, json!({ "list": "Nope" })).await;
    assert_eq!(
        codes(&no_list),
        [("list".to_owned(), "unknown_list".to_owned())]
    );

    // A date and a date and time are stored apart. Its age rules don't
    // apply to a date and time either, so they go with the change.
    let rules = patch(&birthday, json!({ "type": "datetime" })).await;
    assert_eq!(
        codes(&rules),
        [("rules".to_owned(), "invalid_rules".to_owned())]
    );
    set_value(
        &app,
        &ana,
        "birthday",
        json!({ "type": "date", "value": "1990-04-01" }),
    )
    .await;
    let stored = patch(&birthday, json!({ "type": "datetime", "rules": {} })).await;
    assert_eq!(stored.status, StatusCode::CONFLICT, "{}", stored.body);
    assert_eq!(stored.body["code"], "field_values_dont_fit");
    // Without values it may.
    set_value(&app, &ana, "birthday", Value::Null).await;
    let changed = patch(&birthday, json!({ "type": "datetime", "rules": {} })).await;
    assert_eq!(ok(&changed, StatusCode::OK)["type"], "datetime");
    assert_eq!(public_fields(&app, "person").await[1]["type"], "datetime");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fields_are_put_in_order(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let city = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "city", "type": "text", "displays": ["edit"] }),
    )
    .await;
    let all = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    let ids: Vec<String> = ok(&all, StatusCode::OK)["fields"]
        .clone()
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["id"].as_str().unwrap().to_owned())
        .collect();
    let city_id = city["id"].as_str().unwrap().to_owned();
    assert_eq!(ids[3], city_id);
    let order = vec![
        city_id.clone(),
        ids[0].clone(),
        ids[1].clone(),
        ids[2].clone(),
    ];
    let reordered = app
        .put(
            "/api/v1/admin/fields/order",
            &boss.auth,
            json!({ "form": "person", "fields": order }),
        )
        .await;
    let reordered = ok(&reordered, StatusCode::OK)["fields"].clone();
    assert_eq!(
        names(reordered.as_array().unwrap()),
        ["city", "gender", "birthday", "last_name"]
    );
    assert_eq!(reordered[0]["position"], 0);
    assert_eq!(audits(&pool, "fields.reorder").await, 1);
    assert_eq!(
        names(&public_fields(&app, "person").await),
        ["city", "gender", "birthday", "last_name"]
    );
    assert_eq!(
        form_fields(&edit_form(&app, &ana).await),
        ["fields.city", "fields.gender", "fields.birthday"]
    );

    // Every field once, or nothing changes.
    for wrong in [
        json!([city_id, ids[0]]),
        json!([city_id, city_id, ids[0], ids[1], ids[2]]),
        json!([ids[0], ids[1], ids[2], "1"]),
    ] {
        let reply = app
            .put(
                "/api/v1/admin/fields/order",
                &boss.auth,
                json!({ "form": "person", "fields": wrong }),
            )
            .await;
        assert_eq!(
            codes(&reply),
            [("fields".to_owned(), "mismatch".to_owned())]
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_fields_values_are_removed_in_the_background(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    let city = create(
        &app,
        &boss,
        json!({
            "form": "person", "name": "badge", "type": "text", "unique": true,
            "displays": ["edit", "info"], "labels": { "en": "Badge" }, "help": { "en": "On your card." },
        }),
    )
    .await;
    let id = city["id"].as_str().unwrap().to_owned();
    set_value(
        &app,
        &ana,
        "badge",
        json!({ "type": "text", "value": "A-1" }),
    )
    .await;
    set_value(
        &app,
        &bea,
        "badge",
        json!({ "type": "text", "value": "B-2" }),
    )
    .await;
    let field_id: i64 = id.parse().unwrap();
    let count = |table: &'static str| {
        let pool = pool.clone();
        async move {
            let (values, claims) = sqlx::query_as::<_, (i64, i64)>(
                "SELECT (SELECT count(*) FROM profile_field_values WHERE field_id = $1),
                        (SELECT count(*) FROM field_unique_values WHERE field_id = $1)",
            )
            .bind(field_id)
            .fetch_one(&pool)
            .await
            .unwrap();
            if table == "profile_field_values" {
                values
            } else {
                claims
            }
        }
    };
    assert_eq!(count("profile_field_values").await, 2);
    assert_eq!(count("field_unique_values").await, 2);

    let deleted = app
        .delete(&format!("/api/v1/admin/fields/{id}"), &boss.auth)
        .await;
    ok(&deleted, StatusCode::NO_CONTENT);
    assert_eq!(audits(&pool, "fields.delete").await, 1);

    // Gone from every form and read at once, though its rows are still there.
    assert_eq!(
        names(&public_fields(&app, "person").await),
        ["gender", "birthday", "last_name"]
    );
    assert_eq!(
        form_fields(&edit_form(&app, &ana).await),
        ["fields.gender", "fields.birthday"]
    );
    let info = app
        .get(
            &format!("/api/v1/profiles/{}/info", ana.profile_id),
            &Auth::None,
        )
        .await;
    assert_eq!(ok(&info, StatusCode::OK)["fields"], json!([]));
    let gone = app
        .get(&format!("/api/v1/admin/fields/{id}"), &boss.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let write = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "fields": [{ "field": "badge", "value": { "type": "text", "value": "C" } }] }),
        )
        .await;
    assert_eq!(
        codes(&write),
        [("fields[0].field".to_owned(), "unknown_field".to_owned())]
    );
    assert_eq!(count("profile_field_values").await, 2);
    // The name is taken until the values are gone.
    let again = app
        .post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": "badge", "type": "number" }),
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.body["code"], "field_name_taken");
    // Deleting it twice finds nothing.
    let twice = app
        .delete(&format!("/api/v1/admin/fields/{id}"), &boss.auth)
        .await;
    assert_eq!(twice.status, StatusCode::NOT_FOUND);

    // The job (run twice, as every job is in tests) removes the rows, the
    // claims and the definition, and the site's words for its label.
    app.kernel.run_pending().await.unwrap();
    assert_eq!(count("profile_field_values").await, 0);
    assert_eq!(count("field_unique_values").await, 0);
    let defs = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM field_defs WHERE id = $1"#,
        field_id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(defs, 0);
    let words = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM i18n_messages WHERE key LIKE 'form.fields.badge%'"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(words, 0);
    assert!(catalog(&app).await["form.fields.badge"].is_null());
    // The other profile's values are untouched, and the name is free.
    create(
        &app,
        &boss,
        json!({ "form": "person", "name": "badge", "type": "number" }),
    )
    .await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_daily_sweep_finishes_what_a_purge_left(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let city = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "city", "type": "text", "displays": ["edit"] }),
    )
    .await;
    let id: i64 = city["id"].as_str().unwrap().parse().unwrap();
    // Tombstoned without its job, as if the job had given up.
    sqlx::query!("UPDATE field_defs SET deleted_at = now() WHERE id = $1", id)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query!(
        "INSERT INTO jobs (id, kind, payload, max_attempts) VALUES (1, 'fields.purge_deleted', 'null', 3)"
    )
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM field_defs WHERE id = $1"#,
        id
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn lists_and_their_values(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let made = app
        .post(
            "/api/v1/admin/fields/lists",
            &boss.auth,
            json!({
                "key": "Diet",
                "labels": { "en": "Diet" },
                "values": [
                    { "value": "vegan", "labels": { "en": "Vegan" } },
                    { "value": "omni", "labels": { "en": "Anything" } },
                ],
            }),
        )
        .await;
    let made = ok(&made, StatusCode::CREATED);
    assert_eq!(made["key"], "Diet");
    assert_eq!(made["standard"], false);
    assert_eq!(made["labels"], json!({ "en": "Diet" }));
    assert_eq!(made["size"], 2);
    assert_eq!(made["values"][1]["label_key"], "list.Diet.omni");
    assert_eq!(made["values"][1]["labels"], json!({ "en": "Anything" }));
    assert_eq!(audits(&pool, "fields.list_create").await, 1);
    let taken = app
        .post(
            "/api/v1/admin/fields/lists",
            &boss.auth,
            json!({ "key": "Diet" }),
        )
        .await;
    assert_eq!(taken.body["code"], "field_list_taken");

    create(
        &app,
        &boss,
        json!({ "form": "person", "name": "diet", "type": "checkboxes", "list": "Diet", "displays": ["edit", "info"] }),
    )
    .await;

    // A value added, worded, and put first.
    let added = app
        .post(
            "/api/v1/admin/fields/lists/Diet/values",
            &boss.auth,
            json!({ "value": "veggie", "labels": { "en": "Vegetarian" } }),
        )
        .await;
    assert_eq!(ok(&added, StatusCode::CREATED)["size"], 3);
    let twice = app
        .post(
            "/api/v1/admin/fields/lists/Diet/values",
            &boss.auth,
            json!({ "value": "veggie" }),
        )
        .await;
    assert_eq!(twice.body["code"], "field_list_value_taken");
    let relabelled = app
        .patch(
            "/api/v1/admin/fields/lists/Diet/values/omni",
            &boss.auth,
            json!({ "labels": { "en": "Omnivore" } }),
        )
        .await;
    assert_eq!(
        ok(&relabelled, StatusCode::OK)["values"][1]["labels"],
        json!({ "en": "Omnivore" })
    );
    let reordered = app
        .put(
            "/api/v1/admin/fields/lists/Diet/order",
            &boss.auth,
            json!({ "values": ["veggie", "vegan", "omni"] }),
        )
        .await;
    let reordered = ok(&reordered, StatusCode::OK);
    let values: Vec<&str> = reordered["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["value"].as_str().unwrap())
        .collect();
    assert_eq!(values, ["veggie", "vegan", "omni"]);
    let mismatch = app
        .put(
            "/api/v1/admin/fields/lists/Diet/order",
            &boss.auth,
            json!({ "values": ["veggie", "vegan"] }),
        )
        .await;
    assert_eq!(
        codes(&mismatch),
        [("values".to_owned(), "mismatch".to_owned())]
    );

    // The fields' list and the catalog have it all.
    let diet = public_fields(&app, "person")
        .await
        .into_iter()
        .find(|f| f["name"] == "diet")
        .unwrap();
    let choices: Vec<&str> = diet["choices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["value"].as_str().unwrap())
        .collect();
    assert_eq!(choices, ["veggie", "vegan", "omni"]);
    let messages = catalog(&app).await;
    assert_eq!(messages["list.Diet.omni"], "Omnivore");
    assert_eq!(messages["list.Diet"], "Diet");

    // A value someone chose stays; one no one did goes, with its words.
    set_value(
        &app,
        &ana,
        "diet",
        json!({ "type": "checkboxes", "values": ["vegan"] }),
    )
    .await;
    let used = app
        .delete("/api/v1/admin/fields/lists/Diet/values/vegan", &boss.auth)
        .await;
    assert_eq!(used.status, StatusCode::CONFLICT);
    assert_eq!(used.body["code"], "field_list_value_in_use");
    let unused = app
        .delete("/api/v1/admin/fields/lists/Diet/values/omni", &boss.auth)
        .await;
    ok(&unused, StatusCode::NO_CONTENT);
    assert!(catalog(&app).await["list.Diet.omni"].is_null());
    let missing = app
        .delete("/api/v1/admin/fields/lists/Diet/values/omni", &boss.auth)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    // Lists: the standard ones stay, and so does one a field draws from.
    let lists = app.get("/api/v1/admin/fields/lists", &boss.auth).await;
    let lists = ok(&lists, StatusCode::OK);
    assert_eq!(lists["locales"], json!(["en"]));
    let lists = lists["lists"].clone();
    let keys: Vec<&str> = lists
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["Country", "Diet", "Sex", "bx_organizations_cats"]);
    let sex = &lists[2];
    assert_eq!(sex["standard"], true);
    assert_eq!(sex["used_by"], json!(["person.gender"]));
    assert_eq!(lists[1]["used_by"], json!(["person.diet"]));
    let one = app.get("/api/v1/admin/fields/lists/Sex", &boss.auth).await;
    assert_eq!(
        ok(&one, StatusCode::OK)["values"][0]["labels"],
        json!({ "en": "Man" })
    );
    let standard = app
        .delete("/api/v1/admin/fields/lists/Sex", &boss.auth)
        .await;
    assert_eq!(standard.body["code"], "standard_field_list");
    let in_use = app
        .delete("/api/v1/admin/fields/lists/Diet", &boss.auth)
        .await;
    assert_eq!(in_use.body["code"], "field_list_in_use");
    let spare = app
        .post(
            "/api/v1/admin/fields/lists",
            &boss.auth,
            json!({ "key": "Spare", "labels": { "en": "Spare" }, "values": [{ "value": "a", "labels": { "en": "A" } }] }),
        )
        .await;
    ok(&spare, StatusCode::CREATED);
    let renamed = app
        .patch(
            "/api/v1/admin/fields/lists/Spare",
            &boss.auth,
            json!({ "labels": { "en": "Extra" } }),
        )
        .await;
    assert_eq!(
        ok(&renamed, StatusCode::OK)["labels"],
        json!({ "en": "Extra" })
    );
    let dropped = app
        .delete("/api/v1/admin/fields/lists/Spare", &boss.auth)
        .await;
    ok(&dropped, StatusCode::NO_CONTENT);
    let messages = catalog(&app).await;
    assert!(messages["list.Spare"].is_null() && messages["list.Spare.a"].is_null());
    assert_eq!(audits(&pool, "fields.list_delete").await, 1);
    assert_eq!(audits(&pool, "fields.list_value_delete").await, 1);
    assert_eq!(audits(&pool, "fields.list_reorder").await, 1);
    assert_eq!(audits(&pool, "fields.list_value_update").await, 1);
    assert_eq!(audits(&pool, "fields.list_value_add").await, 1);
    assert_eq!(audits(&pool, "fields.list_update").await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_list_holds_at_most_two_hundred_values(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    // UNA's countries are over it: kept, but the list can't grow.
    let full = app
        .post(
            "/api/v1/admin/fields/lists/Country/values",
            &boss.auth,
            json!({ "value": "XX" }),
        )
        .await;
    assert_eq!(full.status, StatusCode::CONFLICT);
    assert_eq!(full.body["code"], "field_list_value_limit");
    let values: Vec<Value> = (0..201)
        .map(|n| json!({ "value": format!("v{n}") }))
        .collect();
    let many = app
        .post(
            "/api/v1/admin/fields/lists",
            &boss.auth,
            json!({ "key": "Many", "values": values }),
        )
        .await;
    assert_eq!(codes(&many), [("values".to_owned(), "too_many".to_owned())]);
}

/// Every admin route: guests aren't signed in, members aren't admins, and
/// an admin's change needs a recent confirmation.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_admins_who_confirmed_change_fields(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let all = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    let id = ok(&all, StatusCode::OK)["fields"].clone()[2]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let reads = [
        "/api/v1/admin/fields?form=person".to_owned(),
        format!("/api/v1/admin/fields/{id}"),
        "/api/v1/admin/fields/lists".to_owned(),
        "/api/v1/admin/fields/lists/Sex".to_owned(),
    ];
    let writes: Vec<(Method, String, Value)> = vec![
        (
            Method::POST,
            "/api/v1/admin/fields".into(),
            json!({ "form": "person", "name": "city", "type": "text" }),
        ),
        (
            Method::PATCH,
            format!("/api/v1/admin/fields/{id}"),
            json!({ "required": false }),
        ),
        (
            Method::DELETE,
            format!("/api/v1/admin/fields/{id}"),
            Value::Null,
        ),
        (
            Method::PUT,
            "/api/v1/admin/fields/order".into(),
            json!({ "form": "person", "fields": [] }),
        ),
        (
            Method::POST,
            "/api/v1/admin/fields/lists".into(),
            json!({ "key": "Diet" }),
        ),
        (
            Method::PATCH,
            "/api/v1/admin/fields/lists/Sex".into(),
            json!({ "labels": {} }),
        ),
        (
            Method::DELETE,
            "/api/v1/admin/fields/lists/Sex".into(),
            Value::Null,
        ),
        (
            Method::POST,
            "/api/v1/admin/fields/lists/Sex/values".into(),
            json!({ "value": "3" }),
        ),
        (
            Method::PATCH,
            "/api/v1/admin/fields/lists/Sex/values/1".into(),
            json!({ "labels": {} }),
        ),
        (
            Method::DELETE,
            "/api/v1/admin/fields/lists/Sex/values/1".into(),
            Value::Null,
        ),
        (
            Method::PUT,
            "/api/v1/admin/fields/lists/Sex/order".into(),
            json!({ "values": ["2", "1"] }),
        ),
    ];
    let body = |b: &Value| (!b.is_null()).then(|| b.clone());
    for uri in &reads {
        assert_eq!(
            app.get(uri, &Auth::None).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
        let member = app.get(uri, &ana.auth).await;
        assert_eq!(member.status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(member.body["code"], "permission_denied");
    }
    for (method, uri, b) in &writes {
        let guest = app.call(method.clone(), uri, &Auth::None, body(b)).await;
        assert_eq!(guest.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
        let member = app.call(method.clone(), uri, &ana.auth, body(b)).await;
        assert_eq!(member.status, StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(member.body["code"], "permission_denied", "{method} {uri}");
    }
    // An admin who hasn't confirmed lately may look, not change.
    let cleo = app.member("cleo").await;
    app.grant(&cleo, "admin").await;
    app.grant_studio(&cleo, "owner").await;
    for uri in &reads {
        assert_eq!(
            app.get(uri, &cleo.auth).await.status,
            StatusCode::OK,
            "{uri}"
        );
    }
    for (method, uri, b) in &writes {
        let unconfirmed = app.call(method.clone(), uri, &cleo.auth, body(b)).await;
        assert_eq!(unconfirmed.status, StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(
            unconfirmed.body["code"], "confirmation_required",
            "{method} {uri}"
        );
    }
    let changed = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM admin_audit WHERE action LIKE 'fields.%'"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(changed, 0, "nothing was changed");
    assert_eq!(
        names(&public_fields(&app, "person").await),
        ["gender", "birthday", "last_name"]
    );
}

/// Labels go only under the languages the site has, by their exact tag:
/// a request can't spread words over tags no one reads.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn labels_are_only_for_the_sites_languages(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    for tag in ["en-zz", "en-US", "fr"] {
        let reply = app
            .post(
                "/api/v1/admin/fields",
                &boss.auth,
                json!({ "form": "person", "name": "motto", "type": "text", "labels": { (tag): "Motto" } }),
            )
            .await;
        assert_eq!(
            codes(&reply),
            [(format!("labels.{tag}"), "unserved_locale".to_owned())],
            "{tag}"
        );
    }
    // The served tag in another case is the same language, written once.
    let field = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "motto", "type": "text", "labels": { "EN": "Motto" } }),
    )
    .await;
    assert_eq!(field["labels"], json!({ "en": "Motto" }));
    let twice = app
        .patch(
            &format!("/api/v1/admin/fields/{}", field["id"].as_str().unwrap()),
            &boss.auth,
            json!({ "labels": { "en": "One", "EN": "Two" } }),
        )
        .await;
    assert_eq!(
        twice.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        twice.body
    );
    let stored = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM i18n_messages WHERE key LIKE 'form.fields.motto%'"#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, 1);
}

/// Letting owners choose who sees a field doesn't hand back what each
/// value stored before: it keeps the audience it had a moment ago.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn letting_owners_choose_keeps_what_values_showed(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ana = app.member("ana").await;
    let field = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "city", "type": "text", "displays": ["edit", "info"] }),
    )
    .await;
    let uri = format!("/api/v1/admin/fields/{}", field["id"].as_str().unwrap());
    // Fixed and public: the value is stored public.
    set_value(
        &app,
        &ana,
        "city",
        json!({ "type": "text", "value": "Lisbon" }),
    )
    .await;
    let info = |auth: Auth| {
        let app = &app;
        let uri = format!("/api/v1/profiles/{}/info", ana.profile_id);
        async move { ok(&app.get(&uri, &auth).await, StatusCode::OK)["fields"].clone() }
    };
    assert_eq!(info(Auth::None).await.as_array().unwrap().len(), 1);
    // The site makes it private; the stored audience still says public.
    ok(
        &app.patch(&uri, &boss.auth, json!({ "audience_default": "private" }))
            .await,
        StatusCode::OK,
    );
    assert_eq!(info(Auth::None).await, json!([]));
    // Owners may choose now: the value keeps private until Ana chooses.
    ok(
        &app.patch(&uri, &boss.auth, json!({ "audience_choosable": true }))
            .await,
        StatusCode::OK,
    );
    assert_eq!(
        info(Auth::None).await,
        json!([]),
        "a guest still can't see it"
    );
    let stored = sqlx::query_scalar!(
        r#"SELECT audience::text AS "a!" FROM profile_field_values WHERE profile_id = $1"#,
        ana.profile_id.get()
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(stored, "private");
    assert_eq!(info(ana.auth.clone()).await[0]["audience"], "private");
}

/// Rules the server can't read stay as they are, shown as unreadable,
/// until a change sends new ones.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rules_that_dont_decode_are_kept_and_flagged(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let field = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "city", "type": "text", "displays": ["edit"] }),
    )
    .await;
    let id: i64 = field["id"].as_str().unwrap().parse().unwrap();
    let uri = format!("/api/v1/admin/fields/{id}");
    sqlx::query!(
        r#"UPDATE field_defs SET rules = '{"max_lenght": 5}' WHERE id = $1"#,
        id
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let read = ok(&app.get(&uri, &boss.auth).await, StatusCode::OK);
    assert_eq!(read["rules_invalid"], true);
    // Another change leaves them be.
    let changed = ok(
        &app.patch(&uri, &boss.auth, json!({ "required": true }))
            .await,
        StatusCode::OK,
    );
    assert_eq!(changed["rules_invalid"], true);
    let rules = sqlx::query_scalar!("SELECT rules FROM field_defs WHERE id = $1", id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rules, json!({ "max_lenght": 5 }));
    // Sending rules replaces them.
    let fixed = ok(
        &app.patch(&uri, &boss.auth, json!({ "rules": { "max_length": 5 } }))
            .await,
        StatusCode::OK,
    );
    assert_eq!(fixed["rules_invalid"], false);
    assert_eq!(fixed["rules"]["max_length"], 5);
}

/// Admins adding the hundredth field at once: one gets it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn concurrent_admins_dont_pass_the_limit(pool: PgPool) {
    let (app, boss) = app(&racing(&pool)).await;
    sqlx::query!(
        "INSERT INTO field_defs (id, form, name, type, position, module)
         SELECT 1000 + n, 'person', 'f' || n, 'text', 10 + n, 'custom' FROM generate_series(1, 96) n"
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let replies = futures::future::join_all((0..4).map(|n| {
        app.post(
            "/api/v1/admin/fields",
            &boss.auth,
            json!({ "form": "person", "name": format!("last_{n}"), "type": "text" }),
        )
    }))
    .await;
    let created = replies
        .iter()
        .filter(|r| r.status == StatusCode::CREATED)
        .count();
    assert_eq!(
        created,
        1,
        "{:?}",
        replies.iter().map(|r| &r.body).collect::<Vec<_>>()
    );
    assert!(
        replies
            .iter()
            .filter(|r| r.status != StatusCode::CREATED)
            .all(|r| r.body["code"] == "field_limit")
    );
}

/// A list a deleted field still holds says so, and can't go until the
/// field's values are gone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_field_holds_its_list_until_purged(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    ok(
        &app.post(
            "/api/v1/admin/fields/lists",
            &boss.auth,
            json!({ "key": "Diet", "values": [{ "value": "vegan" }] }),
        )
        .await,
        StatusCode::CREATED,
    );
    let field = create(
        &app,
        &boss,
        json!({ "form": "person", "name": "diet", "type": "radio", "list": "Diet", "displays": ["edit"] }),
    )
    .await;
    ok(
        &app.delete(
            &format!("/api/v1/admin/fields/{}", field["id"].as_str().unwrap()),
            &boss.auth,
        )
        .await,
        StatusCode::NO_CONTENT,
    );
    let list = ok(
        &app.get("/api/v1/admin/fields/lists/Diet", &boss.auth).await,
        StatusCode::OK,
    );
    assert_eq!(list["used_by"], json!(["person.diet"]));
    assert_eq!(list["being_deleted"], json!(["person.diet"]));
    let held = app
        .delete("/api/v1/admin/fields/lists/Diet", &boss.auth)
        .await;
    assert_eq!(held.body["code"], "field_list_in_use");
    app.kernel.run_pending().await.unwrap();
    let list = ok(
        &app.get("/api/v1/admin/fields/lists/Diet", &boss.auth).await,
        StatusCode::OK,
    );
    assert_eq!(list["used_by"], json!([]));
    ok(
        &app.delete("/api/v1/admin/fields/lists/Diet", &boss.auth)
            .await,
        StatusCode::NO_CONTENT,
    );
}

/// Two fields of one name, one per form (as an imported site may have):
/// purging both removes their shared label, whichever goes last.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn purging_same_named_fields_removes_their_label(pool: PgPool) {
    let (app, _boss) = app(&pool).await;
    sqlx::query!(
        "INSERT INTO field_defs (id, form, name, type, module, deleted_at) VALUES
             (900, 'person', 'motto', 'text', 'custom', now()),
             (901, 'organization', 'motto', 'text', 'custom', now())"
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ('en', 'form.fields.motto', 'Motto', 'admin')"
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query!(
        "INSERT INTO jobs (id, kind, payload, max_attempts) VALUES
             (1, 'fields.purge_field', '{\"field\": \"900\"}', 3),
             (2, 'fields.purge_field', '{\"field\": \"901\"}', 3)"
    )
    .execute(&pool)
    .await
    .unwrap();
    app.kernel.run_pending().await.unwrap();
    let left = sqlx::query_scalar!(
        r#"SELECT (SELECT count(*) FROM field_defs WHERE name = 'motto')
                + (SELECT count(*) FROM i18n_messages WHERE key = 'form.fields.motto') AS "n!""#
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
}

/// Labels are taken in the languages the site has taken up: one an admin
/// added as much as a built-in one it switched on, switched off since or
/// not, and none of any other.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn labels_follow_the_languages_the_site_has(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let ukrainian = json!({
        "form": "person", "name": "harbour", "type": "text", "displays": ["edit"],
        "labels": { "en": "Harbour", "uk": "Гавань" },
    });
    let refused = app
        .post("/api/v1/admin/fields", &boss.auth, ukrainian.clone())
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&refused),
        [("labels.uk".to_owned(), "unserved_locale".to_owned())]
    );

    // The site adds Ukrainian: the same request is taken, and the label is
    // in Ukrainian's catalog.
    let added = app
        .post(
            "/api/v1/admin/i18n/languages",
            &boss.auth,
            json!({ "locale": "uk" }),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.body);
    let harbour = create(&app, &boss, ukrainian).await;
    assert_eq!(
        harbour["labels"],
        json!({ "en": "Harbour", "uk": "Гавань" })
    );
    let list = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    assert_eq!(list.body["locales"], json!(["en", "uk"]));
    let catalog = app.get("/api/v1/i18n/uk", &Auth::None).await;
    assert_eq!(catalog.body["messages"]["form.fields.harbour"], "Гавань");
    // By its exact tag: a region isn't a language the site has.
    let id = harbour["id"].as_str().unwrap();
    let regional = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "labels": { "uk-UA": "Порт" } }),
        )
        .await;
    assert_eq!(
        codes(&regional),
        [("labels.uk-UA".to_owned(), "unserved_locale".to_owned())]
    );

    // Switched off, Ukrainian is still one of the site's languages: its
    // labels are kept and can be written, to be ready when it goes back
    // on. Nobody is served them meanwhile.
    let off = app
        .patch(
            "/api/v1/admin/i18n/languages/uk",
            &boss.auth,
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    let reworded = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "labels": { "uk": "Порт", "en": "Home port" } }),
        )
        .await;
    assert_eq!(
        ok(&reworded, StatusCode::OK)["labels"],
        json!({ "en": "Home port", "uk": "Порт" })
    );
    let list = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    assert_eq!(list.body["locales"], json!(["en", "uk"]));
    assert_eq!(
        app.get("/api/v1/i18n/uk", &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    // The wording's keys list it as this module's, not theirs to set.
    let keys = app
        .get(
            "/api/v1/admin/i18n/keys?locale=uk&q=form.fields.harbour",
            &boss.auth,
        )
        .await;
    let harbour = &keys.body["items"][0];
    assert_eq!(
        (
            &harbour["module"],
            &harbour["message"],
            &harbour["editable"],
            &harbour["orphaned"]
        ),
        (
            &json!("fields"),
            &json!("Порт"),
            &json!(false),
            &json!(false)
        )
    );
    let theirs = app
        .delete("/api/v1/admin/i18n/uk/form.fields.harbour", &boss.auth)
        .await;
    assert_eq!(theirs.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Deleted, the language takes its labels with it and takes no more.
    let deleted = app
        .delete("/api/v1/admin/i18n/languages/uk", &boss.auth)
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM i18n_messages WHERE locale = 'uk'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);
    let refused = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "labels": { "uk": "Порт" } }),
        )
        .await;
    assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        codes(&refused),
        [("labels.uk".to_owned(), "unserved_locale".to_owned())]
    );
    let list = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    assert_eq!(list.body["locales"], json!(["en"]));

    // Russian, which the server ships a catalog for, is offered to the
    // site and not one of its languages until it takes it up: its fields
    // aren't labelled in it meanwhile.
    let offered = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "labels": { "ru": "Гавань" } }),
        )
        .await;
    assert_eq!(
        codes(&offered),
        [("labels.ru".to_owned(), "unserved_locale".to_owned())]
    );
    let on = app
        .patch(
            "/api/v1/admin/i18n/languages/ru",
            &boss.auth,
            json!({ "enabled": true }),
        )
        .await;
    assert_eq!(on.status, StatusCode::OK, "{}", on.body);
    let labelled = app
        .patch(
            &format!("/api/v1/admin/fields/{id}"),
            &boss.auth,
            json!({ "labels": { "ru": "Гавань" } }),
        )
        .await;
    assert_eq!(
        ok(&labelled, StatusCode::OK)["labels"],
        json!({ "en": "Home port", "ru": "Гавань" })
    );
    let list = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    assert_eq!(list.body["locales"], json!(["en", "ru"]));
    // The built-in fields come worded in it, from the catalog.
    let russian = app.get("/api/v1/i18n/ru", &Auth::None).await;
    assert_eq!(
        (
            &russian.body["messages"]["form.fields.harbour"],
            &russian.body["messages"]["form.fields.birthday"],
            &russian.body["messages"]["list.Country.FR"]
        ),
        (&json!("Гавань"), &json!("День рождения"), &json!("Франция"))
    );
    // Switched off again, it is still one the site took up.
    let off = app
        .patch(
            "/api/v1/admin/i18n/languages/ru",
            &boss.auth,
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.body);
    let list = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await;
    assert_eq!(list.body["locales"], json!(["en", "ru"]));
}

/// Putting the site's languages in order takes none it was only offered:
/// after it Russian has no row, no column in the field editor, and can
/// still become the default. Becoming the default takes it, switched on,
/// and it stays taken when the default moves back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn ordering_takes_no_language_and_the_default_takes_its_own(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let locales = || async {
        app.get("/api/v1/admin/fields?form=person", &boss.auth)
            .await
            .body["locales"]
            .clone()
    };
    let russian_row = || async {
        sqlx::query_scalar::<_, bool>("SELECT enabled FROM i18n_languages WHERE locale = 'ru'")
            .fetch_optional(&pool)
            .await
            .unwrap()
    };
    let set_default = |locale: &'static str| {
        let app = &app;
        let boss = &boss;
        async move {
            app.put(
                "/api/v1/admin/settings/site",
                &boss.auth,
                json!({ "name": "UNA", "default_locale": locale }),
            )
            .await
        }
    };

    // A fresh site, and its languages put in order, Russian named.
    let ordered = app
        .put(
            "/api/v1/admin/i18n/languages/order",
            &boss.auth,
            json!({ "locales": ["ru", "en"] }),
        )
        .await;
    assert_eq!(ordered.status, StatusCode::OK, "{}", ordered.body);
    assert_eq!(russian_row().await, None, "no row for Russian");
    assert_eq!(locales().await, json!(["en"]), "no column for it");
    let harbour = json!({
        "form": "person", "name": "harbour", "type": "text", "displays": ["edit"],
        "labels": { "en": "Harbour", "ru": "Гавань" },
    });
    let refused = app
        .post("/api/v1/admin/fields", &boss.auth, harbour.clone())
        .await;
    assert_eq!(
        codes(&refused),
        [("labels.ru".to_owned(), "unserved_locale".to_owned())]
    );

    // It can still become the default, which takes it.
    let saved = set_default("ru").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(russian_row().await, Some(true), "its row, switched on");
    assert_eq!(locales().await, json!(["ru", "en"]));
    let harbour = create(&app, &boss, harbour).await;
    assert_eq!(
        harbour["labels"],
        json!({ "en": "Harbour", "ru": "Гавань" })
    );
    let ana = app.member("ana").await;
    let chosen = app
        .patch("/api/v1/me", &ana.auth, json!({ "locale": "ru-RU" }))
        .await;
    assert_eq!(chosen.body["locale"], "ru", "{}", chosen.body);

    // The default moves back to English: nothing of Russian is stranded.
    let saved = set_default("en").await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    assert_eq!(russian_row().await, Some(true));
    assert_eq!(locales().await, json!(["en", "ru"]));
    let listed = app
        .get("/api/v1/admin/fields?form=person", &boss.auth)
        .await
        .body;
    let field = listed["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "harbour")
        .unwrap();
    assert_eq!(field["labels"], json!({ "en": "Harbour", "ru": "Гавань" }));
    let catalog = app.get("/api/v1/i18n/ru-RU", &Auth::None).await;
    assert_eq!(catalog.status, StatusCode::OK, "{}", catalog.body);
    assert_eq!(catalog.body["messages"]["form.fields.harbour"], "Гавань");
    let me = app.get("/api/v1/me", &ana.auth).await;
    assert_eq!(me.body["account"]["locale"], "ru", "still hers");

    // Taken without being served, to label fields before it goes public:
    // a change of its name, or switching it off, gives a built-in
    // language its row.
    sqlx::query("DELETE FROM i18n_languages")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(locales().await, json!(["en"]));
    let taken = app
        .patch(
            "/api/v1/admin/i18n/languages/ru",
            &boss.auth,
            json!({ "enabled": false }),
        )
        .await;
    assert_eq!(taken.status, StatusCode::OK, "{}", taken.body);
    assert_eq!(russian_row().await, Some(false));
    assert_eq!(locales().await, json!(["en", "ru"]));
    assert_eq!(
        app.get("/api/v1/i18n/ru", &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
}
