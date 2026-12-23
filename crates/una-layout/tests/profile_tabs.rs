#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Tabs a profile's own people add to its page (docs/list-navigation.md,
//! "Tabs on a profile's page"), and the parts of an event's page.

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_core::Clock;
use una_testkit::{Auth, Member, Reply, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_admin::AdminModule),
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_social::SocialModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_realtime::RealtimeModule),
            Arc::new(una_notify::NotifyModule),
            Arc::new(una_layout::LayoutModule),
            Arc::new(una_groups::GroupsModule),
            Arc::new(una_events::EventsModule),
            Arc::new(una_posts::PostsModule),
            Arc::new(una_discussions::DiscussionsModule),
            Arc::new(una_timeline::TimelineModule),
        ],
    )
    .await
}

async fn resolve(app: &TestApp, who: &Auth, path: &str) -> Reply {
    app.kernel.run_pending().await.unwrap();
    app.get(&format!("/api/v1/layout/resolve?path={path}"), who)
        .await
}

fn tabs_of(profile: impl std::fmt::Display) -> String {
    format!("/api/v1/profiles/{profile}/tabs")
}

fn id_of(reply: &Reply) -> String {
    reply.assert_ok()["id"].as_str().unwrap().to_owned()
}

/// Adds a tab to the page of `profile` and answers its id.
async fn add(
    app: &TestApp,
    who: &Member,
    profile: impl std::fmt::Display,
    name: &str,
    kind: &str,
    params: Value,
) -> String {
    let reply = app
        .post(
            &tabs_of(profile),
            &who.auth,
            json!({ "name": name, "kind": kind, "params": params }),
        )
        .await;
    reply.assert_status(StatusCode::CREATED);
    id_of(&reply)
}

/// The names of the tabs the page carries, in order.
fn names(page: &Reply) -> Vec<String> {
    page.assert_ok()["profile_tabs"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no tabs: {}", page.body))
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The titles of what the tab the path named lists.
fn listed(page: &Reply) -> Vec<String> {
    let list = &page.assert_ok()["profile_tabs"]["list"];
    assert!(list["error"].is_null(), "{list}");
    list["data"]["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no list: {}", page.body))
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_owned())
        .collect()
}

async fn discuss(app: &TestApp, who: &Member, title: &str, more: Value) -> String {
    let mut body = json!({ "title": title, "body_html": "<p>x</p>" });
    body.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    id_of(&app.post("/api/v1/discussions", &who.auth, body).await)
}

async fn group(app: &TestApp, owner: &Member, body: Value) -> String {
    id_of(&app.post("/api/v1/groups", &owner.auth, body).await)
}

/// `who` joins the open `group`, and `owner` gives them `role`.
async fn join_as(app: &TestApp, owner: &Member, who: &Member, group: &str, role: &str) {
    app.post(
        &format!("/api/v1/groups/{group}/membership"),
        &who.auth,
        json!({}),
    )
    .await
    .assert_ok();
    if role != "member" {
        app.put(
            &format!("/api/v1/groups/{group}/members/{}/role", who.profile_id),
            &owner.auth,
            json!({ "role": role }),
        )
        .await
        .assert_status(StatusCode::NO_CONTENT);
    }
}

async fn categories(app: &TestApp, pool: &PgPool) {
    sqlx::query(
        "INSERT INTO discussion_categories (id, slug, name, visible_to)
         VALUES (42, 'news', 'News', NULL), (43, 'staff', 'Staff only', '{admin}')",
    )
    .execute(pool)
    .await
    .unwrap();
    app.sync().await;
}

async fn set_visible_to(app: &TestApp, who: &Member, audience: &str) {
    app.patch(
        &format!("/api/v1/profiles/{}", who.profile_id),
        &who.auth,
        json!({ "visible_to": audience }),
    )
    .await
    .assert_ok();
}

/// `(action, actor, account, subject profile, subject item)` of an audit row
/// about a profile's page.
type AuditRow = (String, Option<i64>, Option<i64>, Option<i64>, Option<i64>);

async fn audited(pool: &PgPool) -> Vec<AuditRow> {
    sqlx::query_as(
        "SELECT action, account_id, subject_account_id, subject_profile_id, subject_item_id
         FROM admin_audit WHERE starts_with(action, 'profile.') ORDER BY id",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_keeps_tabs_on_their_page_for_everyone(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let page = format!("/people/{}", ana.profile_id);

    // None to start with, which the page says too.
    let before = resolve(&app, &bob.auth, &page).await;
    assert_eq!(
        before.assert_ok()["profile_tabs"],
        json!({ "items": [], "shown": null, "list": null })
    );

    let made = app
        .post(
            &tabs_of(ana.profile_id),
            &ana.auth,
            json!({ "name": " My talks ", "kind": "discussions.list", "params": { "sort": "top", "category": "" } }),
        )
        .await;
    made.assert_status(StatusCode::CREATED);
    let talks = id_of(&made);
    assert_eq!(made.body["name"], "My talks");
    assert_eq!(made.body["kind"], "discussions.list");
    // An empty value is left out.
    assert_eq!(made.body["params"], json!({ "sort": "top" }));
    assert_eq!(made.body["path"], format!("{page}/tabs/{talks}"));
    let endpoint = made.body["endpoint"].as_str().unwrap();
    assert!(
        endpoint.starts_with("/api/v1/discussions?")
            && endpoint.contains(&format!("author={}", ana.profile_id))
            && endpoint.contains("sort=top"),
        "{endpoint}"
    );
    app.get(endpoint, &bob.auth).await.assert_page_len(0);

    let posts = add(
        &app,
        &ana,
        ana.profile_id,
        "Essays",
        "posts.list",
        json!({}),
    )
    .await;
    let past = add(
        &app,
        &ana,
        ana.profile_id,
        "Was there",
        "events.list",
        json!({ "when": "past" }),
    )
    .await;

    // On the page and its sections, the same for whoever sees it.
    for who in [&ana.auth, &bob.auth, &Auth::None] {
        for path in [page.clone(), format!("{page}/about")] {
            let shown = resolve(&app, who, &path).await;
            assert_eq!(names(&shown), ["My talks", "Essays", "Was there"], "{path}");
            assert_eq!(shown.body["profile_tabs"]["shown"], Value::Null);
            assert_eq!(shown.body["profile_tabs"]["list"], Value::Null);
        }
    }
    // Not on bob's.
    let bobs = resolve(&app, &ana.auth, &format!("/people/{}", bob.profile_id)).await;
    assert_eq!(names(&bobs), Vec::<String>::new());
    // Nor anywhere on a page about no profile.
    let feed = resolve(&app, &ana.auth, "/discussions").await;
    assert_eq!(feed.assert_ok()["profile_tabs"], Value::Null);

    // Renamed: what it shows stays. Asked for something else: the name does.
    let talk = format!("{}/{talks}", tabs_of(ana.profile_id));
    let renamed = app
        .patch(&talk, &ana.auth, json!({ "name": "Talks" }))
        .await;
    assert_eq!(renamed.assert_ok()["params"], json!({ "sort": "top" }));
    let changed = app
        .patch(&talk, &ana.auth, json!({ "params": { "sort": "recent" } }))
        .await;
    assert_eq!(changed.assert_ok()["params"], json!({ "sort": "recent" }));
    assert_eq!(changed.body["name"], "Talks");
    // Another list starts with nothing asked of it.
    let other = app
        .patch(&talk, &ana.auth, json!({ "kind": "posts.list" }))
        .await;
    assert_eq!(other.assert_ok()["params"], json!({}));
    assert_eq!(other.body["kind"], "posts.list");

    app.put(
        &tabs_of(ana.profile_id),
        &ana.auth,
        json!({ "ids": [past, talks, posts] }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    let shown = resolve(&app, &bob.auth, &page).await;
    assert_eq!(names(&shown), ["Was there", "Talks", "Essays"]);

    app.delete(&talk, &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    app.delete(&talk, &ana.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);
    // One added now goes last.
    add(&app, &ana, ana.profile_id, "New", "posts.list", json!({})).await;
    let shown = resolve(&app, &Auth::None, &page).await;
    assert_eq!(names(&shown), ["Was there", "Essays", "New"]);

    // Her own page: nothing to audit.
    assert_eq!(audited(&pool).await, []);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_organizations_page_has_tabs_at_its_own_address(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bakery = id_of(
        &app.post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Bakery" }),
        )
        .await,
    );
    let tab = add(&app, &ana, &bakery, "Recipes", "posts.list", json!({})).await;
    let page = resolve(
        &app,
        &Auth::None,
        &format!("/organizations/{bakery}/tabs/{tab}"),
    )
    .await;
    assert_eq!(names(&page), ["Recipes"]);
    assert_eq!(page.body["uri"], "/organizations/{id}");
    assert_eq!(
        page.body["profile_tabs"]["items"][0]["path"],
        format!("/organizations/{bakery}/tabs/{tab}")
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_persons_tab_lists_what_they_wrote(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    categories(&app, &pool).await;
    discuss(&app, &ana, "First news", json!({ "category_id": "42" })).await;
    discuss(&app, &ana, "Loose", json!({})).await;
    discuss(&app, &ana, "Last news", json!({ "category_id": "42" })).await;
    discuss(&app, &bob, "Bob's news", json!({ "category_id": "42" })).await;
    discuss(&app, &ana, "Between us", json!({ "audience": "friends" })).await;

    let news = add(
        &app,
        &ana,
        ana.profile_id,
        "News",
        "discussions.list",
        json!({ "category": "42", "sort": "recent" }),
    )
    .await;
    let all = add(
        &app,
        &ana,
        ana.profile_id,
        "All",
        "discussions.list",
        json!({ "sort": "recent" }),
    )
    .await;
    let path = format!("/people/{}/tabs", ana.profile_id);
    for who in [&ana.auth, &bob.auth, &Auth::None] {
        let page = resolve(&app, who, &format!("{path}/{news}")).await;
        assert_eq!(listed(&page), ["Last news", "First news"]);
        assert_eq!(page.body["uri"], "/people/{id}");
        assert_eq!(page.body["section"], Value::Null);
        let tabs = &page.body["profile_tabs"];
        assert_eq!(tabs["shown"], news.as_str());
        assert_eq!(tabs["list"]["kind"], "discussions.list");
        assert_eq!(tabs["list"]["paged"], true);
        assert_eq!(names(&page), ["News", "All"]);
    }
    // A tab never shows more than its list would this viewer.
    let page = resolve(&app, &Auth::None, &format!("{path}/{all}")).await;
    assert_eq!(listed(&page), ["Last news", "Loose", "First news"]);
    let page = resolve(&app, &ana.auth, &format!("{path}/{all}")).await;
    assert_eq!(
        listed(&page),
        ["Between us", "Last news", "Loose", "First news"]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_groups_tab_lists_what_was_posted_in_it(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    join_as(&app, &ana, &bob, &club, "member").await;
    let inside = json!({ "context_id": club });
    discuss(&app, &ana, "By ana", inside.clone()).await;
    discuss(&app, &bob, "By bob", inside).await;
    discuss(&app, &ana, "Outside", json!({})).await;

    let tab = add(
        &app,
        &ana,
        &club,
        "Talk",
        "discussions.list",
        json!({ "sort": "recent" }),
    )
    .await;
    let page = resolve(&app, &bob.auth, &format!("/groups/{club}/tabs/{tab}")).await;
    assert_eq!(listed(&page), ["By bob", "By ana"]);
    assert_eq!(page.body["uri"], "/groups/{id}");
    let endpoint = page.body["profile_tabs"]["items"][0]["endpoint"]
        .as_str()
        .unwrap();
    assert!(endpoint.contains(&format!("context={club}")), "{endpoint}");

    // On its sections too, not on a page of its own that isn't about it.
    for part in ["about", "members", "content"] {
        let page = resolve(&app, &bob.auth, &format!("/groups/{club}/{part}")).await;
        assert_eq!(names(&page), ["Talk"], "{part}");
    }
    let form = resolve(&app, &ana.auth, &format!("/groups/{club}/edit")).await;
    assert_eq!(form.assert_ok()["profile_tabs"], Value::Null);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tab_is_found_only_under_its_own_profile(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let anas = add(&app, &ana, ana.profile_id, "Mine", "posts.list", json!({})).await;
    let bobs = add(&app, &bob, bob.profile_id, "His", "posts.list", json!({})).await;

    for path in [
        format!("/people/{}/tabs/999", ana.profile_id),
        format!("/people/{}/tabs/{bobs}", ana.profile_id),
        format!("/people/{}/tabs/x", ana.profile_id),
        format!("/people/{}/tabs", ana.profile_id),
        format!("/people/{}/tabs/99999999999999999999", ana.profile_id),
        format!("/people/999999999/tabs/{anas}"),
    ] {
        for who in [&ana.auth, &Auth::None] {
            let page = resolve(&app, who, &path).await;
            // A profile that isn't there is answered as its page is, with no tab of anyone's.
            if path.starts_with("/people/999999999") {
                assert!(page.body["profile_tabs"].is_null(), "{}", page.body);
            } else {
                page.assert_status(StatusCode::NOT_FOUND);
            }
        }
    }
    // Ana's own page doesn't reach bob's tab.
    let under_ana = format!("{}/{bobs}", tabs_of(ana.profile_id));
    for body in [
        json!({ "name": "Taken" }),
        json!({ "kind": "posts.list" }),
        json!({ "params": { "sort": "top" } }),
    ] {
        app.patch(&under_ana, &ana.auth, body)
            .await
            .assert_status(StatusCode::NOT_FOUND);
    }
    app.delete(&under_ana, &ana.auth)
        .await
        .assert_status(StatusCode::NOT_FOUND);
    let page = resolve(&app, &ana.auth, &format!("/people/{}", bob.profile_id)).await;
    assert_eq!(names(&page), ["His"]);
}

/// What each way to change a page's tabs answers `who`.
async fn refusals(app: &TestApp, who: &Auth, profile: &str, tab: &str) -> Vec<StatusCode> {
    let (tabs, one) = (tabs_of(profile), format!("{}/{tab}", tabs_of(profile)));
    vec![
        app.post(&tabs, who, json!({ "name": "X", "kind": "posts.list" }))
            .await
            .status,
        app.put(&tabs, who, json!({ "ids": [tab] })).await.status,
        app.patch(&one, who, json!({ "name": "X" })).await.status,
        app.patch(&one, who, json!({ "params": { "sort": "top" } }))
            .await
            .status,
        app.delete(&one, who).await.status,
    ]
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_a_pages_own_people_change_its_tabs(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let (admin, moderator, plain, outsider) = (
        app.member("adam").await,
        app.member("mona").await,
        app.member("paul").await,
        app.member("outsider").await,
    );
    let mine = add(&app, &ana, ana.profile_id, "Mine", "posts.list", json!({})).await;
    let own = ana.profile_id.to_string();
    let all = |status: StatusCode| vec![status; 5];
    assert_eq!(
        refusals(&app, &Auth::None, &own, &mine).await,
        all(StatusCode::UNAUTHORIZED)
    );
    assert_eq!(
        refusals(&app, &outsider.auth, &own, &mine).await,
        all(StatusCode::FORBIDDEN)
    );

    let club = group(&app, &ana, json!({ "display_name": "Club" })).await;
    join_as(&app, &ana, &admin, &club, "admin").await;
    join_as(&app, &ana, &moderator, &club, "moderator").await;
    join_as(&app, &ana, &plain, &club, "member").await;
    // An admin of the group who didn't make it.
    let theirs = add(&app, &admin, &club, "Essays", "posts.list", json!({})).await;
    assert_eq!(
        refusals(&app, &Auth::None, &club, &theirs).await,
        all(StatusCode::UNAUTHORIZED)
    );
    for who in [&moderator, &plain, &outsider] {
        assert_eq!(
            refusals(&app, &who.auth, &club, &theirs).await,
            all(StatusCode::FORBIDDEN)
        );
    }
    // Who may not is told so before what was wrong with what they sent.
    app.post(
        &tabs_of(&club),
        &plain.auth,
        json!({ "name": "X", "kind": "nope" }),
    )
    .await
    .assert_status(StatusCode::FORBIDDEN);
    let page = resolve(&app, &plain.auth, &format!("/groups/{club}")).await;
    assert_eq!(names(&page), ["Essays"]);

    // No profile, whoever asks, admin of a group or not.
    app.post(
        &tabs_of(999),
        &ana.auth,
        json!({ "name": "X", "kind": "posts.list" }),
    )
    .await
    .assert_status(StatusCode::NOT_FOUND);
    // Once no admin, no longer let in.
    app.put(
        &format!("/api/v1/groups/{club}/members/{}/role", admin.profile_id),
        &ana.auth,
        json!({ "role": "member" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    assert_eq!(
        refusals(&app, &admin.auth, &club, &theirs).await,
        all(StatusCode::FORBIDDEN)
    );
    assert_eq!(audited(&pool).await, []);
}

/// A secret group is answered to an outsider word for word as a profile that
/// isn't there.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_secret_group_isnt_given_away(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let cabal = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "visibility": "secret" }),
    )
    .await;
    let tab = add(&app, &ana, &cabal, "Plots", "posts.list", json!({})).await;
    assert_eq!(
        refusals(&app, &bob.auth, &cabal, &tab).await,
        vec![StatusCode::NOT_FOUND; 5]
    );
    let new = json!({ "name": "X", "kind": "posts.list" });
    let secret = app.post(&tabs_of(&cabal), &bob.auth, new.clone()).await;
    let nothing = app.post(&tabs_of(999), &bob.auth, new).await;
    assert_eq!(secret.body, nothing.body);
    // Nor is a tab of it, by what is said of a body that can't be.
    let bad = json!({ "params": { "sort": "nope" } });
    let there = app
        .patch(
            &format!("{}/{tab}", tabs_of(&cabal)),
            &bob.auth,
            bad.clone(),
        )
        .await;
    let not = app
        .patch(&format!("{}/999", tabs_of(&cabal)), &bob.auth, bad)
        .await;
    assert_eq!((there.status, &there.body), (not.status, &not.body));

    for who in [&bob.auth, &Auth::None] {
        for path in [
            format!("/groups/{cabal}"),
            format!("/groups/{cabal}/tabs/{tab}"),
            format!("/groups/{cabal}/tabs/999"),
        ] {
            let page = resolve(&app, who, &path).await;
            assert!(page.body["profile_tabs"].is_null(), "{path}: {}", page.body);
            assert!(!page.body.to_string().contains("Plots"), "{}", page.body);
        }
    }
    let page = resolve(&app, &ana.auth, &format!("/groups/{cabal}/tabs/{tab}")).await;
    assert_eq!(names(&page), ["Plots"]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_private_profiles_tabs_are_for_those_it_lets_in(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob, friend, blocked) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("friend").await,
        app.member("blocked").await,
    );
    for (who, whom) in [(&friend, &ana), (&ana, &friend)] {
        app.post(
            &format!("/api/v1/profiles/{}/friend", whom.profile_id),
            &who.auth,
            json!({}),
        )
        .await
        .assert_ok();
    }
    app.post(
        &format!("/api/v1/profiles/{}/block", blocked.profile_id),
        &ana.auth,
        json!({}),
    )
    .await
    .assert_ok();
    let tab = add(&app, &ana, ana.profile_id, "Diary", "posts.list", json!({})).await;
    let page = format!("/people/{}", ana.profile_id);

    for (audience, in_, out) in [
        (
            "friends",
            vec![&ana.auth, &friend.auth],
            vec![&bob.auth, &blocked.auth, &Auth::None],
        ),
        (
            "members",
            vec![&ana.auth, &friend.auth, &bob.auth],
            vec![&blocked.auth, &Auth::None],
        ),
    ] {
        set_visible_to(&app, &ana, audience).await;
        for who in in_ {
            assert_eq!(names(&resolve(&app, who, &page).await), ["Diary"]);
            let shown = resolve(&app, who, &format!("{page}/tabs/{tab}")).await;
            assert_eq!(listed(&shown), Vec::<String>::new());
        }
        for who in out {
            let closed = resolve(&app, who, &page).await;
            assert_eq!(closed.assert_ok()["profile_tabs"], Value::Null);
            // One that is there and one that isn't are answered alike, as the page is.
            for id in [tab.as_str(), "999"] {
                let asked = resolve(&app, who, &format!("{page}/tabs/{id}")).await;
                assert_eq!(asked.body, closed.body, "{audience}: {id}");
            }
        }
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_change_any_page_and_it_is_audited(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moe) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moe, "moderator").await;
    let cabal = group(
        &app,
        &ana,
        json!({ "display_name": "Cabal", "visibility": "secret" }),
    )
    .await;
    for page in [ana.profile_id.to_string(), cabal.clone()] {
        let kept = add(&app, &ana, &page, "Kept", "posts.list", json!({})).await;
        let tab = add(&app, &moe, &page, "Rude", "posts.list", json!({})).await;
        let one = format!("{}/{tab}", tabs_of(&page));
        app.patch(&one, &moe.auth, json!({ "name": "Polite" }))
            .await
            .assert_ok();
        app.put(&tabs_of(&page), &moe.auth, json!({ "ids": [tab, kept] }))
            .await
            .assert_status(StatusCode::NO_CONTENT);
        app.delete(&one, &moe.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
        // Refused, so not recorded.
        app.delete(&one, &moe.auth)
            .await
            .assert_status(StatusCode::NOT_FOUND);
    }
    let (staff, owner) = (Some(moe.account_id.get()), Some(ana.account_id.get()));
    let actions = ["tab_add", "tab_edit", "tab_order", "tab_remove"];
    let group_id = cabal.parse::<i64>().unwrap();
    // A group's rows name it as the item too, as every other by staff does.
    let expected: Vec<AuditRow> = [(ana.profile_id.get(), None), (group_id, Some(group_id))]
        .into_iter()
        .flat_map(|(page, item)| {
            actions.map(|a| (format!("profile.{a}"), staff, owner, Some(page), item))
        })
        .collect();
    assert_eq!(audited(&pool).await, expected);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tab_takes_only_what_is_the_same_for_everyone(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    categories(&app, &pool).await;
    let tab = add(
        &app,
        &ana,
        ana.profile_id,
        "News",
        "discussions.list",
        json!({ "category": "42" }),
    )
    .await;
    let tabs = tabs_of(ana.profile_id);
    let discussions =
        |params: Value| json!({ "name": "X", "kind": "discussions.list", "params": params });
    for (body, field, code) in [
        // No list of its own things, or of nobody's.
        (
            json!({ "name": "X", "kind": "events.attendees" }),
            "kind",
            "not_a_list",
        ),
        (
            json!({ "name": "X", "kind": "timeline.profile" }),
            "kind",
            "not_a_list",
        ),
        (
            json!({ "name": "X", "kind": "groups.list" }),
            "kind",
            "not_a_list",
        ),
        (
            json!({ "name": "X", "kind": "discussions.categories" }),
            "kind",
            "not_a_list",
        ),
        (
            json!({ "name": "X", "kind": "layout.text" }),
            "kind",
            "not_a_list",
        ),
        (json!({ "name": "X", "kind": "nope" }), "kind", "not_a_list"),
        // Its own viewer's, someone else's, or a search.
        (
            discussions(json!({ "filter": "unread" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "context": "12" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "author": "12" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "q": "kayak" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "limit": "50" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "when": "past" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "sort": "nope" })),
            "params",
            "not_in_list",
        ),
        // A category that isn't there, one she may not see, and none of a list that has none.
        (
            discussions(json!({ "category": "99" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "category": "43" })),
            "params",
            "not_in_list",
        ),
        (
            discussions(json!({ "category": "news" })),
            "params",
            "not_in_list",
        ),
        (
            json!({ "name": "X", "kind": "events.list", "params": { "category": "42" } }),
            "params",
            "not_in_list",
        ),
        (discussions(json!({ "sort": "a b" })), "params", "invalid"),
        (
            json!({ "name": " ", "kind": "posts.list" }),
            "name",
            "length",
        ),
        (
            json!({ "name": "x".repeat(41), "kind": "posts.list" }),
            "name",
            "length",
        ),
    ] {
        let refused = app.post(&tabs, &ana.auth, body.clone()).await;
        refused.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        let error = &refused.body["errors"][0];
        assert_eq!(
            (error["field"].as_str(), error["code"].as_str()),
            (Some(field), Some(code)),
            "{body}: {}",
            refused.body
        );
    }
    // A change is held to the same, by the list the tab has or is given.
    let one = format!("{tabs}/{tab}");
    for body in [
        json!({ "name": "" }),
        json!({ "kind": "timeline.profile" }),
        json!({ "params": { "filter": "unread" } }),
        json!({ "params": { "when": "past" } }),
        json!({ "kind": "events.list", "params": { "category": "42" } }),
    ] {
        app.patch(&one, &ana.auth, body)
            .await
            .assert_status(StatusCode::UNPROCESSABLE_ENTITY);
    }
    let page = resolve(&app, &ana.auth, &format!("/people/{}", ana.profile_id)).await;
    assert_eq!(names(&page), ["News"]);
    assert_eq!(
        page.body["profile_tabs"]["items"][0]["params"],
        json!({ "category": "42" })
    );

    // The longest name, in letters rather than bytes, and an events list's other half.
    add(
        &app,
        &ana,
        ana.profile_id,
        &"ж".repeat(40),
        "events.list",
        json!({ "when": "past" }),
    )
    .await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_past_events_tab_lists_past_events(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for (title, hours) in [("Over", -48), ("Ahead", 48)] {
        let starts = app.clock.now() + chrono::Duration::hours(hours);
        app.post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": title, "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await
        .assert_status(StatusCode::CREATED);
    }
    let past = add(
        &app,
        &ana,
        ana.profile_id,
        "Past",
        "events.list",
        json!({ "when": "past" }),
    )
    .await;
    let next = add(&app, &ana, ana.profile_id, "Next", "events.list", json!({})).await;
    let at = |tab: String| format!("/people/{}/tabs/{tab}", ana.profile_id);
    assert_eq!(
        listed(&resolve(&app, &Auth::None, &at(past)).await),
        ["Over"]
    );
    assert_eq!(
        listed(&resolve(&app, &Auth::None, &at(next)).await),
        ["Ahead"]
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_page_has_ten_tabs_at_most_in_the_order_given(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let tabs = tabs_of(ana.profile_id);
    let mut ids = Vec::new();
    for n in 0..10 {
        let name = format!("Tab {n}");
        ids.push(add(&app, &ana, ana.profile_id, &name, "posts.list", json!({})).await);
    }
    app.post(
        &tabs,
        &ana.auth,
        json!({ "name": "One more", "kind": "posts.list" }),
    )
    .await
    .assert_problem(StatusCode::CONFLICT, "profile_tabs_full");
    // Hers alone are counted.
    let bobs = add(&app, &bob, bob.profile_id, "His", "posts.list", json!({})).await;

    let mut twice = ids.clone();
    twice[9] = ids[0].clone();
    let mut foreign = ids.clone();
    foreign[9] = bobs;
    let mut more = ids.clone();
    more.push(ids[0].clone());
    for bad in [ids[1..].to_vec(), twice, foreign, more, Vec::new()] {
        let refused = app.put(&tabs, &ana.auth, json!({ "ids": bad })).await;
        refused.assert_status(StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.body["errors"][0]["field"], "ids");
        assert_eq!(refused.body["errors"][0]["code"], "not_every_tab");
    }
    ids.reverse();
    app.put(&tabs, &ana.auth, json!({ "ids": ids }))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    let page = resolve(&app, &bob.auth, &format!("/people/{}", ana.profile_id)).await;
    let wanted: Vec<String> = (0..10).rev().map(|n| format!("Tab {n}")).collect();
    assert_eq!(names(&page), wanted);
}

/// A client's copy of the page and the one kept in memory for guests both
/// show a change at once.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_of_tabs_changes_the_page_held(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::LayoutSettings {
                guest_cache_seconds: 300,
            },
        )
        .await
        .unwrap();
    let page = format!("/people/{}", ana.profile_id);
    let version = async || {
        app.sync().await;
        let held = resolve(&app, &bob.auth, &page).await;
        held.assert_ok()["version"].as_str().unwrap().to_owned()
    };
    let bare = version().await;
    assert_eq!(bare, version().await);
    let about = |reply: &Reply| -> Value {
        reply.assert_ok()["cells"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|c| c["blocks"].as_array().unwrap())
            .find(|b| b["kind"] == "identity.profile")
            .unwrap()["data"]["about"]
            .clone()
    };
    assert_eq!(about(&resolve(&app, &Auth::None, &page).await), "");
    app.patch(
        &format!("/api/v1/profiles/{}", ana.profile_id),
        &ana.auth,
        json!({ "about": "Sails." }),
    )
    .await
    .assert_ok();
    // The guests' page is kept: a new description isn't in it yet.
    assert_eq!(about(&resolve(&app, &Auth::None, &page).await), "");

    let mut seen = vec![version().await];
    let mut changed = async |names_now: &[&str]| {
        let now = version().await;
        assert!(!seen.contains(&now), "{names_now:?}");
        seen.push(now);
        let kept = resolve(&app, &Auth::None, &page).await;
        assert_eq!(names(&kept), names_now);
        // And the one read next is kept in turn.
        assert_eq!(resolve(&app, &Auth::None, &page).await.body, kept.body);
    };
    let one = add(&app, &ana, ana.profile_id, "One", "posts.list", json!({})).await;
    changed(&["One"]).await;
    let two = add(&app, &ana, ana.profile_id, "Two", "posts.list", json!({})).await;
    changed(&["One", "Two"]).await;
    let tabs = tabs_of(ana.profile_id);
    app.patch(
        &format!("{tabs}/{one}"),
        &ana.auth,
        json!({ "name": "First" }),
    )
    .await
    .assert_ok();
    changed(&["First", "Two"]).await;
    app.put(&tabs, &ana.auth, json!({ "ids": [two, one] }))
        .await
        .assert_status(StatusCode::NO_CONTENT);
    changed(&["Two", "First"]).await;
    app.delete(&format!("{tabs}/{two}"), &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    changed(&["First"]).await;

    // The page a client holds is answered again by the change stream.
    let held = app
        .post(
            "/api/v1/sync",
            &bob.auth,
            json!({ "holds": [{ "type": "page", "id": ana.profile_id, "version": bare }] }),
        )
        .await;
    assert_eq!(
        held.assert_ok()["changes"][0]["data"]["profile_tabs"]["items"][0]["name"],
        "First",
        "{}",
        held.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_profiles_tabs_and_views_go_with_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    for who in [&ana, &bob] {
        add(&app, who, who.profile_id, "Words", "posts.list", json!({})).await;
        app.post(
            "/api/v1/me/saved-views",
            &who.auth,
            json!({ "path": "/discussions", "name": "Newest", "params": { "sort": "newest" } }),
        )
        .await
        .assert_status(StatusCode::CREATED);
    }
    app.confirm(&ana).await;
    app.post(
        "/api/v1/me/delete",
        &ana.auth,
        json!({ "current_password": "a long passphrase" }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    app.kernel.run_pending().await.unwrap();
    let left: Vec<(String, i64)> = sqlx::query_as(
        "SELECT 'tab', profile_id FROM profile_tabs
         UNION ALL SELECT 'view', profile_id FROM layout_saved_views ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let bob = bob.profile_id.get();
    assert_eq!(left, [("tab".to_owned(), bob), ("view".to_owned(), bob)]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tab_of_a_module_thats_off_waits_for_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let talks = add(
        &app,
        &ana,
        ana.profile_id,
        "Talks",
        "discussions.list",
        json!({}),
    )
    .await;
    let essays = add(
        &app,
        &ana,
        ana.profile_id,
        "Essays",
        "posts.list",
        json!({}),
    )
    .await;
    let past = add(&app, &ana, ana.profile_id, "Past", "events.list", json!({})).await;
    let page = format!("/people/{}", ana.profile_id);
    let switch = async |on: bool| {
        app.state()
            .modules()
            .set_enabled(app.state().db(), "discussions", on)
            .await
            .unwrap();
        app.sync().await;
    };
    switch(false).await;
    assert_eq!(
        names(&resolve(&app, &ana.auth, &page).await),
        ["Essays", "Past"]
    );
    resolve(&app, &ana.auth, &format!("{page}/tabs/{talks}"))
        .await
        .assert_status(StatusCode::NOT_FOUND);
    let refused = app
        .post(
            &tabs_of(ana.profile_id),
            &ana.auth,
            json!({ "name": "X", "kind": "discussions.list" }),
        )
        .await;
    assert_eq!(refused.body["errors"][0]["code"], "not_a_list");
    // The ones she sees are put in order without it, and it comes back after them.
    app.put(
        &tabs_of(ana.profile_id),
        &ana.auth,
        json!({ "ids": [past, essays] }),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);
    switch(true).await;
    assert_eq!(
        names(&resolve(&app, &ana.auth, &page).await),
        ["Past", "Essays", "Talks"]
    );
}

/// An event's attendees and comments have an address each under its page,
/// which is the event's page naming the part.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_events_parts_are_its_page(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let starts = app.clock.now() + chrono::Duration::hours(48);
    let event = id_of(
        &app.post(
            "/api/v1/events",
            &ana.auth,
            json!({ "title": "Meetup", "starts_at": starts, "timezone": "Europe/Berlin" }),
        )
        .await,
    );
    let whole = resolve(&app, &Auth::None, &format!("/events/{event}")).await;
    assert_eq!(whole.assert_ok()["section"], Value::Null);
    for section in ["attendees", "comments"] {
        for who in [&Auth::None, &ana.auth] {
            let page = resolve(&app, who, &format!("/events/{event}/{section}")).await;
            assert_eq!(page.assert_ok()["uri"], "/events/{id}");
            assert_eq!(page.body["section"], section);
            assert_eq!(page.body["params"], json!({ "id": event }));
            assert_eq!(page.body["title_key"], whole.body["title_key"]);
            assert_eq!(page.body["profile_tabs"], Value::Null);
        }
    }
    for path in [
        format!("/events/{event}/photos"),
        format!("/events/{event}/attendees/x"),
        // A post has no such part.
        "/posts/12/comments".to_owned(),
        "/events/attendees".to_owned(),
    ] {
        let page = resolve(&app, &ana.auth, &path).await;
        if path == "/events/attendees" {
            // The event of that id, which there is none of, as before.
            assert_eq!(page.body["section"], Value::Null, "{}", page.body);
        } else {
            page.assert_status(StatusCode::NOT_FOUND);
        }
    }
}
