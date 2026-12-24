//! The profile forms with the site's fields: added when `GET /forms/{name}`
//! serves them, as soon as a field is defined; the edit form filled with
//! the profile's values and audiences; and what a client sends back from
//! them saved.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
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
    .await
}

async fn form(app: &TestApp, name: &str, auth: &Auth) -> Value {
    let reply = app.get(&format!("/api/v1/forms/{name}"), auth).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

/// Gives admins the sensitive `fields.view_hidden`, which nobody holds by
/// default (docs/access-model.md, A5); the edit form asks only for it.
async fn allow_hidden(app: &TestApp) {
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "admin",
            "fields.view_hidden",
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
}

async fn edit_form(app: &TestApp, who: &Member) -> Value {
    form(
        app,
        &format!("identity.profile?id={}", who.profile_id),
        &who.auth,
    )
    .await
}

fn hint<'a>(form: &'a Value, field: &str) -> Option<&'a Value> {
    form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["field"] == field)
}

fn added(form: &Value) -> Vec<&str> {
    form["fields"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|h| !h["entry"].is_null())
        .map(|h| h["field"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_standard_fields_are_in_the_profile_forms(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let edit = edit_form(&app, &ana).await;
    assert_eq!(added(&edit), ["fields.gender", "fields.birthday"]);
    let gender = hint(&edit, "fields.gender").unwrap();
    assert_eq!(gender["widget"], "select");
    assert_eq!(gender["label_key"], "form.fields.gender");
    assert_eq!(
        gender["entry"],
        json!({ "list": "fields", "name": "gender", "value_type": "select" })
    );
    assert_eq!(
        gender["choices"],
        json!([
            { "value": "1", "label_key": "list.Sex.1" },
            { "value": "2", "label_key": "list.Sex.2" },
        ])
    );
    // UNA turns privacy off for the standard fields.
    assert_eq!(gender["audience"], Value::Null);
    assert_eq!(gender["when"], Value::Null);
    let schema = &edit["schema"]["properties"];
    assert_eq!(
        schema["fields.gender"]["oneOf"][0],
        json!({ "type": "string", "enum": ["1", "2"] })
    );
    assert_eq!(
        schema["fields.birthday"]["oneOf"][0],
        json!({ "type": "string", "format": "date" })
    );
    assert_eq!(hint(&edit, "fields.birthday").unwrap()["widget"], "date");
    // The form's own fields come first, unchanged.
    assert_eq!(edit["fields"][0]["field"], "display_name");

    // Sign-up has the person's sign-up fields (the birthday, not the gender); a guest gets them too.
    let register = form(&app, "identity.register", &Auth::None).await;
    assert_eq!(added(&register), ["fields.birthday"]);
    // So has a sign-up through a provider, finished on its own form.
    let external = form(&app, "identity.external_signup", &Auth::None).await;
    assert_eq!(added(&external), ["fields.birthday"]);

    // A new profile has each kind's, shown while that kind is chosen.
    let new = form(&app, "identity.new_profile", &ana.auth).await;
    assert_eq!(
        added(&new),
        ["fields.birthday", "fields.organization.org_cat"]
    );
    assert_eq!(
        hint(&new, "fields.birthday").unwrap()["when"],
        json!({ "field": "kind", "equals": "person" })
    );
    assert_eq!(
        hint(&new, "fields.organization.org_cat").unwrap()["when"],
        json!({ "field": "kind", "equals": "organization" })
    );
}

/// A field an admin adds by SQL is in the forms on the next request: the
/// database tells every server its definitions changed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_new_field_is_in_the_forms_as_soon_as_it_is_defined(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    assert!(hint(&edit_form(&app, &ana).await, "fields.motto").is_none());
    sqlx::raw_sql(
        "INSERT INTO field_lists (key, module) VALUES ('Pets', 'custom');
         INSERT INTO field_list_values (list_key, value, position)
             VALUES ('Pets', 'cat', 1), ('Pets', 'dog', 2), ('Pets', 'fish', 3);
         INSERT INTO field_defs (id, form, name, type, list_key, rules, required, displays,
                                 audience_default, audience_choosable, position, module) VALUES
             (100, 'person', 'motto', 'text', NULL, '{\"max_length\": 80}', true, '{signup,edit,info}',
              'public', false, 10, 'custom'),
             (101, 'person', 'pets', 'checkboxes', 'Pets', '{\"max_choices\": 2}', false, '{edit,info}',
              'friends', true, 11, 'custom'),
             (102, 'person', 'budget', 'range', NULL, '{\"min\": 0, \"max\": 100, \"integer\": true}', false,
              '{edit}', 'public', false, 12, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;

    let edit = edit_form(&app, &ana).await;
    assert_eq!(
        added(&edit),
        [
            "fields.gender",
            "fields.birthday",
            "fields.motto",
            "fields.pets",
            "fields.budget"
        ]
    );
    let motto = hint(&edit, "fields.motto").unwrap();
    assert_eq!(motto["widget"], "text");
    assert_eq!(motto["required"], true);
    let schema = &edit["schema"];
    assert_eq!(
        schema["properties"]["fields.motto"]["oneOf"][0]["maxLength"],
        80
    );
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("fields.motto"))
    );
    let pets = hint(&edit, "fields.pets").unwrap();
    assert_eq!(pets["widget"], "checkboxes");
    assert_eq!(
        pets["audience"],
        json!({
            "default": "friends",
            "choices": ["public", "members", "followers", "friends", "private"],
        })
    );
    assert_eq!(
        schema["properties"]["fields.pets"]["oneOf"][0]["maxItems"],
        2
    );
    let budget = hint(&edit, "fields.budget").unwrap();
    assert_eq!(budget["widget"], "range");
    assert_eq!(
        schema["properties"]["fields.budget"]["oneOf"][0]["properties"]["min"],
        json!({ "type": "integer", "minimum": 0.0, "maximum": 100.0 })
    );

    // Only sign-up's fields in sign-up; a field hidden again leaves.
    let register = form(&app, "identity.register", &Auth::None).await;
    assert_eq!(added(&register), ["fields.birthday", "fields.motto"]);
    sqlx::query("UPDATE field_defs SET displays = '{}' WHERE id = 100")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert!(hint(&edit_form(&app, &ana).await, "fields.motto").is_none());
}

/// The edit form starts from the profile's values as their widgets hold
/// them, with the audience chosen for each that has a chooser.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_edit_form_comes_with_the_values_and_audiences(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, list_key, displays, audience_choosable, position, module) VALUES
             (100, 'person', 'visited', 'checkboxes', 'Country', '{edit,info}', true, 10, 'custom'),
             (101, 'person', 'score', 'range', NULL, '{edit}', false, 11, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "fields": [
                { "field": "gender", "value": { "type": "select", "value": "2" } },
                { "field": "birthday", "value": { "type": "date", "value": "1990-05-06" } },
                { "field": "visited", "value": { "type": "checkboxes", "values": ["PT", "FR"] }, "audience": "friends" },
                { "field": "score", "value": { "type": "range", "min": 3, "max": 7 } },
            ] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let edit = edit_form(&app, &ana).await;
    let values = &edit["values"];
    assert_eq!(values["display_name"], "ana");
    assert_eq!(values["fields.gender"], "2");
    assert_eq!(values["fields.birthday"], "1990-05-06");
    assert_eq!(values["fields.visited"], json!(["PT", "FR"]));
    assert_eq!(values["fields.visited.audience"], "friends");
    assert_eq!(values["fields.score"], json!({ "min": 3.0, "max": 7.0 }));
    // No chooser, so no audience to fill in.
    assert_eq!(values.get("fields.gender.audience"), None);

    // Someone else's form isn't theirs to fill, and comes with nothing.
    let bob = app.member("bob").await;
    let theirs = app
        .get(
            &format!("/api/v1/forms/identity.profile?id={}", ana.profile_id),
            &bob.auth,
        )
        .await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);

    // Staff who may edit any profile get its values, those its audiences
    // keep from them only under an elevation of `fields.view_hidden` (A5),
    // a site's grant.
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    allow_hidden(&app).await;
    let uri = format!("identity.profile?id={}", ana.profile_id);
    let held = form(&app, &uri, &boss.auth).await;
    assert_eq!(held["values"]["fields.gender"], "2");
    assert!(held["values"].get("fields.visited").is_none(), "{held}");
    app.confirm(&boss).await;
    let opened = app
        .post(
            "/api/v1/me/elevations",
            &boss.auth,
            json!({ "permission": "fields.view_hidden", "reason": "Checking a report about this profile" }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let staff = form(&app, &uri, &boss.auth).await;
    assert_eq!(staff["values"]["fields.visited"], json!(["PT", "FR"]));
}

/// Signing up with the form's fields, sent as its hints say: entries of
/// `fields`, each value tagged with its type.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn signing_up_through_the_form_saves_its_fields(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, displays, required, audience_choosable, position, module)
         VALUES (100, 'person', 'motto', 'text', '{signup,edit,info}', true, true, 10, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    // A site that asks the gender at sign-up again, so a choice is sent too.
    sqlx::query("UPDATE field_defs SET displays = '{signup,edit,info}' WHERE name = 'gender'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let register = form(&app, "identity.register", &Auth::None).await;
    // A new account may choose who sees its values, so the chooser is there.
    assert!(!hint(&register, "fields.motto").unwrap()["audience"].is_null());

    // What a client builds from the hints.
    let mut fields = Vec::new();
    for (property, value) in [
        ("fields.gender", json!("1")),
        ("fields.birthday", json!("1991-01-02")),
        ("fields.motto", json!("hello")),
    ] {
        let entry = &hint(&register, property).unwrap()["entry"];
        let mut input = json!({
            "field": entry["name"],
            "value": { "type": entry["value_type"], "value": value },
        });
        if property == "fields.motto" {
            input["audience"] = json!("members");
        }
        fields.push(input);
    }
    let body = |fields: Vec<Value>| {
        json!({
            "email": "cleo@example.com",
            "password": "a long passphrase",
            "display_name": "Cleo",
            "client": "native",
            "fields": fields,
        })
    };
    // The required field left out is refused, by its property's name.
    let missing = app
        .post(
            "/api/v1/auth/register",
            &Auth::None,
            body(fields[..2].to_vec()),
        )
        .await;
    assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(missing.body["errors"][0]["field"], "fields.motto");

    let reply = app
        .post("/api/v1/auth/register", &Auth::None, body(fields))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let profile = reply.body["profile"]["id"].as_str().unwrap().to_owned();
    let token = reply.body["session"]["token"].as_str().unwrap().to_owned();
    let mine = form(
        &app,
        &format!("identity.profile?id={profile}"),
        &Auth::Bearer(token),
    )
    .await;
    assert_eq!(mine["values"]["fields.gender"], "1");
    assert_eq!(mine["values"]["fields.birthday"], "1991-01-02");
    assert_eq!(mine["values"]["fields.motto"], "hello");
    assert_eq!(mine["values"]["fields.motto.audience"], "members");
    let info = app
        .get(&format!("/api/v1/profiles/{profile}/info"), &Auth::None)
        .await;
    let names: Vec<&str> = info.body["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["gender", "birthday"], "motto is for members");
}

/// Without `fields.set_privacy` there is no chooser to offer.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_audience_chooser_needs_the_permission(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, displays, audience_choosable, position, module)
         VALUES (100, 'person', 'motto', 'text', '{signup,edit,info}', true, 10, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    assert!(!hint(&edit_form(&app, &ana).await, "fields.motto").unwrap()["audience"].is_null());
    let acl = app.state().ext::<una_acl::Acl>();
    for role in ["member", "unconfirmed", "pending"] {
        acl.set_grant(
            app.state().db(),
            role,
            una_fields::permissions::SET_PRIVACY,
            Some(una_acl::Grant {
                allowed: false,
                quota: None,
            }),
        )
        .await
        .unwrap();
    }
    app.sync().await;
    assert!(hint(&edit_form(&app, &ana).await, "fields.motto").unwrap()["audience"].is_null());
    let register = form(&app, "identity.register", &Auth::None).await;
    assert!(hint(&register, "fields.motto").unwrap()["audience"].is_null());
}

/// A name both kinds of profile have is two fields in the new-profile form,
/// one shown for each kind, each with its own rules, and each sent under
/// its bare name: an organization's isn't left out because a person's
/// came first.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_name_both_kinds_have_is_a_field_of_each_in_a_new_profile(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, rules, displays, required, position, module) VALUES
             (100, 'person', 'motto', 'text', '{}', '{signup,edit,info}', false, 10, 'custom'),
             (101, 'organization', 'motto', 'text', '{\"max_length\": 20}', '{signup,edit,info}', true, 10, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    let new = form(&app, "identity.new_profile", &ana.auth).await;
    assert_eq!(
        added(&new),
        [
            "fields.birthday",
            "fields.motto",
            "fields.organization.org_cat",
            "fields.organization.motto"
        ]
    );
    let person = hint(&new, "fields.motto").unwrap();
    assert_eq!(
        person["when"],
        json!({ "field": "kind", "equals": "person" })
    );
    assert_eq!(person["required"], Value::Null);
    let organization = hint(&new, "fields.organization.motto").unwrap();
    assert_eq!(
        organization["when"],
        json!({ "field": "kind", "equals": "organization" })
    );
    assert_eq!(organization["required"], true);
    assert_eq!(organization["label_key"], "form.fields.motto");
    assert_eq!(
        organization["entry"],
        json!({ "list": "fields", "name": "motto", "value_type": "text" })
    );
    let schema = &new["schema"]["properties"];
    assert_eq!(
        schema["fields.organization.motto"]["oneOf"][0]["maxLength"],
        20
    );
    assert!(schema["fields.motto"]["oneOf"][0]["maxLength"] != 20);

    // An organization made from the hints its kind shows.
    let mut fields = Vec::new();
    for (property, value) in [
        ("fields.organization.org_cat", "8"),
        ("fields.organization.motto", "We make things"),
    ] {
        let entry = &hint(&new, property).unwrap()["entry"];
        fields.push(json!({
            "field": entry["name"],
            "value": { "type": entry["value_type"], "value": value },
        }));
    }
    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana Co", "fields": fields }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let org = made.body["id"].as_str().unwrap().to_owned();
    // Its edit form has the organization's fields under their own names.
    let edit = form(&app, &format!("identity.profile?id={org}"), &ana.auth).await;
    assert_eq!(
        added(&edit),
        ["fields.organization.org_cat", "fields.organization.motto"]
    );
    assert_eq!(
        edit["values"]["fields.organization.motto"],
        "We make things"
    );
    assert_eq!(edit["values"]["fields.organization.org_cat"], "8");
}

/// Staff who may edit any profile but not see past its fields' audiences
/// (moderators) get only the values their relation to the owner reaches;
/// admins holding `fields.view_hidden` get all of them under an elevation
/// of it, recorded. What isn't filled in isn't sent back, so it stays.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_get_only_the_values_they_may_see_in_the_edit_form(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, displays, audience_default, audience_choosable,
                                 visible_to, position, module) VALUES
             (100, 'person', 'city', 'text', '{edit,info}', 'public', true, '{}', 10, 'custom'),
             (101, 'person', 'phone', 'text', '{edit}', 'private', false, '{}', 11, 'custom'),
             (102, 'person', 'club', 'text', '{edit,info}', 'public', false, '{premium}', 12, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    // The club is for premium members, its owner too.
    app.grant(&ana, "premium").await;
    let text = |field: &str, value: &str| json!({ "field": field, "value": { "type": "text", "value": value } });
    let mut city = text("city", "Lyon");
    city["audience"] = json!("friends");
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "fields": [
                city,
                text("phone", "555"),
                text("club", "Chess"),
                { "field": "gender", "value": { "type": "select", "value": "2" } },
            ] }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let path = format!("identity.profile?id={}", ana.profile_id);

    let moderator = app.member("modo").await;
    app.grant(&moderator, "moderator").await;
    let theirs = form(&app, &path, &moderator.auth).await;
    assert_eq!(theirs["allowed"], true);
    let values = theirs["values"].as_object().unwrap();
    assert_eq!(values["fields.gender"], "2");
    for hidden in [
        "fields.city",
        "fields.city.audience",
        "fields.phone",
        "fields.club",
    ] {
        assert!(!values.contains_key(hidden), "{hidden}: {theirs}");
    }
    // The fields are still there to be given values.
    assert!(hint(&theirs, "fields.city").is_some());

    let admin = app.member("boss").await;
    app.grant(&admin, "admin").await;
    allow_hidden(&app).await;
    // Holding `fields.view_hidden` opens nothing: the values past her
    // audiences wait for an elevation, as her information does.
    let held = form(&app, &path, &admin.auth).await;
    for hidden in ["fields.city", "fields.phone", "fields.club"] {
        assert!(
            !held["values"].as_object().unwrap().contains_key(hidden),
            "{hidden}: {held}"
        );
    }
    let recorded = || async {
        sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT details->'fields' FROM admin_audit WHERE action = 'elevation.read' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert!(recorded().await.is_empty());
    app.confirm(&admin).await;
    let opened = app
        .post(
            "/api/v1/me/elevations",
            &admin.auth,
            json!({ "permission": "fields.view_hidden", "reason": "Checking a report about this profile" }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
    let all = form(&app, &path, &admin.auth).await;
    // Recorded before they were sent, with the names of what was read.
    assert_eq!(recorded().await, [json!(["city", "phone", "club"])]);
    assert_eq!(all["values"]["fields.city"], "Lyon");
    assert_eq!(all["values"]["fields.city.audience"], "friends");
    assert_eq!(all["values"]["fields.phone"], "555");
    assert_eq!(all["values"]["fields.club"], "Chess");
    // And the owner, all of hers.
    let own = edit_form(&app, &ana).await;
    assert_eq!(own["values"]["fields.phone"], "555");
    assert_eq!(own["values"]["fields.club"], "Chess");
}
