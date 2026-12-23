//! Finding people and profiles by their fields: `where` on `GET /people`
//! and `GET /search/profiles`. Each operator on each type it takes; only
//! values public, or for members once signed in, ever match, as the
//! definition says now; definitions changed by an admin apply at once;
//! blocks, featured lists and pages keep working; bad conditions are
//! refused with their codes; and a page costs one query however many
//! people it holds.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use chrono::{Months, NaiveDate};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_admin::StudioSettings;
use una_core::Id;
use una_testkit::{Auth, Member, Reply, TestApp};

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
            Arc::new(una_search::SearchModule),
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

fn ok(reply: &Reply, status: StatusCode) -> Value {
    assert_eq!(reply.status, status, "{}", reply.body);
    reply.body.clone()
}

/// Creates a searchable field; `extra` adds to or overrides its definition.
async fn field(
    app: &TestApp,
    boss: &Member,
    form: &str,
    name: &str,
    kind: &str,
    extra: Value,
) -> Id {
    let mut body = json!({
        "form": form, "name": name, "type": kind, "displays": ["edit", "info"], "searchable": true,
    });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    let reply = app.post("/api/v1/admin/fields", &boss.auth, body).await;
    let created = ok(&reply, StatusCode::CREATED);
    created["id"].as_str().unwrap().parse().unwrap()
}

/// Changes a field's definition through the admin API.
async fn change(app: &TestApp, boss: &Member, id: Id, body: Value) {
    let reply = app
        .patch(&format!("/api/v1/admin/fields/{id}"), &boss.auth, body)
        .await;
    ok(&reply, StatusCode::OK);
}

/// UNA's gender and birthday, made searchable.
async fn standard_searchable(app: &TestApp, boss: &Member) {
    for id in [1, 2] {
        change(app, boss, Id::from_raw(id), json!({ "searchable": true })).await;
    }
}

async fn set(app: &TestApp, who: &Member, fields: Value) {
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", who.profile_id),
            &who.auth,
            json!({ "fields": fields }),
        )
        .await;
    ok(&reply, StatusCode::OK);
}

fn value(field: &str, value: Value) -> Value {
    json!({ "field": field, "value": value })
}

fn with_audience(field: &str, value: Value, audience: &str) -> Value {
    json!({ "field": field, "value": value, "audience": audience })
}

fn query(path: &str, conditions: &[&str]) -> String {
    let mut uri = path.to_owned();
    for (i, condition) in conditions.iter().enumerate() {
        uri.push(if i == 0 && !path.contains('?') {
            '?'
        } else {
            '&'
        });
        uri.push_str("where=");
        uri.extend(form_urlencoded::byte_serialize(condition.as_bytes()));
    }
    uri
}

/// The profiles a list answers, as ids, in its order.
fn ids(body: &Value) -> Vec<Id> {
    let items = body.get("items").unwrap_or(body);
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|p| serde_json::from_value(p["id"].clone()).unwrap())
        .collect()
}

async fn people(app: &TestApp, auth: &Auth, conditions: &[&str]) -> Vec<Id> {
    let reply = app.get(&query("/api/v1/people", conditions), auth).await;
    ids(&ok(&reply, StatusCode::OK))
}

/// Newest first, as lists of people are ordered.
fn newest_first(members: &[&Member]) -> Vec<Id> {
    let mut ids: Vec<Id> = members.iter().map(|m| m.profile_id).collect();
    ids.sort_by_key(|id| std::cmp::Reverse(id.get()));
    ids
}

/// The problem a refused list answers: its code and the condition's.
async fn refused(app: &TestApp, uri: &str) -> (String, String, String) {
    let reply = app.get(uri, &Auth::None).await;
    let body = ok(&reply, StatusCode::BAD_REQUEST);
    let error = &body["errors"][0];
    (
        body["code"].as_str().unwrap().to_owned(),
        error["field"].as_str().unwrap_or_default().to_owned(),
        error["code"].as_str().unwrap_or_default().to_owned(),
    )
}

fn today(app: &TestApp) -> NaiveDate {
    app.state().clock().now().date_naive()
}

fn years_ago(app: &TestApp, years: u32, days: i64) -> String {
    let date = today(app)
        .checked_sub_months(Months::new(years * 12))
        .unwrap()
        + chrono::Duration::days(days);
    date.to_string()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn each_operator_matches_its_types(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(&app, &boss, "person", "city", "text", json!({})).await;
    field(&app, &boss, "person", "height", "number", json!({})).await;
    field(&app, &boss, "person", "smoker", "boolean", json!({})).await;
    field(&app, &boss, "person", "joined", "datetime", json!({})).await;
    field(
        &app,
        &boss,
        "person",
        "visited",
        "checkboxes",
        json!({ "list": "Country" }),
    )
    .await;
    field(
        &app,
        &boss,
        "person",
        "home",
        "radio",
        json!({ "list": "Country" }),
    )
    .await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    let cyd = app.member("cyd").await;
    set(
        &app,
        &ana,
        json!([
            value("gender", json!({ "type": "select", "value": "2" })),
            value(
                "birthday",
                json!({ "type": "date", "value": years_ago(&app, 30, 0) })
            ),
            value("city", json!({ "type": "text", "value": "Lisbon" })),
            value("height", json!({ "type": "number", "value": 170.5 })),
            value("smoker", json!({ "type": "boolean", "value": false })),
            value(
                "joined",
                json!({ "type": "datetime", "value": "2026-01-10T12:00:00Z" })
            ),
            value(
                "visited",
                json!({ "type": "checkboxes", "values": ["FR", "DE"] })
            ),
            value("home", json!({ "type": "radio", "value": "PT" })),
        ]),
    )
    .await;
    set(
        &app,
        &bea,
        json!([
            value("gender", json!({ "type": "select", "value": "1" })),
            // Thirty tomorrow: twenty-nine today.
            value(
                "birthday",
                json!({ "type": "date", "value": years_ago(&app, 30, 1) })
            ),
            value("city", json!({ "type": "text", "value": "Porto" })),
            value("height", json!({ "type": "number", "value": 180.0 })),
            value("smoker", json!({ "type": "boolean", "value": true })),
            value(
                "joined",
                json!({ "type": "datetime", "value": "2026-03-01T00:00:00Z" })
            ),
            value(
                "visited",
                json!({ "type": "checkboxes", "values": ["DE", "IT"] })
            ),
            value("home", json!({ "type": "radio", "value": "FR" })),
        ]),
    )
    .await;
    set(
        &app,
        &cyd,
        json!([
            value(
                "birthday",
                json!({ "type": "date", "value": years_ago(&app, 40, -1) })
            ),
            value("height", json!({ "type": "number", "value": 160.0 })),
        ]),
    )
    .await;
    let guest = Auth::None;
    let cases: &[(&[&str], Vec<Id>)] = &[
        // eq on a select, a line of text, a number, a boolean and a date.
        (&["gender:eq:2"], vec![ana.profile_id]),
        (&["city:eq:Porto"], vec![bea.profile_id]),
        (&["city:eq:porto"], vec![]),
        (&["city:eq: Lisbon "], vec![ana.profile_id]),
        (&["height:eq:180"], vec![bea.profile_id]),
        (&["smoker:eq:false"], vec![ana.profile_id]),
        // A multi-choice field matches each of its values; any of several.
        (&["visited:eq:DE"], newest_first(&[&ana, &bea])),
        (&["visited:eq:IT"], vec![bea.profile_id]),
        (&["visited:any:IT,FR"], newest_first(&[&ana, &bea])),
        (&["home:any:PT,ES"], vec![ana.profile_id]),
        (&["gender:any:1,2"], newest_first(&[&ana, &bea])),
        // Ranges, open at either end, inclusive.
        (&["height:range:165..180"], newest_first(&[&ana, &bea])),
        (&["height:range:..170.5"], newest_first(&[&ana, &cyd])),
        (&["height:range:175.."], vec![bea.profile_id]),
        (
            &["joined:range:2026-02-01T00:00:00Z.."],
            vec![bea.profile_id],
        ),
        (
            &["joined:range:..2026-01-10T12:00:00Z"],
            vec![ana.profile_id],
        ),
        // Ages on today, both ends included.
        (&["birthday:age:30..30"], vec![ana.profile_id]),
        (&["birthday:age:29..29"], vec![bea.profile_id]),
        (&["birthday:age:40.."], vec![cyd.profile_id]),
        (&["birthday:age:..35"], newest_first(&[&ana, &bea])),
        // Every condition must hold.
        (
            &["visited:eq:DE", "height:range:..175"],
            vec![ana.profile_id],
        ),
        (&["gender:eq:1", "smoker:eq:false"], vec![]),
        (
            &[
                "height:range:150..",
                "birthday:age:..30",
                "visited:any:FR,IT",
            ],
            newest_first(&[&ana, &bea]),
        ),
    ];
    for (conditions, expected) in cases {
        assert_eq!(
            &people(&app, &guest, conditions).await,
            expected,
            "{conditions:?}"
        );
    }
    // A date as it is, and ranges of dates.
    let born = format!("birthday:eq:{}", years_ago(&app, 30, 0));
    assert_eq!(people(&app, &guest, &[&born]).await, [ana.profile_id]);
    let from = years_ago(&app, 35, 0);
    assert_eq!(
        people(&app, &guest, &[&format!("birthday:range:{from}..")]).await,
        newest_first(&[&ana, &bea])
    );
}

/// Values for followers, friends or their owner alone never match, for
/// anyone; values for members match only for someone signed in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_public_and_members_values_ever_match(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    field(
        &app,
        &boss,
        "person",
        "city",
        "text",
        json!({ "audience_choosable": true }),
    )
    .await;
    let mut owners = Vec::new();
    for audience in ["public", "members", "followers", "friends", "private"] {
        let who = app.member(&format!("in_{audience}")).await;
        set(
            &app,
            &who,
            json!([with_audience(
                "city",
                json!({ "type": "text", "value": "Lisbon" }),
                audience
            )]),
        )
        .await;
        owners.push(who);
    }
    let [public, members, _followers, friends, private] = &owners[..] else {
        unreachable!()
    };
    // A friend of the one whose value is for friends, and a follower.
    let pal = app.member("pal").await;
    for (from, to) in [(&pal, friends), (friends, &pal), (&pal, &owners[2])] {
        let path = if std::ptr::eq(to, &owners[2]) {
            "follow"
        } else {
            "friend"
        };
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/{path}", to.profile_id),
                &from.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let signed_in = newest_first(&[public, members]);
    assert_eq!(
        people(&app, &Auth::None, &["city:eq:Lisbon"]).await,
        [public.profile_id]
    );
    for (who, auth) in [
        ("a member", &pal.auth),
        ("the owner of the private one", &private.auth),
        ("the owner of the friends' one", &friends.auth),
        ("staff", &boss.auth),
    ] {
        assert_eq!(
            people(&app, auth, &["city:eq:Lisbon"]).await,
            signed_in,
            "{who}"
        );
    }
    // Search says the same.
    let found = app
        .get(
            &query("/api/v1/search/profiles?q=in_", &["city:eq:Lisbon"]),
            &boss.auth,
        )
        .await;
    let mut found = ids(&ok(&found, StatusCode::OK));
    found.sort_by_key(|id| std::cmp::Reverse(id.get()));
    assert_eq!(found, signed_in);
    let found = app
        .get(
            &query("/api/v1/search/profiles?q=in_", &["city:eq:Lisbon"]),
            &Auth::None,
        )
        .await;
    assert_eq!(ids(&ok(&found, StatusCode::OK)), [public.profile_id]);
}

/// What the definition says now decides, whatever was stored with the
/// values, and a change shows in the very next list.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn definition_changes_apply_at_once(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let city = field(&app, &boss, "person", "city", "text", json!({})).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    set(
        &app,
        &ana,
        json!([value("city", json!({ "type": "text", "value": "Lisbon" }))]),
    )
    .await;
    let lisbon = ["city:eq:Lisbon"];
    assert_eq!(people(&app, &Auth::None, &lisbon).await, [ana.profile_id]);
    // Fixed for members: signed-in viewers only.
    change(&app, &boss, city, json!({ "audience_default": "members" })).await;
    assert_eq!(people(&app, &Auth::None, &lisbon).await, []);
    assert_eq!(people(&app, &bea.auth, &lisbon).await, [ana.profile_id]);
    // Fixed private, though stored public: no one.
    change(&app, &boss, city, json!({ "audience_default": "private" })).await;
    assert_eq!(people(&app, &bea.auth, &lisbon).await, []);
    assert_eq!(people(&app, &ana.auth, &lisbon).await, []);
    // Owners choose: values keep the private they had until their owners
    // choose; Ana opens hers and Bea's is for friends.
    change(&app, &boss, city, json!({ "audience_choosable": true })).await;
    assert_eq!(people(&app, &bea.auth, &lisbon).await, []);
    set(
        &app,
        &ana,
        json!([with_audience(
            "city",
            json!({ "type": "text", "value": "Lisbon" }),
            "public"
        )]),
    )
    .await;
    set(
        &app,
        &bea,
        json!([with_audience(
            "city",
            json!({ "type": "text", "value": "Lisbon" }),
            "friends"
        )]),
    )
    .await;
    assert_eq!(people(&app, &bea.auth, &lisbon).await, [ana.profile_id]);
    // From chosen to fixed private: Ana's public value stops matching.
    change(
        &app,
        &boss,
        city,
        json!({ "audience_choosable": false, "audience_default": "private" }),
    )
    .await;
    assert_eq!(people(&app, &Auth::None, &lisbon).await, []);
    assert_eq!(people(&app, &boss.auth, &lisbon).await, []);
    // Fixed public again: every value, Bea's stored for friends too.
    change(
        &app,
        &boss,
        city,
        json!({ "audience_choosable": false, "audience_default": "public" }),
    )
    .await;
    assert_eq!(
        people(&app, &Auth::None, &lisbon).await,
        newest_first(&[&ana, &bea])
    );
    // Shown only to moderators: a guest and a member find no one.
    change(&app, &boss, city, json!({ "visible_to": ["moderator"] })).await;
    assert_eq!(people(&app, &bea.auth, &lisbon).await, []);
    change(&app, &boss, city, json!({ "visible_to": [] })).await;
    // No longer searchable: refused.
    change(&app, &boss, city, json!({ "searchable": false })).await;
    let uri = query("/api/v1/people", &lisbon);
    assert_eq!(
        refused(&app, &uri).await,
        (
            "field_not_searchable".into(),
            "where[0]".into(),
            "field_not_searchable".into()
        )
    );
    // Deleted: unknown, though its values wait for the purge.
    change(&app, &boss, city, json!({ "searchable": true })).await;
    let reply = app
        .delete(&format!("/api/v1/admin/fields/{city}"), &boss.auth)
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    assert_eq!(refused(&app, &uri).await.0, "unknown_field");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn blocked_people_stay_out(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    let cyd = app.member("cyd").await;
    for who in [&ana, &bea, &cyd] {
        set(
            &app,
            who,
            json!([value("gender", json!({ "type": "select", "value": "2" }))]),
        )
        .await;
    }
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/block", bea.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    assert_eq!(
        people(&app, &ana.auth, &["gender:eq:2"]).await,
        newest_first(&[&ana, &cyd])
    );
    assert_eq!(
        people(&app, &bea.auth, &["gender:any:1,2"]).await,
        newest_first(&[&bea, &cyd])
    );
    assert_eq!(
        people(&app, &Auth::None, &["gender:eq:2"]).await,
        newest_first(&[&ana, &bea, &cyd])
    );
}

/// Pages of a filtered list hold every match once, in order, whichever
/// way the list is read.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn pages_hold_every_match_once(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(&app, &boss, "person", "height", "number", json!({})).await;
    field(&app, &boss, "person", "smoker", "boolean", json!({})).await;
    field(
        &app,
        &boss,
        "person",
        "visited",
        "checkboxes",
        json!({ "list": "Country" }),
    )
    .await;
    let mut matching = Vec::new();
    for i in 0..9 {
        let who = app.member(&format!("person{i}")).await;
        let gender = if i % 3 == 0 { "1" } else { "2" };
        let visited = if i % 2 == 0 {
            json!(["FR", "DE"])
        } else {
            json!(["DE"])
        };
        set(
            &app,
            &who,
            json!([
                value("gender", json!({ "type": "select", "value": gender })),
                value("height", json!({ "type": "number", "value": 150 + i * 5 })),
                value("smoker", json!({ "type": "boolean", "value": i % 3 == 0 })),
                value(
                    "visited",
                    json!({ "type": "checkboxes", "values": visited })
                ),
            ]),
        )
        .await;
        matching.push(who);
    }
    let women: Vec<&Member> = matching
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 3 != 0)
        .map(|(_, m)| m)
        .collect();
    let tall: Vec<&Member> = matching.iter().skip(4).collect();
    let all: Vec<&Member> = matching.iter().collect();
    for (conditions, expected) in [
        (vec!["gender:eq:2"], newest_first(&women)),
        // A walk of everyone, testing each.
        (vec!["smoker:eq:false"], newest_first(&women)),
        (vec!["height:range:170.."], newest_first(&tall)),
        // Each profile with both values once.
        (vec!["visited:any:FR,DE"], newest_first(&all)),
        (
            vec!["gender:eq:2", "height:range:170.."],
            newest_first(
                &women
                    .iter()
                    .copied()
                    .filter(|m| tall.iter().any(|t| t.profile_id == m.profile_id))
                    .collect::<Vec<_>>(),
            ),
        ),
    ] {
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut uri = query("/api/v1/people?limit=2", &conditions);
            if let Some(cursor) = &cursor {
                uri.push_str(&format!("&cursor={cursor}"));
            }
            let page = ok(&app.get(&uri, &Auth::None).await, StatusCode::OK);
            assert!(page["items"].as_array().unwrap().len() <= 2);
            seen.extend(ids(&page));
            match page["next_cursor"].as_str() {
                Some(next) => cursor = Some(next.to_owned()),
                None => break,
            }
        }
        assert_eq!(seen, expected, "{conditions:?}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn featured_people_filtered(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    let cyd = app.member("cyd").await;
    for (who, gender) in [(&ana, "2"), (&bea, "1"), (&cyd, "2")] {
        set(
            &app,
            who,
            json!([value(
                "gender",
                json!({ "type": "select", "value": gender })
            )]),
        )
        .await;
    }
    for who in [&ana, &bea] {
        let reply = app
            .put(
                &format!("/api/v1/profiles/{}/featured", who.profile_id),
                &boss.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let reply = app
        .get(
            &query("/api/v1/people?featured=true", &["gender:eq:2"]),
            &Auth::None,
        )
        .await;
    let page = ok(&reply, StatusCode::OK);
    assert_eq!(ids(&page), [ana.profile_id]);
    assert_eq!(page["items"][0]["featured"], true);
    assert_eq!(
        people(&app, &Auth::None, &["gender:eq:2"]).await,
        newest_first(&[&ana, &cyd])
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn conditions_that_cant_be_used_are_refused(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(&app, &boss, "person", "city", "text", json!({})).await;
    field(&app, &boss, "person", "height", "number", json!({})).await;
    field(&app, &boss, "person", "notes", "textarea", json!({})).await;
    field(&app, &boss, "person", "joined", "datetime", json!({})).await;
    field(
        &app,
        &boss,
        "person",
        "visited",
        "checkboxes",
        json!({ "list": "Country" }),
    )
    .await;
    field(
        &app,
        &boss,
        "person",
        "secret",
        "text",
        json!({ "searchable": false }),
    )
    .await;
    field(
        &app,
        &boss,
        "organization",
        "staff_count",
        "number",
        json!({}),
    )
    .await;
    let twenty_one = vec!["FR"; 21].join(",");
    let any_too_many = format!("visited:any:{twenty_one}");
    let nine: Vec<&str> = vec!["gender:eq:2"; 9];
    let cases: Vec<(Vec<&str>, &str, &str)> = vec![
        (vec!["gender"], "invalid_filter", "malformed"),
        (vec!["gender:eq"], "invalid_filter", "malformed"),
        (vec!["gender:is:2"], "invalid_filter", "unknown_operator"),
        (vec!["gender:eq:9"], "invalid_filter", "not_a_choice"),
        (vec!["visited:any:FR,XX"], "invalid_filter", "not_a_choice"),
        (vec!["height:eq:tall"], "invalid_filter", "invalid_value"),
        (vec!["height:range:.."], "invalid_filter", "empty_range"),
        (vec!["height:range:10"], "invalid_filter", "malformed"),
        (vec!["height:range:5..1"], "invalid_filter", "min_above_max"),
        (
            vec!["birthday:age:30..20"],
            "invalid_filter",
            "min_above_max",
        ),
        (vec!["birthday:age:x.."], "invalid_filter", "invalid_value"),
        (
            vec!["birthday:eq:2026-02-30"],
            "invalid_filter",
            "invalid_value",
        ),
        (
            vec!["joined:range:yesterday.."],
            "invalid_filter",
            "invalid_value",
        ),
        (vec!["city:eq:   "], "invalid_filter", "invalid_value"),
        (
            vec![any_too_many.as_str()],
            "too_many_filters",
            "too_many_values",
        ),
        (nine, "too_many_filters", "too_many_filters"),
        (
            vec!["city:range:a..b"],
            "unsupported_operator",
            "unsupported_operator",
        ),
        (
            vec!["notes:eq:hi"],
            "unsupported_operator",
            "unsupported_operator",
        ),
        (
            vec!["height:any:1,2"],
            "unsupported_operator",
            "unsupported_operator",
        ),
        (
            vec!["joined:eq:2026-01-01T00:00:00Z"],
            "unsupported_operator",
            "unsupported_operator",
        ),
        (
            vec!["height:age:1..2"],
            "unsupported_operator",
            "unsupported_operator",
        ),
        (vec!["shoe_size:eq:42"], "unknown_field", "unknown_field"),
        // An organization's field, on a list of people.
        (vec!["staff_count:eq:3"], "unknown_field", "unknown_field"),
        (
            vec!["secret:eq:x"],
            "field_not_searchable",
            "field_not_searchable",
        ),
        // The second condition is the one named.
        (
            vec!["gender:eq:2", "last_name:eq:x"],
            "field_not_searchable",
            "field_not_searchable",
        ),
    ];
    for (conditions, code, detail) in cases {
        let (got, at, got_detail) = refused(&app, &query("/api/v1/people", &conditions)).await;
        assert_eq!(
            (got.as_str(), got_detail.as_str()),
            (code, detail),
            "{conditions:?}"
        );
        let index = if code == "too_many_filters" && detail == "too_many_filters" {
            8
        } else {
            conditions.len() - 1
        };
        assert_eq!(at, format!("where[{index}]"), "{conditions:?}");
    }
    // Search: both kinds' fields may be named, but not together.
    let (code, _, detail) = refused(
        &app,
        &query(
            "/api/v1/search/profiles?q=ana",
            &["gender:eq:2", "staff_count:eq:3"],
        ),
    )
    .await;
    assert_eq!(
        (code.as_str(), detail.as_str()),
        ("invalid_filter", "mixed_kinds")
    );
    // A bad condition is refused even without words to search for.
    let (code, _, _) = refused(&app, &query("/api/v1/search/profiles", &["gender:eq:9"])).await;
    assert_eq!(code, "invalid_filter");
    // A single value given twice is still refused, as before.
    let reply = app.get("/api/v1/people?limit=1&limit=2", &Auth::None).await;
    reply.assert_problem(StatusCode::BAD_REQUEST, "invalid_query");
}

/// Search finds by words and fields together, and fields of one kind of
/// profile find only that kind.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_takes_fields_and_keeps_to_their_kind(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(
        &app,
        &boss,
        "organization",
        "staff_count",
        "number",
        json!({ "displays": ["signup", "edit", "info"] }),
    )
    .await;
    let ana = app.member("seedy_ana").await;
    let bea = app.member("seedy_bea").await;
    set(
        &app,
        &ana,
        json!([value("gender", json!({ "type": "select", "value": "2" }))]),
    )
    .await;
    set(
        &app,
        &bea,
        json!([value("gender", json!({ "type": "select", "value": "1" }))]),
    )
    .await;
    let reply = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({
                "kind": "organization", "display_name": "seedy works", "handle": "seedy_works",
                "fields": [value("staff_count", json!({ "type": "number", "value": 40 }))],
            }),
        )
        .await;
    let org: Id = serde_json::from_value(ok(&reply, StatusCode::CREATED)["id"].clone()).unwrap();
    let search = |conditions: &'static [&'static str]| {
        let app = &app;
        async move {
            let reply = app
                .get(
                    &query("/api/v1/search/profiles?q=seedy", conditions),
                    &Auth::None,
                )
                .await;
            let mut found = ids(&ok(&reply, StatusCode::OK));
            found.sort();
            found
        }
    };
    let mut everyone = vec![ana.profile_id, bea.profile_id, org];
    everyone.sort();
    assert_eq!(search(&[]).await, everyone);
    assert_eq!(search(&["gender:eq:2"]).await, [ana.profile_id]);
    assert_eq!(search(&["staff_count:range:10.."]).await, [org]);
    assert_eq!(search(&["staff_count:range:..10"]).await, []);
    // Without words nothing is found, filtered or not.
    let reply = app
        .get(
            &query("/api/v1/search/profiles", &["gender:eq:2"]),
            &Auth::None,
        )
        .await;
    assert_eq!(ok(&reply, StatusCode::OK), json!([]));
}

/// A page costs as many queries with three people as with one, whichever
/// way it is read: the candidates of a condition few meet (lists, numbers
/// and dates here), a walk of everyone (a condition on a boolean, which
/// has no values to read), the featured ones, or search.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_filtered_page_costs_the_same_whatever_it_holds(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(&app, &boss, "person", "height", "number", json!({})).await;
    field(&app, &boss, "person", "smoker", "boolean", json!({})).await;
    field(
        &app,
        &boss,
        "person",
        "visited",
        "checkboxes",
        json!({ "list": "Country" }),
    )
    .await;
    for i in 0..4 {
        let who = app.member(&format!("tall{i}")).await;
        set(
            &app,
            &who,
            json!([
                value("gender", json!({ "type": "select", "value": "2" })),
                value("height", json!({ "type": "number", "value": 180 })),
                value("smoker", json!({ "type": "boolean", "value": false })),
                value(
                    "visited",
                    json!({ "type": "checkboxes", "values": ["FR", "DE"] })
                ),
                value(
                    "birthday",
                    json!({ "type": "date", "value": years_ago(&app, 30, 0) })
                ),
            ]),
        )
        .await;
        let reply = app
            .put(
                &format!("/api/v1/profiles/{}/featured", who.profile_id),
                &boss.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let cases: [(&str, &[&str]); 7] = [
        ("/api/v1/people?", &["gender:eq:2"]),
        ("/api/v1/people?", &["smoker:eq:false"]),
        (
            "/api/v1/people?",
            &["visited:any:FR,DE,IT", "birthday:age:20..40"],
        ),
        (
            "/api/v1/people?",
            &["height:range:170..", "birthday:age:20..40"],
        ),
        (
            "/api/v1/people?featured=true&",
            &["gender:eq:2", "height:eq:180"],
        ),
        (
            "/api/v1/search/profiles?q=tall&",
            &["gender:eq:2", "height:range:170.."],
        ),
        ("/api/v1/people?", &[]),
    ];
    for (path, conditions) in cases {
        let mut counts = Vec::new();
        for limit in [1, 3] {
            let uri = query(&format!("{path}limit={limit}"), conditions);
            // Warm what a server would have warm.
            ok(&app.get(&uri, &boss.auth).await, StatusCode::OK);
            let (reply, queries) = app.count_queries(|| app.get(&uri, &boss.auth)).await;
            let body = ok(&reply, StatusCode::OK);
            if !path.contains("search") {
                assert_eq!(ids(&body).len(), limit, "{uri}");
            }
            counts.push(queries);
        }
        assert_eq!(counts[0], counts[1], "{path} {conditions:?}");
        // The list, and the viewer's ties to its rows for their Follow
        // (`profile_row`, docs/web-frame.md, "Row actions").
        assert!(
            counts[1] <= 2,
            "{path} {conditions:?}: {} queries",
            counts[1]
        );
    }
}

/// Without the fields module there are no fields to find people by:
/// conditions are refused rather than ignored.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_without_fields_refuses_conditions(pool: PgPool) {
    let app = TestApp::new(&pool, vec![Arc::new(una_graph::GraphModule)]).await;
    app.member("ana").await;
    let (code, at, _) = refused(&app, &query("/api/v1/people", &["gender:eq:2"])).await;
    assert_eq!((code.as_str(), at.as_str()), ("unknown_field", "where[0]"));
    let reply = app.get("/api/v1/people", &Auth::None).await;
    assert_eq!(ids(&ok(&reply, StatusCode::OK)).len(), 1);
}

/// A people block may carry conditions, which its endpoint passes on.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_people_block_passes_its_conditions(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    set(
        &app,
        &ana,
        json!([value("gender", json!({ "type": "select", "value": "2" }))]),
    )
    .await;
    set(
        &app,
        &bea,
        json!([value("gender", json!({ "type": "select", "value": "1" }))]),
    )
    .await;
    let page_id: i64 = sqlx::query_scalar(
        "INSERT INTO pages (id, uri, title_key) VALUES (9001, '/women', 'page.women') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO page_blocks (id, page_id, kind, params, cell, position)
         VALUES (9002, $1, 'identity.people', '{\"where\": [\"gender:eq:2\"]}', 'main', 0)",
    )
    .bind(page_id)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let reply = app
        .get("/api/v1/layout/resolve?path=/women", &Auth::None)
        .await;
    let body = ok(&reply, StatusCode::OK);
    let block = body["cells"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|cell| cell["blocks"].as_array().unwrap())
        .find(|b| b["kind"] == "identity.people")
        .unwrap_or_else(|| panic!("no people block in {body}"));
    assert_eq!(block["endpoint"], "/api/v1/people?where=gender%3Aeq%3A2");
    assert_eq!(ids(&block["data"]), [ana.profile_id]);
    let _ = bea;
}

/// Conditions more than `FEW_CANDIDATES` profiles meet are walked rather
/// than read from their values: by a list value's profiles newest first,
/// or by everyone newest first; and a rare condition next to them is still
/// the one read.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn common_conditions_are_walked(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    let height = field(&app, &boss, "person", "height", "number", json!({})).await;
    let common = una_identity::FEW_CANDIDATES + 5;
    // People with every other id a woman, all 170 tall, older ids first.
    sqlx::query(
        "WITH n AS (SELECT i, 4000000000000 + i AS id FROM generate_series(1, $1::bigint) i),
              a AS (INSERT INTO accounts (id, email) SELECT id, 'bulk' || i || '@example.test' FROM n),
              p AS (INSERT INTO profiles (id, account_id, kind, handle, display_name)
                    SELECT id, id, 'person', 'bulk_' || i, 'Bulk ' || i FROM n)
         INSERT INTO profile_field_values (profile_id, field_id, ord, t, n, audience)
         SELECT id, 1, 0, CASE WHEN i % 2 = 0 THEN '2' ELSE '1' END, NULL::float8, 'public'::audience FROM n
         UNION ALL
         SELECT id, $2, 0, NULL, 170, 'public' FROM n",
    )
    .bind(common * 2)
    .bind(height.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    set(
        &app,
        &ana,
        json!([
            value("gender", json!({ "type": "select", "value": "2" })),
            value("height", json!({ "type": "number", "value": 199 })),
        ]),
    )
    .await;
    let newest = |n: i64, women: bool| -> Vec<Id> {
        (0..)
            .map(|k| 4_000_000_000_000 + common * 2 - k)
            .filter(|id| !women || (id - 4_000_000_000_000) % 2 == 0)
            .take(n as usize)
            .map(Id::from_raw)
            .collect()
    };
    let page = |conditions: &'static [&'static str], cursor: Option<String>| {
        let app = &app;
        async move {
            let mut uri = query("/api/v1/people?limit=3", conditions);
            if let Some(cursor) = cursor {
                uri.push_str(&format!("&cursor={cursor}"));
            }
            ok(&app.get(&uri, &Auth::None).await, StatusCode::OK)
        }
    };
    // A list value's profiles, newest first; then the next page.
    let first = page(&["gender:eq:2"], None).await;
    let mut expected = vec![ana.profile_id];
    expected.extend(newest(2, true));
    assert_eq!(ids(&first), expected);
    let next = page(
        &["gender:eq:2"],
        first["next_cursor"].as_str().map(str::to_owned),
    )
    .await;
    assert_eq!(ids(&next), newest(5, true)[2..]);
    // Everyone, newest first, tested each.
    let first = page(&["height:range:160..180"], None).await;
    assert_eq!(ids(&first), newest(3, false));
    let both = page(&["gender:eq:2", "height:range:160..180"], None).await;
    assert_eq!(ids(&both), newest(3, true));
    // A rare condition next to a common one is the one read.
    let rare = page(&["gender:eq:2", "height:range:190.."], None).await;
    assert_eq!(ids(&rare), [ana.profile_id]);
    assert_eq!(rare["next_cursor"], Value::Null);
}

/// A walk reads at most `SCAN_LIMIT` profiles a page: a page that reaches
/// it before it is full holds what it found, maybe nothing, and a cursor
/// from which the next page walks on, so every match is still found once.
/// Blocked, pending and suspended people stay out of every way a page is
/// read.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_walk_reads_a_bounded_number_of_profiles(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    let height = field(&app, &boss, "person", "height", "number", json!({})).await;
    let viewer = app.member("viewer").await;
    let scan = una_identity::SCAN_LIMIT;
    // Odd ones are women and even ones 190 tall, both far more than
    // `FEW_CANDIDATES`; only the three oldest odd ones are both.
    let bulk = (2 * una_identity::FEW_CANDIDATES + 10).max(scan + 10);
    let base: i64 = 4_000_000_000_000;
    sqlx::query(
        "WITH n AS (SELECT i, $3 + i AS id FROM generate_series(1, $1::bigint) i),
              a AS (INSERT INTO accounts (id, email) SELECT id, 'bulk' || i || '@example.test' FROM n),
              p AS (INSERT INTO profiles (id, account_id, kind, handle, display_name)
                    SELECT id, id, 'person', 'bulk_' || i, 'Bulk ' || i FROM n)
         INSERT INTO profile_field_values (profile_id, field_id, ord, t, n, audience)
         SELECT id, 1, 0, CASE WHEN i % 2 = 1 THEN '2' ELSE '1' END, NULL::float8, 'public'::audience FROM n
         UNION ALL
         SELECT id, $2, 0, NULL, CASE WHEN i % 2 = 0 OR i <= 6 THEN 190 ELSE 170 END, 'public' FROM n",
    )
    .bind(bulk)
    .bind(height.get())
    .bind(base)
    .execute(&pool)
    .await
    .unwrap();
    // Of the three, one is suspended and one blocks the viewer.
    sqlx::query("UPDATE profiles SET status = 'suspended' WHERE id = $1")
        .bind(base + 3)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO blocks (blocker_id, blocked_id) VALUES ($1, $2)")
        .bind(base + 5)
        .bind(viewer.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let both = ["gender:eq:2", "height:range:185.."];
    // Every page: the ids each held and whether it said to go on.
    let walk = |auth: Auth| {
        let app = &app;
        async move {
            let mut pages = Vec::new();
            let mut cursor: Option<String> = None;
            loop {
                let mut uri = query("/api/v1/people?limit=20", &both);
                if let Some(cursor) = &cursor {
                    uri.push_str(&format!("&cursor={cursor}"));
                }
                let page = ok(&app.get(&uri, &auth).await, StatusCode::OK);
                pages.push(ids(&page));
                match page["next_cursor"].as_str() {
                    Some(next) => cursor = Some(next.to_owned()),
                    None => break,
                }
            }
            pages
        }
    };
    let pages = walk(viewer.auth.clone()).await;
    assert_eq!(pages.concat(), [Id::from_raw(base + 1)]);
    // Each page walked at most its share of `SCAN_LIMIT` (the newest
    // people first, the matches being the oldest): the first found no
    // one, yet said where to go on.
    assert!(pages.len() >= 2, "{pages:?}");
    assert!(pages[0].is_empty());
    // A guest isn't blocked: they find the one who blocks the viewer too.
    let pages = walk(Auth::None).await;
    assert_eq!(
        pages.concat(),
        [Id::from_raw(base + 5), Id::from_raw(base + 1)]
    );
    assert!(pages[0].is_empty());

    // The same three read as candidates once few enough are women:
    // suspended and blocked people stay out there too.
    sqlx::query("UPDATE profile_field_values SET t = '1' WHERE field_id = 1 AND profile_id > $1")
        .bind(base + 6)
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(
        people(&app, &viewer.auth, &both).await,
        [Id::from_raw(base + 1)]
    );
    sqlx::query("UPDATE profiles SET status = 'pending' WHERE id = $1")
        .bind(base + 1)
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    assert_eq!(people(&app, &viewer.auth, &both).await, []);
    assert_eq!(
        people(&app, &Auth::None, &both).await,
        [Id::from_raw(base + 5)]
    );
}

/// Conditions on one single-valued field that leave nothing match no
/// one, answered without asking the database.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn contradictions_match_no_one_at_once(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(
        &app,
        &boss,
        "person",
        "visited",
        "checkboxes",
        json!({ "list": "Country" }),
    )
    .await;
    let ana = app.member("ana").await;
    set(
        &app,
        &ana,
        json!([
            value("gender", json!({ "type": "select", "value": "2" })),
            value(
                "birthday",
                json!({ "type": "date", "value": years_ago(&app, 30, 0) })
            ),
            value(
                "visited",
                json!({ "type": "checkboxes", "values": ["FR", "DE"] })
            ),
        ]),
    )
    .await;
    for conditions in [
        &["gender:eq:1", "gender:eq:2"][..],
        &["gender:any:1,2", "gender:eq:2", "gender:eq:1"],
        &["birthday:age:20..25", "birthday:age:28..40"],
        &["birthday:range:..1990-01-01", "birthday:range:1995-01-01.."],
    ] {
        let uri = query("/api/v1/people", conditions);
        let (reply, queries) = app.count_queries(|| app.get(&uri, &Auth::None)).await;
        assert_eq!(ids(&ok(&reply, StatusCode::OK)), [], "{conditions:?}");
        assert_eq!(queries, 0, "{conditions:?}");
    }
    // What overlaps still matches, and a multi-choice field may hold both.
    for conditions in [
        &["gender:any:1,2", "gender:eq:2"][..],
        &["birthday:age:20..32", "birthday:age:28..40"],
        &["visited:eq:FR", "visited:eq:DE"],
    ] {
        assert_eq!(
            people(&app, &Auth::None, conditions).await,
            [ana.profile_id],
            "{conditions:?}"
        );
    }
}

/// A field profiles don't show can't be searched: hiding it takes effect
/// at once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_fields_profiles_show_are_searchable(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let city = field(&app, &boss, "person", "city", "text", json!({})).await;
    field(
        &app,
        &boss,
        "person",
        "pin",
        "text",
        json!({ "displays": ["edit"] }),
    )
    .await;
    field(
        &app,
        &boss,
        "person",
        "badge",
        "text",
        json!({ "displays": ["edit", "card"] }),
    )
    .await;
    let ana = app.member("ana").await;
    set(
        &app,
        &ana,
        json!([
            value("city", json!({ "type": "text", "value": "Lisbon" })),
            value("pin", json!({ "type": "text", "value": "1234" })),
            value("badge", json!({ "type": "text", "value": "Gold" })),
        ]),
    )
    .await;
    assert_eq!(
        people(&app, &Auth::None, &["city:eq:Lisbon"]).await,
        [ana.profile_id]
    );
    assert_eq!(
        people(&app, &Auth::None, &["badge:eq:Gold"]).await,
        [ana.profile_id]
    );
    let (code, _, _) = refused(&app, &query("/api/v1/people", &["pin:eq:1234"])).await;
    assert_eq!(code, "field_not_searchable");
    // UNA's way to hide a field: clear where it shows.
    change(&app, &boss, city, json!({ "displays": [] })).await;
    let (code, _, _) = refused(&app, &query("/api/v1/people", &["city:eq:Lisbon"])).await;
    assert_eq!(code, "field_not_searchable");
    // The standard birthday, hidden, can't be narrowed down by ranges.
    change(
        &app,
        &boss,
        Id::from_raw(2),
        json!({ "searchable": true, "displays": [] }),
    )
    .await;
    let (code, _, _) = refused(
        &app,
        &query("/api/v1/people", &["birthday:range:1990-01-01.."]),
    )
    .await;
    assert_eq!(code, "field_not_searchable");
}

/// Roles and audiences decide in search as in lists: a moderator finds by
/// a field shown to moderators, a member doesn't; a guest finds nothing by
/// a field for members; and fields of one kind find only that kind, even
/// a value an organization has for a person's field.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn search_keeps_roles_audiences_and_kinds(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    standard_searchable(&app, &boss).await;
    field(
        &app,
        &boss,
        "person",
        "rank",
        "text",
        json!({ "visible_to": ["moderator"] }),
    )
    .await;
    field(
        &app,
        &boss,
        "person",
        "club",
        "text",
        json!({ "audience_default": "members" }),
    )
    .await;
    let ana = app.member("seek_ana").await;
    let mo = app.member("seek_mo").await;
    let bea = app.member("seek_bea").await;
    app.grant(&mo, "moderator").await;
    // A field for moderators is written by one, its owner too.
    app.grant(&ana, "moderator").await;
    set(
        &app,
        &ana,
        json!([
            value("rank", json!({ "type": "text", "value": "Captain" })),
            value("club", json!({ "type": "text", "value": "Chess" })),
            value("gender", json!({ "type": "select", "value": "2" })),
        ]),
    )
    .await;
    let search = |auth: Auth, condition: &'static str| {
        let app = &app;
        async move {
            let reply = app
                .get(
                    &query("/api/v1/search/profiles?q=seek", &[condition]),
                    &auth,
                )
                .await;
            ids(&ok(&reply, StatusCode::OK))
        }
    };
    assert_eq!(
        search(mo.auth.clone(), "rank:eq:Captain").await,
        [ana.profile_id]
    );
    assert_eq!(
        people(&app, &mo.auth, &["rank:eq:Captain"]).await,
        [ana.profile_id]
    );
    assert_eq!(search(bea.auth.clone(), "rank:eq:Captain").await, []);
    assert_eq!(search(Auth::None, "club:eq:Chess").await, []);
    assert_eq!(
        search(bea.auth.clone(), "club:eq:Chess").await,
        [ana.profile_id]
    );
    // An organization whose values say what a woman's would.
    let reply = app
        .post(
            "/api/v1/profiles",
            &bea.auth,
            json!({ "kind": "organization", "display_name": "seek works", "handle": "seek_works" }),
        )
        .await;
    let org: Id = serde_json::from_value(ok(&reply, StatusCode::CREATED)["id"].clone()).unwrap();
    sqlx::query(
        "INSERT INTO profile_field_values (profile_id, field_id, ord, t, audience) VALUES ($1, 1, 0, '2', 'public')",
    )
    .bind(org.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(search(Auth::None, "gender:eq:2").await, [ana.profile_id]);
}

/// Values the viewer can't find don't count toward how common a condition
/// is: a value mostly kept for members is, to a guest, as rare as its
/// public ones, so their profiles are read rather than everyone walked.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn hidden_values_dont_make_a_condition_common(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    let mood = field(
        &app,
        &boss,
        "person",
        "mood",
        "select",
        json!({ "list": "Country", "audience_choosable": true }),
    )
    .await;
    let base: i64 = 4_000_000_000_000;
    sqlx::query(
        "WITH n AS (SELECT i, $3 + i AS id FROM generate_series(1, $1::bigint) i),
              a AS (INSERT INTO accounts (id, email) SELECT id, 'bulk' || i || '@example.test' FROM n),
              p AS (INSERT INTO profiles (id, account_id, kind, handle, display_name)
                    SELECT id, id, 'person', 'bulk_' || i, 'Bulk ' || i FROM n)
         INSERT INTO profile_field_values (profile_id, field_id, ord, t, audience)
         SELECT id, $2, 0, 'FR', 'members' FROM n",
    )
    .bind(una_identity::SCAN_LIMIT + 10)
    .bind(mood.get())
    .bind(base)
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    set(
        &app,
        &ana,
        json!([with_audience(
            "mood",
            json!({ "type": "select", "value": "FR" }),
            "public"
        )]),
    )
    .await;
    let reply = app
        .get(&query("/api/v1/people", &["mood:eq:FR"]), &Auth::None)
        .await;
    let page = ok(&reply, StatusCode::OK);
    assert_eq!(ids(&page), [ana.profile_id]);
    assert_eq!(page["next_cursor"], Value::Null, "read, not walked");
    // Signed in, the members' values count: common, so walked.
    let reply = app
        .get(&query("/api/v1/people?limit=3", &["mood:eq:FR"]), &ana.auth)
        .await;
    let page = ok(&reply, StatusCode::OK);
    assert_eq!(ids(&page).len(), 3);
    assert!(page["next_cursor"].is_string());
}

/// A condition matches only profiles a stranger of the viewer's class may
/// see: public ones, and those for members once signed in. So a value its
/// owner left public can't be found on a profile kept to followers,
/// friends or its owner, not even by the owner or a friend. Staff who may
/// edit any profile see them all anyway.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn conditions_never_match_a_closed_profile(pool: PgPool) {
    let (app, boss) = app(&pool).await;
    field(&app, &boss, "person", "city", "text", json!({})).await;
    field(&app, &boss, "person", "smoker", "boolean", json!({})).await;
    let mut owners = Vec::new();
    for audience in ["public", "members", "followers", "friends", "private"] {
        let who = app.member(&format!("of_{audience}")).await;
        // The values are public; the profile is what differs.
        set(
            &app,
            &who,
            json!([
                value("city", json!({ "type": "text", "value": "Porto" })),
                value("smoker", json!({ "type": "boolean", "value": true })),
            ]),
        )
        .await;
        let reply = app
            .patch(
                &format!("/api/v1/profiles/{}", who.profile_id),
                &who.auth,
                json!({ "about": "Sails.", "visible_to": audience }),
            )
            .await;
        ok(&reply, StatusCode::OK);
        owners.push(who);
    }
    sqlx::query("UPDATE profiles SET featured_at = now() WHERE handle::text LIKE 'of\\_%'")
        .execute(&pool)
        .await
        .unwrap();
    let [public, members, followers, friends, private] = &owners[..] else {
        unreachable!()
    };
    // A friend of the friends-only one and a follower of the followers' one.
    let pal = app.member("pal").await;
    for (from, to, path) in [
        (&pal, friends, "friend"),
        (friends, &pal, "friend"),
        (&pal, followers, "follow"),
    ] {
        let reply = app
            .post(
                &format!("/api/v1/profiles/{}/{path}", to.profile_id),
                &from.auth,
                json!({}),
            )
            .await;
        assert!(reply.status.is_success(), "{}", reply.body);
    }
    let everyone: Vec<&Member> = owners.iter().collect();
    let cases: [(&str, &Auth, Vec<Id>); 5] = [
        ("a guest", &Auth::None, vec![public.profile_id]),
        (
            "a friend and follower",
            &pal.auth,
            newest_first(&[public, members]),
        ),
        (
            "the owner of the private one",
            &private.auth,
            newest_first(&[public, members]),
        ),
        (
            "the owner of the friends' one",
            &friends.auth,
            newest_first(&[public, members]),
        ),
        ("staff", &boss.auth, newest_first(&everyone)),
    ];
    for (who, auth, expected) in &cases {
        // A rare condition (read from its values), one that walks people
        // (a boolean has no values to read first), the featured list and
        // search all say the same.
        for path in ["/api/v1/people", "/api/v1/people?featured=true"] {
            for condition in ["city:eq:Porto", "smoker:eq:true"] {
                let reply = app.get(&query(path, &[condition]), auth).await;
                let body = ok(&reply, StatusCode::OK);
                assert_eq!(&ids(&body), expected, "{who}, {path}, {condition}");
                // A match is the copy anyone may be shown: one that isn't
                // public comes by name and picture alone, also to a
                // member its `members` reaches and to staff.
                for profile in body["items"].as_array().unwrap() {
                    let public = profile["visible_to"] == "public";
                    assert_eq!(
                        (&profile["restricted"], &profile["about"], &profile["cover"]),
                        (
                            &json!(!public),
                            &json!(if public { "Sails." } else { "" }),
                            &Value::Null
                        ),
                        "{who}, {path}, {condition}: {profile}"
                    );
                }
            }
        }
        let found = app
            .get(
                &query("/api/v1/search/profiles?q=of_", &["city:eq:Porto"]),
                auth,
            )
            .await;
        let mut found = ids(&ok(&found, StatusCode::OK));
        found.sort_by_key(|id| std::cmp::Reverse(id.get()));
        assert_eq!(&found, expected, "{who}, search");
    }

    // Without a condition the lists show a profile by name: all but the
    // private ones to anyone signed in, and their own.
    let named = |body: Value| {
        let mut found = ids(&body);
        found.retain(|id| owners.iter().any(|o| o.profile_id == *id));
        found.sort_by_key(|id| std::cmp::Reverse(id.get()));
        found
    };
    let search = "/api/v1/search/profiles?q=of_";
    let guest = app.get(search, &Auth::None).await;
    assert_eq!(named(ok(&guest, StatusCode::OK)), [public.profile_id]);
    let signed_in = app.get(search, &pal.auth).await;
    assert_eq!(
        named(ok(&signed_in, StatusCode::OK)),
        newest_first(&[public, members, followers, friends])
    );
    let own = app.get(search, &private.auth).await;
    assert_eq!(named(ok(&own, StatusCode::OK)), newest_first(&everyone));
    let staff = app.get(search, &boss.auth).await;
    let staff = ok(&staff, StatusCode::OK);
    assert_eq!(named(staff.clone()), newest_first(&everyone));
    // Found by name and picture alone.
    for profile in staff.as_array().unwrap() {
        let public = profile["visible_to"] == "public";
        assert_eq!(profile["restricted"], !public, "{profile}");
        assert!(profile.get("contactable_by").is_none());
    }
}
