//! A profile's information: each value shown to the audience it has, by
//! the viewer's relation to the owner; fields limited to roles or left out
//! of the information; blocks either way; and values read again as soon as
//! they change, with the caches on.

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
            Arc::new(una_fields::FieldsModule),
        ],
    )
    .await
}

/// One custom person field: its name, type, the audience its values have
/// and where it is shown.
/// A field's id, name, type and the audience its values have.
type Def<'a> = (i64, &'a str, &'a str, &'a str);

async fn define(
    app: &TestApp,
    pool: &PgPool,
    (id, name, kind, audience): Def<'_>,
    displays: &[&str],
    visible_to: &[&str],
) {
    let displays: Vec<String> = displays.iter().map(|d| (*d).to_owned()).collect();
    let visible_to: Vec<String> = visible_to.iter().map(|d| (*d).to_owned()).collect();
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, list_key, displays, visible_to,
                                 audience_default, position, module)
         VALUES ($1, 'person', $2, $3::field_type, CASE WHEN $3::text = 'checkboxes' THEN 'Country' END,
                 $4, $5, $6::audience, $1, 'custom')",
    )
    .bind(id)
    .bind(name)
    .bind(kind)
    .bind(&displays)
    .bind(&visible_to)
    .bind(audience)
    .execute(pool)
    .await
    .unwrap();
    app.sync().await;
}

const SHOWN: &[&str] = &["edit", "info"];

/// Five fields, one per audience, each a line of text.
async fn define_audiences(app: &TestApp, pool: &PgPool) {
    for (i, audience) in ["public", "members", "followers", "friends", "private"]
        .into_iter()
        .enumerate()
    {
        let name = format!("for_{audience}");
        define(
            app,
            pool,
            (100 + i as i64, &name, "text", audience),
            SHOWN,
            &[],
        )
        .await;
    }
}

fn text(field: &str, value: &str) -> Value {
    json!({ "field": field, "value": { "type": "text", "value": value } })
}

async fn edit(app: &TestApp, who: &Member, fields: Value) {
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", who.profile_id),
            &who.auth,
            json!({ "fields": fields }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

async fn info(app: &TestApp, of: &Member, auth: &Auth) -> Value {
    let reply = app
        .get(&format!("/api/v1/profiles/{}/info", of.profile_id), auth)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    reply.body
}

fn names(info: &Value) -> Vec<&str> {
    info["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect()
}

async fn post(app: &TestApp, who: &Member, path: String) {
    let reply = app.post(&path, &who.auth, json!({})).await;
    assert!(reply.status.is_success(), "{path}: {}", reply.body);
}

/// A site's grant of the sensitive `fields.view_hidden` to `role`: nobody
/// holds it by default, admins included (docs/access-model.md, A5).
async fn give_hidden(app: &TestApp, role: &str) {
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            role,
            "fields.view_hidden",
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
}

/// Gives `role` the sensitive `identity.profiles.view_restricted` and
/// opens it on the member's session: what lets staff past a profile's own
/// audience (A5), each read audited.
async fn open_restricted(app: &TestApp, role: &str, who: &Member) {
    let permission = "identity.profiles.view_restricted";
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            role,
            permission,
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    app.confirm(who).await;
    let reply = app
        .post(
            "/api/v1/me/elevations",
            &who.auth,
            json!({ "permission": permission, "reason": "Checking a report about this profile" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
}

/// Opens `fields.view_hidden` on the member's session with a reason: what
/// lets a holder read hidden values, each read audited.
async fn open_hidden(app: &TestApp, who: &Member) {
    app.confirm(who).await;
    let reply = app
        .post(
            "/api/v1/me/elevations",
            &who.auth,
            json!({ "permission": "fields.view_hidden", "reason": "Checking a report about this profile" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn each_viewer_sees_the_audiences_their_relation_reaches(pool: PgPool) {
    let app = app(&pool).await;
    define_audiences(&app, &pool).await;
    let ana = app.member("ana").await;
    edit(
        &app,
        &ana,
        json!([
            text("for_public", "everyone"),
            text("for_members", "members"),
            text("for_followers", "followers"),
            text("for_friends", "friends"),
            text("for_private", "only me"),
        ]),
    )
    .await;

    let member = app.member("member").await;
    let follower = app.member("follower").await;
    post(
        &app,
        &follower,
        format!("/api/v1/profiles/{}/follow", ana.profile_id),
    )
    .await;
    let friend = app.member("friend").await;
    post(
        &app,
        &friend,
        format!("/api/v1/profiles/{}/friend", ana.profile_id),
    )
    .await;
    post(
        &app,
        &ana,
        format!("/api/v1/profiles/{}/friend", friend.profile_id),
    )
    .await;
    // Only admins see past the audiences, as UNA lets only them; a
    // moderator sees what any member does.
    let staff = app.member("staff").await;
    app.grant(&staff, "admin").await;
    give_hidden(&app, "admin").await;
    open_hidden(&app, &staff).await;
    let moderator = app.member("modo").await;
    app.grant(&moderator, "moderator").await;
    // Blocked by ana, and blocking her.
    let blocked = app.member("blocked").await;
    post(
        &app,
        &ana,
        format!("/api/v1/profiles/{}/block", blocked.profile_id),
    )
    .await;
    let blocker = app.member("blocker").await;
    post(
        &app,
        &blocker,
        format!("/api/v1/profiles/{}/block", ana.profile_id),
    )
    .await;

    let all = [
        "for_public",
        "for_members",
        "for_followers",
        "for_friends",
        "for_private",
    ];
    let cases: [(&str, &Auth, &[&str]); 9] = [
        ("guest", &Auth::None, &all[..1]),
        ("member", &member.auth, &all[..2]),
        ("moderator", &moderator.auth, &all[..2]),
        ("follower", &follower.auth, &all[..3]),
        ("friend", &friend.auth, &all[..4]),
        ("owner", &ana.auth, &all),
        ("staff", &staff.auth, &all),
        ("blocked", &blocked.auth, &[]),
        ("blocker", &blocker.auth, &[]),
    ];
    for (who, auth, expected) in cases {
        let body = info(&app, &ana, auth).await;
        assert_eq!(names(&body), expected, "{who}: {body}");
        assert_eq!(body["profile_id"], json!(ana.profile_id), "{who}");
    }

    // Values come typed with their label keys; only the owner and staff
    // are told who sees each.
    let theirs = info(&app, &ana, &Auth::None).await;
    let field = &theirs["fields"][0];
    assert_eq!(field["label_key"], "form.fields.for_public");
    assert_eq!(
        field["value"],
        json!({ "type": "text", "value": "everyone" })
    );
    assert_eq!(field["audience"], Value::Null);
    let own = info(&app, &ana, &ana.auth).await;
    assert_eq!(own["fields"][4]["audience"], "private");
    let staffs = info(&app, &ana, &staff.auth).await;
    assert_eq!(staffs["fields"][3]["audience"], "friends");
    let moderators = info(&app, &ana, &moderator.auth).await;
    assert_eq!(moderators["fields"][1]["audience"], Value::Null);
}

/// A value's audience is the one stored with it only while its owner may
/// choose: once the site fixes a field's audience, or changes a fixed one,
/// every value it already has goes to the audience the site says now.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_site_decides_the_audience_of_values_it_doesnt_let_owners_choose(pool: PgPool) {
    let app = app(&pool).await;
    define(&app, &pool, (100, "phone", "text", "public"), SHOWN, &[]).await;
    define(&app, &pool, (101, "city", "text", "public"), SHOWN, &[]).await;
    sqlx::query("UPDATE field_defs SET audience_choosable = true WHERE id = 101")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    let mut city = text("city", "Lyon");
    city["audience"] = json!("public");
    edit(&app, &ana, json!([text("phone", "555"), city])).await;
    let member = app.member("member").await;
    assert_eq!(
        names(&info(&app, &ana, &Auth::None).await),
        ["phone", "city"]
    );

    // A fixed field made private: the value stored for everyone is hidden.
    sqlx::query("UPDATE field_defs SET audience_default = 'private' WHERE id = 100")
        .execute(&pool)
        .await
        .unwrap();
    // The owner's choice taken away, the field's default for members.
    sqlx::query(
        "UPDATE field_defs SET audience_choosable = false, audience_default = 'members' WHERE id = 101",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(
        names(&info(&app, &ana, &Auth::None).await),
        Vec::<&str>::new()
    );
    assert_eq!(names(&info(&app, &ana, &member.auth).await), ["city"]);
    // The owner is told the audience each has now.
    let own = info(&app, &ana, &ana.auth).await;
    assert_eq!(own["fields"][0]["audience"], "private");
    assert_eq!(own["fields"][1]["audience"], "members");

    // The choice given back, the owner's is honoured again.
    sqlx::query("UPDATE field_defs SET audience_choosable = true WHERE id = 101")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(names(&info(&app, &ana, &Auth::None).await), ["city"]);
}

/// A value its owner keeps for members is never shown to a guest, even on
/// a field that's searchable, and a guest's page of the profile shows only
/// the public one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn members_only_values_never_reach_guests(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, displays, audience_choosable, searchable, position, module)
         VALUES (120, 'person', 'city', 'text', '{edit,info}', true, true, 1, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    edit(
        &app,
        &ana,
        json!([{ "field": "city", "value": { "type": "text", "value": "Lisbon" }, "audience": "members" }]),
    )
    .await;
    assert!(names(&info(&app, &ana, &Auth::None).await).is_empty());
    let bob = app.member("bob").await;
    assert_eq!(names(&info(&app, &ana, &bob.auth).await), ["city"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn fields_out_of_the_information_or_limited_to_roles_are_left_out(pool: PgPool) {
    let app = app(&pool).await;
    define(&app, &pool, (100, "shown", "text", "public"), SHOWN, &[]).await;
    define(
        &app,
        &pool,
        (101, "edit_only", "text", "public"),
        &["edit"],
        &[],
    )
    .await;
    define(
        &app,
        &pool,
        (102, "for_premium", "text", "public"),
        SHOWN,
        &["premium"],
    )
    .await;
    define(
        &app,
        &pool,
        (103, "visited", "checkboxes", "public"),
        SHOWN,
        &[],
    )
    .await;
    let ana = app.member("ana").await;
    // Only a premium member writes the premium field, its owner too.
    app.grant(&ana, "premium").await;
    edit(
        &app,
        &ana,
        json!([
            text("shown", "yes"),
            text("edit_only", "no"),
            text("for_premium", "premium"),
            { "field": "visited", "value": { "type": "checkboxes", "values": ["PT", "FR"] } },
        ]),
    )
    .await;
    let bob = app.member("bob").await;
    let theirs = info(&app, &ana, &bob.auth).await;
    assert_eq!(names(&theirs), ["shown", "visited"]);
    assert_eq!(
        theirs["fields"][1]["choice_keys"],
        json!(["list.Country.PT", "list.Country.FR"])
    );
    app.grant(&bob, "premium").await;
    assert_eq!(
        names(&info(&app, &ana, &bob.auth).await),
        ["shown", "for_premium", "visited"]
    );
    // The owner sees their own with the role, as anyone does.
    assert_eq!(
        names(&info(&app, &ana, &ana.auth).await),
        ["shown", "for_premium", "visited"]
    );
    // Without it, an owner neither reads nor writes it: UNA's level masks
    // bind the owner too.
    let cy = app.member("cyrus").await;
    sqlx::query("INSERT INTO profile_field_values (profile_id, field_id, ord, t, audience) VALUES ($1, 102, 0, 'set by staff', 'public')")
        .bind(cy.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert!(names(&info(&app, &cy, &cy.auth).await).is_empty());
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", cy.profile_id),
            &cy.auth,
            json!({ "fields": [text("for_premium", "mine")] }),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        reply.body
    );
    assert_eq!(
        reply.body["errors"][0]["code"], "not_in_form",
        "{}",
        reply.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn values_are_read_again_as_soon_as_they_change(pool: PgPool) {
    let app = app(&pool).await;
    define(&app, &pool, (100, "motto", "text", "public"), SHOWN, &[]).await;
    // Its owner chooses, so the audience stored with a value counts.
    sqlx::query("UPDATE field_defs SET audience_choosable = true WHERE id = 100")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    // Kept with no values, then written.
    assert!(names(&info(&app, &ana, &Auth::None).await).is_empty());
    edit(&app, &ana, json!([text("motto", "first")])).await;
    let body = info(&app, &ana, &Auth::None).await;
    assert_eq!(body["fields"][0]["value"]["value"], "first");
    edit(&app, &ana, json!([text("motto", "second")])).await;
    let body = info(&app, &ana, &Auth::None).await;
    assert_eq!(body["fields"][0]["value"]["value"], "second");

    // SQL from outside the API: the database tells the cache.
    sqlx::query("UPDATE profile_field_values SET t = 'third' WHERE profile_id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let body = info(&app, &ana, &Auth::None).await;
    assert_eq!(body["fields"][0]["value"]["value"], "third");
    sqlx::query("UPDATE profile_field_values SET audience = 'private' WHERE profile_id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert!(names(&info(&app, &ana, &Auth::None).await).is_empty());

    // Cleared, and the definition hidden from the information.
    edit(&app, &ana, json!([{ "field": "motto", "value": null }])).await;
    assert!(names(&info(&app, &ana, &ana.auth).await).is_empty());
    edit(&app, &ana, json!([text("motto", "back")])).await;
    sqlx::query("UPDATE field_defs SET displays = '{edit}' WHERE id = 100")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert!(names(&info(&app, &ana, &ana.auth).await).is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hidden_and_missing_profiles_have_no_information(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let reply = app.get("/api/v1/profiles/123/info", &Auth::None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let path = format!("/api/v1/profiles/{}/info", ana.profile_id);
    assert_eq!(
        app.get(&path, &Auth::None).await.status,
        StatusCode::NOT_FOUND
    );
    let bob = app.member("bob").await;
    assert_eq!(
        app.get(&path, &bob.auth).await.status,
        StatusCode::NOT_FOUND
    );
}

/// Each type comes back as it was written, and costs a guest no query once
/// the profile and its values are in memory.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_type_reads_back_typed(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::raw_sql(
        "INSERT INTO field_lists (key, module) VALUES ('Colors', 'custom');
         INSERT INTO field_list_values (list_key, value, position)
             VALUES ('Colors', 'red', 1), ('Colors', 'green', 2);
         INSERT INTO field_defs (id, form, name, type, list_key, displays, position, module) VALUES
             (100, 'person', 'f_text', 'text', NULL, '{edit,info}', 1, 'custom'),
             (101, 'person', 'f_area', 'textarea', NULL, '{edit,info}', 2, 'custom'),
             (102, 'person', 'f_rich', 'rich_text', NULL, '{edit,info}', 3, 'custom'),
             (103, 'person', 'f_number', 'number', NULL, '{edit,info}', 4, 'custom'),
             (104, 'person', 'f_date', 'date', NULL, '{edit,info}', 5, 'custom'),
             (105, 'person', 'f_time', 'datetime', NULL, '{edit,info}', 6, 'custom'),
             (106, 'person', 'f_bool', 'boolean', NULL, '{edit,info}', 7, 'custom'),
             (107, 'person', 'f_select', 'select', 'Colors', '{edit,info}', 8, 'custom'),
             (108, 'person', 'f_radio', 'radio', 'Colors', '{edit,info}', 9, 'custom'),
             (109, 'person', 'f_multi', 'multi_select', 'Colors', '{edit,info}', 10, 'custom'),
             (110, 'person', 'f_range', 'range', NULL, '{edit,info}', 11, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    let values = [
        json!({ "type": "text", "value": "one line" }),
        json!({ "type": "textarea", "value": "two\nlines" }),
        json!({ "type": "rich_text", "value_html": "<p>rich</p>" }),
        json!({ "type": "number", "value": 4.5 }),
        json!({ "type": "date", "value": "1990-02-03" }),
        json!({ "type": "datetime", "value": "2026-01-02T03:04:05Z" }),
        json!({ "type": "boolean", "value": true }),
        json!({ "type": "select", "value": "red" }),
        json!({ "type": "radio", "value": "green" }),
        json!({ "type": "multi_select", "values": ["green", "red"] }),
        json!({ "type": "range", "min": 2.0, "max": 5.0 }),
    ];
    let names = [
        "f_text", "f_area", "f_rich", "f_number", "f_date", "f_time", "f_bool", "f_select",
        "f_radio", "f_multi", "f_range",
    ];
    let inputs: Vec<Value> = names
        .iter()
        .zip(&values)
        .map(|(name, value)| json!({ "field": name, "value": value }))
        .collect();
    edit(&app, &ana, Value::Array(inputs)).await;
    let body = info(&app, &ana, &Auth::None).await;
    let got: Vec<&Value> = body["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| &f["value"])
        .collect();
    assert_eq!(got, values.iter().collect::<Vec<_>>());
    assert_eq!(body["fields"][7]["choice_keys"], json!(["list.Colors.red"]));
    assert_eq!(
        body["fields"][9]["choice_keys"],
        json!(["list.Colors.green", "list.Colors.red"])
    );

    let path = format!("/api/v1/profiles/{}/info", ana.profile_id);
    let (_, queries) = app.count_queries(|| app.get(&path, &Auth::None)).await;
    assert_eq!(queries, 0, "a guest's warm read");
    let bob = app.member("bob").await;
    app.get(&path, &bob.auth).await;
    let (_, queries) = app.count_queries(|| app.get(&path, &bob.auth)).await;
    assert_eq!(queries, 1, "a member's warm read: their relation to ana");
}

/// The profile's own audience comes before its values': a viewer its
/// `visible_to` doesn't reach is refused, whatever the values are for, and
/// one it reaches sees each value by its own audience as ever. A viewer
/// either blocks is refused once the profile isn't public, and still
/// answered nothing while it is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_audience_comes_before_its_values(pool: PgPool) {
    let app = app(&pool).await;
    define_audiences(&app, &pool).await;
    let ana = app.member("ana").await;
    edit(
        &app,
        &ana,
        json!([
            text("for_public", "everyone"),
            text("for_members", "members"),
            text("for_followers", "followers"),
            text("for_friends", "friends"),
            text("for_private", "only me"),
        ]),
    )
    .await;
    let member = app.member("member").await;
    let follower = app.member("follower").await;
    post(
        &app,
        &follower,
        format!("/api/v1/profiles/{}/follow", ana.profile_id),
    )
    .await;
    let friend = app.member("friend").await;
    post(
        &app,
        &friend,
        format!("/api/v1/profiles/{}/friend", ana.profile_id),
    )
    .await;
    post(
        &app,
        &ana,
        format!("/api/v1/profiles/{}/friend", friend.profile_id),
    )
    .await;
    // An admin with both elevations open passes both the profile's
    // audience and its values'; a moderator with
    // `identity.profiles.view_restricted` open passes the profile's only.
    let admin = app.member("staff").await;
    app.grant(&admin, "admin").await;
    give_hidden(&app, "admin").await;
    open_hidden(&app, &admin).await;
    open_restricted(&app, "admin", &admin).await;
    let moderator = app.member("modo").await;
    app.grant(&moderator, "moderator").await;
    open_restricted(&app, "moderator", &moderator).await;
    let blocked = app.member("blocked").await;
    post(
        &app,
        &ana,
        format!("/api/v1/profiles/{}/block", blocked.profile_id),
    )
    .await;
    let blocker = app.member("blocker").await;
    post(
        &app,
        &blocker,
        format!("/api/v1/profiles/{}/block", ana.profile_id),
    )
    .await;

    let all = [
        "for_public",
        "for_members",
        "for_followers",
        "for_friends",
        "for_private",
    ];
    // Each viewer, the least open audience of the profile that still
    // reaches them (as an index into the audiences, public first), and the
    // values they see when it does.
    let cases: [(&str, &Auth, usize, &[&str]); 9] = [
        ("guest", &Auth::None, 0, &all[..1]),
        ("member", &member.auth, 1, &all[..2]),
        ("follower", &follower.auth, 2, &all[..3]),
        ("friend", &friend.auth, 3, &all[..4]),
        ("blocked", &blocked.auth, 0, &[]),
        ("blocker", &blocker.auth, 0, &[]),
        ("owner", &ana.auth, 4, &all),
        ("moderator", &moderator.auth, 4, &all[..2]),
        ("admin", &admin.auth, 4, &all),
    ];
    let uri = format!("/api/v1/profiles/{}/info", ana.profile_id);
    for (i, audience) in ["public", "members", "followers", "friends", "private"]
        .into_iter()
        .enumerate()
    {
        let set = app
            .patch(
                &format!("/api/v1/profiles/{}", ana.profile_id),
                &ana.auth,
                json!({ "visible_to": audience }),
            )
            .await;
        assert_eq!(set.status, StatusCode::OK, "{}", set.body);
        for (who, auth, reach, expected) in cases {
            let reply = app.get(&uri, auth).await;
            let at = format!("{audience} profile, {who}");
            if i <= reach {
                assert_eq!(reply.status, StatusCode::OK, "{at}: {}", reply.body);
                assert_eq!(names(&reply.body), expected, "{at}: {}", reply.body);
            } else {
                assert_eq!(reply.status, StatusCode::FORBIDDEN, "{at}: {}", reply.body);
                assert_eq!(reply.code(), Some("profile_restricted"), "{at}");
                assert!(reply.body.get("fields").is_none(), "{at}");
            }
        }
    }

    // The ties are read once for both questions, and not at all for a
    // guest or the owner; an admin past a closed profile reads their own
    // too, to tell a read past its audience, which is recorded.
    for (who, auth, ties) in [
        ("guest", &Auth::None, 0),
        ("friend", &friend.auth, 1),
        ("member", &member.auth, 1),
        ("moderator", &moderator.auth, 1),
        ("owner", &ana.auth, 0),
        ("admin", &admin.auth, 1),
    ] {
        app.get(&uri, auth).await;
        let (_, statements) = app.statements(|| app.get(&uri, auth)).await;
        let read: i64 = statements
            .iter()
            .filter(|(sql, _)| sql.contains("FROM friendships"))
            .map(|(_, calls)| calls)
            .sum();
        assert_eq!(read, ties, "{who}: {statements:#?}");
    }
}

/// Who passes a profile's audience and who passes its values' are two
/// kinds of staff. Seeing hidden values (`fields.view_hidden`) opens no
/// closed profile: without `identity.profiles.view_restricted` open, its
/// holder is refused like anyone the audience doesn't reach, and sees
/// every value only where the profile takes them. That elevation opens the
/// profile and none of its values beyond what the viewer's relation
/// reaches.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn seeing_hidden_values_opens_no_closed_profile(pool: PgPool) {
    let app = app(&pool).await;
    define_audiences(&app, &pool).await;
    let ana = app.member("ana").await;
    edit(
        &app,
        &ana,
        json!([
            text("for_public", "everyone"),
            text("for_members", "members"),
            text("for_followers", "followers"),
            text("for_friends", "friends"),
            text("for_private", "only me"),
        ]),
    )
    .await;
    // A role that sees hidden values and may not edit profiles.
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "premium",
            "fields.view_hidden",
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    let seer = app.member("seer").await;
    app.grant(&seer, "premium").await;
    let friendly_seer = app.member("seerpal").await;
    app.grant(&friendly_seer, "premium").await;
    open_hidden(&app, &seer).await;
    open_hidden(&app, &friendly_seer).await;
    post(
        &app,
        &friendly_seer,
        format!("/api/v1/profiles/{}/friend", ana.profile_id),
    )
    .await;
    post(
        &app,
        &ana,
        format!("/api/v1/profiles/{}/friend", friendly_seer.profile_id),
    )
    .await;
    // And one that passes profiles' audiences (an open elevation of
    // `identity.profiles.view_restricted`) and sees no hidden values.
    let moderator = app.member("modo").await;
    app.grant(&moderator, "moderator").await;
    open_restricted(&app, "moderator", &moderator).await;
    let me = app.get("/api/v1/me", &seer.auth).await.body;
    let held = me["permissions"].as_array().unwrap();
    assert!(held.contains(&json!("fields.view_hidden")), "{me}");
    assert!(!held.contains(&json!("identity.profiles.edit_any")), "{me}");

    let all = [
        "for_public",
        "for_members",
        "for_followers",
        "for_friends",
        "for_private",
    ];
    let uri = format!("/api/v1/profiles/{}/info", ana.profile_id);
    let close = |audience: &'static str| {
        let (app, ana) = (&app, &ana);
        async move {
            let set = app
                .patch(
                    &format!("/api/v1/profiles/{}", ana.profile_id),
                    &ana.auth,
                    json!({ "visible_to": audience }),
                )
                .await;
            assert_eq!(set.status, StatusCode::OK, "{}", set.body);
        }
    };

    // Open: whoever sees hidden values sees them all.
    close("public").await;
    assert_eq!(names(&info(&app, &ana, &seer.auth).await), all);

    for audience in ["followers", "friends", "private"] {
        close(audience).await;
        let refused = app.get(&uri, &seer.auth).await;
        assert_eq!(
            (refused.status, refused.code()),
            (StatusCode::FORBIDDEN, Some("profile_restricted")),
            "{audience}: {}",
            refused.body
        );
        // Passing profiles' audiences passes the profile, and then sees
        // what a member with no tie to the owner sees.
        let passed = info(&app, &ana, &moderator.auth).await;
        assert_eq!(names(&passed), &all[..2], "{audience}: {passed}");
        assert_eq!(passed["fields"][0]["audience"], Value::Null);
    }
    // A friend who sees hidden values is let in by the friendship, where
    // the profile takes friends, and then sees every value.
    close("friends").await;
    assert_eq!(names(&info(&app, &ana, &friendly_seer.auth).await), all);
    close("private").await;
    let refused = app.get(&uri, &friendly_seer.auth).await;
    assert_eq!(
        refused.code(),
        Some("profile_restricted"),
        "{}",
        refused.body
    );
}
