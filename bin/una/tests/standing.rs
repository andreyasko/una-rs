//! What an account's standing and its refused writes come to across the
//! modules: someone suspended or waiting for approval changes nothing they
//! wrote, and a text refused as spam costs no use of a quota.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Member, TestApp};

fn picture() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(8, 8)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

async fn upload(app: &TestApp, who: &Member) -> String {
    let sent = app.upload(&who.auth, "a.png", &picture()).await;
    assert_eq!(sent.status, StatusCode::CREATED, "{}", sent.body);
    id(&sent.body)
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

async fn make(app: &TestApp, uri: &str, who: &Member, body: Value) -> Value {
    let reply = app.post(uri, &who.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{uri}: {}", reply.body);
    reply.body
}

/// A new item of each kind saying `text`, with the permission it takes.
fn new_items(text: &str, on: &str) -> Vec<(&'static str, String, Value)> {
    let html = format!("<p>{text}</p>");
    vec![
        (
            "posts.create",
            "/api/v1/posts".into(),
            json!({ "title": "A title", "body_html": html }),
        ),
        (
            "discussions.create",
            "/api/v1/discussions".into(),
            json!({ "title": "A title", "body_html": html, "resolvable": true }),
        ),
        (
            "events.create",
            "/api/v1/events".into(),
            json!({ "title": "A title", "body_html": html, "starts_at": "2030-05-01T10:00:00Z", "timezone": "Europe/Berlin" }),
        ),
        (
            "albums.create",
            "/api/v1/albums".into(),
            json!({ "title": "A title", "text_html": html }),
        ),
        (
            "timeline.post",
            "/api/v1/feed-posts".into(),
            json!({ "body_html": html }),
        ),
        (
            "social.comment",
            format!("/api/v1/content/{on}/comments"),
            json!({ "body": text }),
        ),
    ]
}

/// Whichever kind it is, a text the spam check refuses leaves the author's
/// limit as it was.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_text_refused_as_spam_costs_no_use_of_the_quota(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let ana = app.member("ana").await;
    let html = json!({ "title": "First", "body_html": "<p>Words</p>" });
    let on = id(&make(&app, "/api/v1/posts", &ana, html).await);
    app.state()
        .settings()
        .update_json(
            app.state().db(),
            "spam",
            json!({ "action": "refuse", "blocked_words": ["casino"] }),
        )
        .await
        .unwrap();
    sqlx::query("DELETE FROM permission_usage")
        .execute(&pool)
        .await
        .unwrap();

    let used = async |permission: &str| -> Option<i32> {
        sqlx::query_scalar("SELECT used FROM permission_usage WHERE permission = $1")
            .bind(permission)
            .fetch_optional(&pool)
            .await
            .unwrap()
    };
    let kinds = new_items("Come to the casino", &on);
    let clean = new_items("Come to the park", &on);
    for ((permission, uri, spam), (_, _, fine)) in kinds.iter().zip(clean) {
        let one = una_acl::Grant {
            allowed: true,
            quota: Some(una_kernel::Quota {
                count: 1,
                period_secs: 0,
            }),
        };
        app.state()
            .ext::<una_acl::Acl>()
            .set_grant(app.state().db(), "member", permission, Some(one))
            .await
            .unwrap();
        for _ in 0..2 {
            let refused = app.post(uri, &ana.auth, spam.clone()).await;
            assert_eq!(refused.code(), Some("spam"), "{uri}: {}", refused.body);
        }
        assert_eq!(used(permission).await, None, "{permission}");
        make(&app, uri, &ana, fine.clone()).await;
        assert_eq!(used(permission).await, Some(1), "{permission}");
        let past = app.post(uri, &ana.auth, fine).await;
        assert_eq!(past.code(), Some("quota_used_up"), "{uri}: {}", past.body);
    }

    // 30 refusals an hour are logged; those past it are answered alike.
    let bob = app.member("bob").await;
    let (_, uri, spam) = &kinds[5];
    for _ in 0..32 {
        let refused = app.post(uri, &bob.auth, spam.clone()).await;
        assert_eq!(refused.code(), Some("spam"));
    }
    make(&app, uri, &bob, json!({ "body": "Fair words" })).await;
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM spam_log WHERE account_id = $1")
        .bind(bob.account_id.get())
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(logged, 30);
}

/// Everything of an author's that they could change, and how: where it is
/// read, the change, and its delete.
struct Own {
    read: String,
    changes: Vec<(Method, String, Value)>,
    delete: String,
}

async fn own_items(app: &TestApp, ana: &Member) -> Vec<Own> {
    let host = app.member("host").await;
    let html = json!({ "title": "Theirs", "body_html": "<p>Words</p>" });
    let on = id(&make(app, "/api/v1/posts", &host, html).await);
    let mut all = Vec::new();
    for (permission, uri, body) in new_items("Some words", &on) {
        let made = make(app, &uri, ana, body).await;
        let feed = permission == "timeline.post";
        let id = id(if feed { &made["object"] } else { &made });
        let comment = permission == "social.comment";
        let path = if comment {
            format!("/api/v1/comments/{id}")
        } else {
            format!("{uri}/{id}")
        };
        let change = match permission {
            "timeline.post" => json!({ "body_html": "<p>Other words</p>" }),
            "social.comment" => json!({ "body": "Other words" }),
            _ => json!({ "title": "Another title" }),
        };
        let mut changes = vec![(Method::PATCH, path.clone(), change)];
        if permission == "albums.create" {
            let picture = json!({ "media_ids": [upload(app, ana).await] });
            changes.push((Method::POST, format!("{path}/items"), picture));
        }
        if permission == "discussions.create" {
            let resolution = format!("{path}/resolution");
            changes.push((Method::POST, resolution, json!({ "answer_id": null })));
        }
        if permission == "posts.create" {
            let poll = json!({ "question": "Where?", "options": ["Here", "There"] });
            changes.push((Method::POST, format!("/api/v1/content/{id}/poll"), poll));
        }
        all.push(Own {
            read: if comment { uri } else { path.clone() },
            changes,
            delete: path,
        });
    }
    let photo = json!({ "media_ids": [upload(app, ana).await] });
    let photos = make(app, "/api/v1/photos", ana, photo).await;
    let photo = format!("/api/v1/photos/{}", photos[0]["id"].as_str().unwrap());
    all.push(Own {
        read: photo.clone(),
        changes: vec![(
            Method::PATCH,
            photo.clone(),
            json!({ "title": "Another title" }),
        )],
        delete: photo,
    });
    all
}

/// Another profile of the account's, which acts as the first still.
async fn another_profile(app: &TestApp, who: &Member) -> String {
    let body =
        json!({ "kind": "organization", "display_name": "The other", "handle": "the_other" });
    id(&make(app, "/api/v1/profiles", who, body).await)
}

/// Whether the answer offers its author the change.
fn offered(read: &Value) -> &Value {
    let item = read["items"].get(0).unwrap_or(read);
    item["viewer"]
        .get("can_edit")
        .unwrap_or(&item["object"]["viewer"]["can_edit"])
}

/// Someone suspended, or whose profile waits for approval, changes nothing
/// they wrote and is offered no change, as they write nothing new; it
/// is theirs to delete all the same. Once in good standing again, they
/// change it as before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_limited_author_changes_nothing_they_wrote(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let ana = app.member("ana").await;
    let own = own_items(&app, &ana).await;
    let other = another_profile(&app, &ana).await;
    let act_as = async |profile: String| {
        let uri = "/api/v1/me/active-profile";
        let body = json!({ "profile_id": profile });
        let reply = app.call(Method::PUT, uri, &ana.auth, Some(body)).await;
        assert!(reply.status.is_success(), "{}", reply.body);
    };
    let confirmed = async |yes: bool| {
        sqlx::query(
            "UPDATE accounts SET email_verified_at = CASE WHEN $2 THEN now() END WHERE id = $1",
        )
        .bind(ana.account_id.get())
        .bind(yes)
        .execute(&pool)
        .await
        .unwrap();
        app.sync().await;
    };
    let stand = async |account: &'static str, profile: &'static str| {
        sqlx::query("UPDATE accounts SET status = $2::text::account_status WHERE id = $1")
            .bind(ana.account_id.get())
            .bind(account)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE profiles SET status = $2::text::profile_status WHERE id = $1")
            .bind(ana.profile_id.get())
            .bind(profile)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    for (account, profile, as_other, code) in [
        ("suspended", "active", false, "account_suspended"),
        ("active", "suspended", false, "account_suspended"),
        ("active", "pending", false, "profile_pending"),
        // Acting as another profile in good standing doesn't get around it.
        ("active", "suspended", true, "account_suspended"),
        ("active", "active", false, "email_unverified"),
    ] {
        stand(account, profile).await;
        confirmed(code != "email_unverified").await;
        if as_other {
            act_as(other.clone()).await;
        }
        for item in &own {
            for (method, uri, change) in &item.changes {
                let reply = app
                    .call(method.clone(), uri, &ana.auth, Some(change.clone()))
                    .await;
                // An album takes pictures from the profile that made it alone.
                let albums = as_other && uri.ends_with("/items");
                let code = if albums { "not_album_author" } else { code };
                assert_eq!(reply.code(), Some(code), "{method} {uri}: {}", reply.body);
            }
            let read = app.get(&item.read, &ana.auth).await;
            assert_eq!(read.status, StatusCode::OK, "{}: {}", item.read, read.body);
            assert_eq!(offered(&read.body), false, "{}: {}", item.read, read.body);
        }
        act_as(ana.profile_id.to_string()).await;
    }
    confirmed(true).await;
    stand("active", "active").await;
    for item in &own {
        let read = app.get(&item.read, &ana.auth).await;
        assert_eq!(offered(&read.body), true, "{}: {}", item.read, read.body);
        for (method, uri, change) in &item.changes {
            let reply = app
                .call(method.clone(), uri, &ana.auth, Some(change.clone()))
                .await;
            assert!(reply.status.is_success(), "{method} {uri}: {}", reply.body);
        }
    }
    stand("suspended", "active").await;
    for item in &own {
        app.delete(&item.delete, &ana.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }
}

/// Acting as a profile in good standing, someone is offered the change of
/// what another of their profiles wrote where it is made, and not where it
/// is refused: as staff, whatever that profile's standing, and where the
/// site lets a profile that waits for approval write.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_is_offered_where_it_is_made(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let ana = app.member("ana").await;
    let own = own_items(&app, &ana).await;
    app.kernel.run_pending().await.unwrap();
    let other = another_profile(&app, &ana).await;
    let body = json!({ "profile_id": other });
    app.call(
        Method::PUT,
        "/api/v1/me/active-profile",
        &ana.auth,
        Some(body),
    )
    .await
    .assert_ok();
    let stand = async |status: &'static str| {
        sqlx::query("UPDATE profiles SET status = $2::text::profile_status WHERE id = $1")
            .bind(ana.profile_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    let in_feed = std::cell::Cell::new(0);
    // The items whose change is made, each as offered: on its page, and by a
    // discussion's row for what resolves it.
    let made = async || {
        let mut made = Vec::new();
        let feed = app
            .get("/api/v1/feeds/public?limit=50", &ana.auth)
            .await
            .body;
        for item in &own {
            let read = app.get(&item.read, &ana.auth).await.body;
            // The feed's menu says the same; it leaves a discussion's author
            // to its page.
            let id = item.delete.rsplit('/').next().unwrap();
            let mut rows = feed["items"].as_array().unwrap().iter();
            if let Some(row) = rows.find(|row| row["object"]["id"] == id)
                && (offered(&read) == false || !item.read.contains("discussions"))
            {
                let mut actions = row["object"]["actions"].as_array().unwrap().iter();
                let edits = actions.any(|a| a["action"] == "social.edit");
                assert_eq!(edits, offered(&read) == true, "{}", item.read);
                in_feed.set(in_feed.get() + 1);
            }
            for (method, uri, change) in &item.changes {
                let resolves = uri.ends_with("/resolution");
                if !resolves && *method != Method::PATCH {
                    continue;
                }
                let is = if resolves {
                    let actions = read["actions"].as_array().unwrap();
                    actions.iter().any(|a| a["action"] == "discussions.resolve")
                } else {
                    offered(&read) == true
                };
                let reply = app
                    .call(method.clone(), uri, &ana.auth, Some(change.clone()))
                    .await;
                let done = reply.status.is_success();
                assert_eq!(is, done, "{method} {uri}: {}", reply.body);
                if done {
                    made.push(uri.split('/').nth(3).unwrap().to_owned());
                }
            }
        }
        made
    };
    stand("pending").await;
    assert_eq!(made().await, Vec::<String>::new());

    let acl = app.state().ext::<una_acl::Acl>();
    for permission in ["posts.create", "social.comment", "timeline.post"] {
        let given = una_acl::Grant {
            allowed: true,
            quota: None,
        };
        acl.set_grant(app.state().db(), "pending", permission, Some(given))
            .await
            .unwrap();
    }
    app.sync().await;
    assert_eq!(made().await, ["posts", "feed-posts", "comments"]);

    stand("suspended").await;
    assert_eq!(made().await, Vec::<String>::new());
    app.grant(&ana, "moderator").await;
    app.sync().await;
    let as_staff = made().await;
    for kind in ["posts", "discussions", "events", "albums", "photos"] {
        assert!(as_staff.contains(&kind.to_owned()), "{kind}: {as_staff:?}");
    }
    // Resolved, and its title changed.
    let discussions = as_staff.iter().filter(|kind| *kind == "discussions");
    assert_eq!(discussions.count(), 2);
    assert!(in_feed.get() > 12, "{}", in_feed.get());
}

/// The contact form is all a suspended account may use, whatever a site
/// grants it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_suspended_holds_the_contact_form_alone(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let acl = app.state().ext::<una_acl::Acl>();
    let suspended = una_acl::RoleSet::from_names(["suspended".to_owned()]);
    let given = una_acl::Grant {
        allowed: true,
        quota: None,
    };
    acl.set_grant(app.state().db(), "suspended", "posts.create", Some(given))
        .await
        .unwrap();
    let held: Vec<&str> = acl
        .specs()
        .iter()
        .map(|s| s.key)
        .filter(|p| acl.grant(&suspended, p).is_some())
        .collect();
    assert_eq!(held, ["contact.send"]);
}

/// A group's moderator locks and pins what others wrote in it, and not while
/// suspended; staff pin on anyone's timeline.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_suspended_moderator_neither_locks_nor_pins(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, cyd) = (app.member("ana").await, app.member("cyd").await);
    let staff = app.member("mod").await;
    app.grant(&staff, "moderator").await;
    let named = json!({ "display_name": "Readers" });
    let group = id(&make(&app, "/api/v1/groups", &ana, named).await);
    let joined = format!("/api/v1/groups/{group}/membership");
    app.post(&joined, &cyd.auth, json!({})).await.assert_ok();
    let role = format!("/api/v1/groups/{group}/members/{}/role", cyd.profile_id);
    app.put(&role, &ana.auth, json!({ "role": "moderator" }))
        .await
        .assert_ok();

    let talk = json!({ "title": "A title", "body_html": "<p>Hi</p>", "context_id": group });
    let talk = id(&make(&app, "/api/v1/discussions", &ana, talk).await);
    let said = json!({ "body_html": "<p>Hi</p>", "context_id": group });
    let said = id(&make(&app, "/api/v1/feed-posts", &ana, said).await);
    let own = json!({ "body_html": "<p>Mine</p>" });
    let own = id(&make(&app, "/api/v1/feed-posts", &ana, own).await);

    let writes = [
        format!("/api/v1/discussions/{talk}/lock"),
        format!("/api/v1/activities/{said}/pin"),
    ];
    let stand = async |status: &'static str| {
        sqlx::query("UPDATE accounts SET status = $2::text::account_status WHERE id = $1")
            .bind(cyd.account_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    stand("suspended").await;
    for uri in &writes {
        let refused = app.post(uri, &cyd.auth, json!({})).await;
        assert_eq!(
            refused.status,
            StatusCode::FORBIDDEN,
            "{uri}: {}",
            refused.body
        );
    }
    stand("active").await;
    for uri in &writes {
        app.post(uri, &cyd.auth, json!({})).await.assert_ok();
    }

    let pin = format!("/api/v1/activities/{own}/pin");
    let refused = app.post(&pin, &cyd.auth, json!({})).await;
    assert_eq!(
        refused.status,
        StatusCode::FORBIDDEN,
        "{pin}: {}",
        refused.body
    );
    app.post(&pin, &staff.auth, json!({})).await.assert_ok();
}

/// An owner runs neither their group nor their conversation while suspended,
/// isn't offered to, and may again after; what is theirs alone they may
/// still take away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_suspended_owner_runs_nothing(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (cyd, dee) = (app.member("cyd").await, app.member("dee").await);
    let named = json!({ "display_name": "Readers" });
    let group = id(&make(&app, "/api/v1/groups", &ana, named).await);
    for who in [&bob, &cyd, &dee] {
        let joined = format!("/api/v1/groups/{group}/membership");
        app.post(&joined, &who.auth, json!({})).await.assert_ok();
    }
    let with =
        json!({ "title": "Tea", "text": "Hi", "member_ids": [bob.profile_id, cyd.profile_id] });
    let talk = id(&make(&app, "/api/v1/conversations", &ana, with).await);
    let messages = format!("/api/v1/conversations/{talk}/messages");
    let theirs = id(&make(&app, &messages, &bob, json!({ "text": "Bob's" })).await);
    let own = id(&make(&app, &messages, &ana, json!({ "text": "Ana's" })).await);
    let picture = upload(&app, &ana).await;

    let (group, talk) = (format!("/groups/{group}"), format!("/conversations/{talk}"));
    let (theirs, own) = (format!("/messages/{theirs}"), format!("/messages/{own}"));
    let tab = json!({ "name": "Posts", "kind": "posts.list" });
    let bobs = format!("{group}/members/{}", bob.profile_id);
    let writes = [
        (Method::PATCH, group.clone(), json!({ "about": "Words" })),
        (
            Method::PUT,
            group.replace("groups", "profiles") + "/avatar",
            json!({ "media_id": picture }),
        ),
        (
            Method::POST,
            group.replace("groups", "profiles") + "/tabs",
            tab,
        ),
        (
            Method::PUT,
            format!("{bobs}/role"),
            json!({ "role": "moderator" }),
        ),
        (Method::POST, format!("{bobs}/ban"), json!({})),
        (
            Method::DELETE,
            format!("{group}/members/{}", cyd.profile_id),
            Value::Null,
        ),
        (Method::PATCH, talk.clone(), json!({ "title": "Words" })),
        (
            Method::POST,
            format!("{talk}/members"),
            json!({ "profile_ids": [dee.profile_id] }),
        ),
        (
            Method::DELETE,
            format!("{talk}/members/{}", cyd.profile_id),
            Value::Null,
        ),
        (Method::PATCH, own.clone(), json!({ "text": "Other words" })),
        (Method::DELETE, theirs.clone(), Value::Null),
    ];
    let call = async |method: &Method, uri: &str, body: &Value| {
        let body = (!body.is_null()).then(|| body.clone());
        app.call(method.clone(), &format!("/api/v1{uri}"), &ana.auth, body)
            .await
    };
    let stand = async |status: &'static str| {
        sqlx::query("UPDATE accounts SET status = $2::text::account_status WHERE id = $1")
            .bind(ana.account_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    let offered = async || {
        let group = call(&Method::GET, &group, &Value::Null).await.body["viewer"].clone();
        let theirs = call(&Method::GET, &theirs, &Value::Null).await.body["viewer"].clone();
        let own = call(&Method::GET, &own, &Value::Null).await.body["viewer"].clone();
        [
            group["can_edit"] == true,
            group["can_moderate"] == true,
            group["can_delete"] == true,
            theirs["can_delete"] == true,
            own["can_edit"] == true,
        ]
    };
    let give = format!("{group}/transfer");
    let to_dee = json!({ "profile_id": dee.profile_id });
    let asked = format!("{group}/members?status=banned");

    assert_eq!(offered().await, [true; 5]);
    stand("suspended").await;
    for (method, uri, body) in &writes {
        let refused = call(method, uri, body).await;
        assert_eq!(
            refused.code(),
            Some("account_suspended"),
            "{method} {uri}: {}",
            refused.body
        );
    }
    // The group stays theirs to give away or delete: their profile can't be
    // deleted before.
    assert_eq!(offered().await, [false, false, true, false, false]);
    let refused = call(&Method::GET, &asked, &Value::Null).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.body);
    let gone = call(&Method::DELETE, &own, &Value::Null).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT, "{}", gone.body);

    stand("active").await;
    call(&Method::GET, &asked, &Value::Null).await.assert_ok();
    // The message Ana took back is gone.
    for (method, uri, body) in writes.iter().filter(|(_, uri, _)| uri != &own) {
        let done = call(method, uri, body).await;
        assert!(done.status.is_success(), "{method} {uri}: {}", done.body);
    }

    stand("suspended").await;
    let given = call(&Method::POST, &give, &to_dee).await;
    assert!(given.status.is_success(), "{}", given.body);
    let last = id(&make(
        &app,
        "/api/v1/groups",
        &dee,
        json!({ "display_name": "Last" }),
    )
    .await);
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(dee.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let deleted = app
        .call(
            Method::DELETE,
            &format!("/api/v1/groups/{last}"),
            &dee.auth,
            None,
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
}

/// Opening a group's talk for the first time brings everyone in, as
/// starting a conversation does; one that is there may be opened.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_suspended_member_starts_no_talk(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let named = json!({ "display_name": "Readers" });
    let group = id(&make(&app, "/api/v1/groups", &ana, named).await);
    let joined = format!("/api/v1/groups/{group}/membership");
    app.post(&joined, &bob.auth, json!({})).await.assert_ok();
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let talk = format!("/api/v1/groups/{group}/conversation");
    let open = async |who: &Member| app.call(Method::PUT, &talk, &who.auth, None).await;

    let refused = open(&ana).await;
    assert_eq!(
        refused.code(),
        Some("account_suspended"),
        "{}",
        refused.body
    );
    assert_eq!(open(&bob).await.status, StatusCode::CREATED);
    assert_eq!(open(&ana).await.status, StatusCode::OK);
}

/// What a site grants someone waiting for approval holds in a group too:
/// a member invites into an open one, and staff act as staff.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn grants_to_a_limited_role_hold_in_a_group(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let (cyd, dee) = (app.member("cyd").await, app.member("dee").await);
    let named = json!({ "display_name": "Readers" });
    let group = id(&make(&app, "/api/v1/groups", &ana, named).await);
    for who in [&bob, &dee] {
        let joined = format!("/api/v1/groups/{group}/membership");
        app.post(&joined, &who.auth, json!({})).await.assert_ok();
    }
    let role = format!("/api/v1/groups/{group}/members/{}/role", bob.profile_id);
    let admin = json!({ "role": "admin" });
    let set = app.call(Method::PUT, &role, &ana.auth, Some(admin)).await;
    assert!(set.status.is_success(), "{}", set.body);
    let grant = async |permission: &str| {
        sqlx::query(
            "INSERT INTO role_permissions (role, permission, allowed) VALUES ('pending', $1, true)",
        )
        .bind(permission)
        .execute(&pool)
        .await
        .unwrap();
        app.sync().await;
    };
    sqlx::query("UPDATE profiles SET status = 'pending' WHERE id = $1")
        .bind(bob.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    grant("groups.invite").await;

    let one = format!("/api/v1/groups/{group}");
    let viewer = app.get(&one, &bob.auth).await.body["viewer"].clone();
    assert_eq!(viewer["can_invite"], true, "{viewer}");
    assert_eq!(viewer["can_edit"], false, "{viewer}");
    let invite = json!({ "profile_id": cyd.profile_id });
    let invited = app
        .post(&format!("{one}/invitations"), &bob.auth, invite)
        .await;
    assert_eq!(invited.status, StatusCode::NO_CONTENT, "{}", invited.body);
    let about = json!({ "about": "Words" });
    let edit = async || {
        app.call(Method::PATCH, &one, &bob.auth, Some(about.clone()))
            .await
    };
    let refused = edit().await;
    assert_eq!(refused.code(), Some("profile_pending"), "{}", refused.body);

    grant("groups.manage_any").await;
    edit().await.assert_ok();
    let out = format!("{one}/members/{}", dee.profile_id);
    let removed = app.call(Method::DELETE, &out, &bob.auth, None).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.body);
    let banned = format!("{one}/members?status=banned");
    app.get(&banned, &bob.auth).await.assert_ok();
    let staff: Vec<String> = sqlx::query_scalar(
        "SELECT action FROM admin_audit WHERE action LIKE 'group.%' ORDER BY action",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    let acted = ["group.edit", "group.members_read", "group.remove"];
    assert_eq!(
        staff, acted,
        "their own role is out of use: they act as staff"
    );
}

/// Someone suspended shows nothing new of themselves: not in their profile,
/// a group or an event, nor by typing. They may still clear what is there,
/// choose who sees it, and take back or leave what they are in. Acting as
/// another of their profiles doesn't change the suspended one; staff do.
/// Someone waiting for approval completes their profile as before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_suspended_shows_nothing_new_and_may_still_leave(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let staff = app.member("sam").await;
    app.grant(&staff, "admin").await;
    let other = another_profile(&app, &ana).await;
    let named = |name: &str| json!({ "display_name": name });
    let group = id(&make(&app, "/api/v1/groups", &bob, named("Readers")).await);
    let secret = json!({ "display_name": "Hidden", "visibility": "secret" });
    let secret = id(&make(&app, "/api/v1/groups", &bob, secret).await);
    let event = json!({ "title": "Walk", "body_html": "<p>Hi</p>", "starts_at": "2030-05-01T10:00:00Z", "timezone": "UTC" });
    let event = id(&make(&app, "/api/v1/events", &bob, event).await);
    let talk = json!({ "member_ids": [ana.profile_id], "text": "Hi" });
    let talk = id(&make(&app, "/api/v1/conversations", &bob, talk).await);

    let profile = format!("/api/v1/profiles/{}", ana.profile_id);
    let (avatar, tabs) = (format!("{profile}/avatar"), format!("{profile}/tabs"));
    let membership = |group: &str| format!("/api/v1/groups/{group}/membership");
    let rsvp = format!("/api/v1/events/{event}/rsvp");
    let typing = format!("/api/v1/conversations/{talk}/typing");
    let going = json!({ "status": "going" });
    let tab = json!({ "name": "Writing", "kind": "posts.list" });
    let (first, second) = (upload(&app, &ana).await, upload(&app, &ana).await);

    // As they stood before.
    let about = json!({ "about": "Reads", "handle": "ana_reads" });
    app.patch(&profile, &ana.auth, about).await.assert_ok();
    let picture = json!({ "media_id": first });
    app.put(&avatar, &ana.auth, picture).await.assert_ok();
    let added = format!("{tabs}/{}", id(&make(&app, &tabs, &ana, tab.clone()).await));
    app.post(&membership(&group), &ana.auth, json!({}))
        .await
        .assert_ok();
    app.put(&rsvp, &ana.auth, going.clone()).await.assert_ok();

    let stand = async |table: &str, status: &'static str| {
        let (sql, of) = match table {
            "accounts" => (
                "UPDATE accounts SET status = $2::text::account_status WHERE id = $1",
                ana.account_id,
            ),
            _ => (
                "UPDATE profiles SET status = $2::text::profile_status WHERE id = $1",
                ana.profile_id,
            ),
        };
        sqlx::query(sql)
            .bind(of.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    let act_as = async |profile: String| {
        let body = json!({ "profile_id": profile });
        app.put("/api/v1/me/active-profile", &ana.auth, body)
            .await
            .assert_ok();
    };
    let of_the_profile = [
        (Method::PATCH, &profile, json!({ "about": "Writes" })),
        (Method::PATCH, &profile, named("Someone else")),
        (Method::PATCH, &profile, json!({ "handle": "ana_writes" })),
        (Method::PUT, &avatar, json!({ "media_id": second })),
        (Method::POST, &tabs, tab.clone()),
        (Method::PATCH, &added, json!({ "name": "Mine" })),
    ];
    let of_who_acts = [
        (Method::POST, membership(&group), json!({})),
        // Said as for any other: not whether there is such a group.
        (Method::POST, membership(&secret), json!({})),
        (Method::POST, membership("1"), json!({})),
        (Method::PUT, rsvp.clone(), json!({ "status": "maybe" })),
        (Method::POST, typing.clone(), json!({})),
    ];
    let refused = async |method: &Method, uri: &str, body: &Value| {
        let reply = app
            .call(method.clone(), uri, &ana.auth, Some(body.clone()))
            .await;
        let code = Some("account_suspended");
        assert_eq!(reply.code(), code, "{method} {uri}: {}", reply.body);
    };
    for (table, as_other) in [("accounts", false), ("profiles", false), ("profiles", true)] {
        stand(table, "suspended").await;
        if as_other {
            act_as(other.clone()).await;
        }
        for (method, uri, body) in &of_the_profile {
            refused(method, uri, body).await;
        }
        if !as_other {
            for (method, uri, body) in &of_who_acts {
                refused(method, uri, body).await;
            }
        }
        stand(table, "active").await;
        act_as(ana.profile_id.to_string()).await;
    }

    // Out of a group's talk, they don't get back in it; in it, they open it.
    let group_talk = format!("/api/v1/groups/{group}/conversation");
    let opened = app.put(&group_talk, &bob.auth, json!({})).await;
    opened.assert_status(StatusCode::CREATED);
    let in_it = format!(
        "/api/v1/conversations/{}/members/{}",
        opened.body["id"].as_str().unwrap(),
        ana.profile_id
    );
    stand("accounts", "suspended").await;
    app.put(&group_talk, &ana.auth, json!({})).await.assert_ok();
    app.delete(&in_it, &ana.auth)
        .await
        .assert_status(StatusCode::NO_CONTENT);
    refused(&Method::PUT, &group_talk, &json!({})).await;
    stand("accounts", "active").await;

    // Staff put right what a suspended profile says.
    stand("profiles", "suspended").await;
    app.patch(&profile, &staff.auth, named("Ana R."))
        .await
        .assert_ok();

    // They see their own page to do it, and nobody else's.
    let theirs = format!("/api/v1/profiles/{}", bob.profile_id);
    let ties = ["/connections", "/followers", "/following", "/friends"];
    for path in ["", "/info"].into_iter().chain(ties) {
        app.get(&format!("{profile}{path}"), &ana.auth)
            .await
            .assert_ok();
    }
    for path in ["", "/info"] {
        let another = app.get(&format!("{theirs}{path}"), &ana.auth).await;
        assert_eq!(another.code(), Some("account_suspended"));
    }
    // Nobody else learns whom a suspended profile is tied to.
    for path in ties {
        let uri = format!("{profile}{path}");
        assert_eq!(
            app.get(&uri, &bob.auth).await.code(),
            Some("not_found"),
            "{uri}"
        );
    }
    // A field left as it is isn't new: only the text is cleared.
    let cleared =
        json!({ "display_name": "Ana R.", "about": "", "handle": null, "visible_to": "private" });
    let now = app.patch(&profile, &ana.auth, cleared).await;
    now.assert_ok();
    assert_eq!(
        (&now.body["about"], &now.body["handle"]),
        (&json!(""), &Value::Null)
    );
    let now = app.delete(&avatar, &ana.auth).await;
    now.assert_ok();
    assert_eq!(now.body["avatar"], Value::Null);
    for uri in [&added, &membership(&group), &rsvp] {
        app.delete(uri, &ana.auth)
            .await
            .assert_status(StatusCode::NO_CONTENT);
    }

    // Waiting for approval, they complete their profile, join and answer.
    stand("profiles", "pending").await;
    for (method, uri, body) in &of_the_profile[..4] {
        let reply = app
            .call(method.clone(), uri, &ana.auth, Some(body.clone()))
            .await;
        reply.assert_ok();
    }
    app.post(&membership(&group), &ana.auth, json!({}))
        .await
        .assert_ok();
    app.put(&rsvp, &ana.auth, going).await.assert_ok();
    app.post(&typing, &ana.auth, json!({}))
        .await
        .assert_status(StatusCode::NO_CONTENT);
}

/// Lists offer someone suspended what takes a tie back, and not what makes
/// one: the routes behind those refuse them.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn rows_offer_someone_suspended_only_the_way_out(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let (ana, bob, cyd) = (
        app.member("ana").await,
        app.member("bob").await,
        app.member("cyd").await,
    );
    let mut events = Vec::new();
    for title in ["Walk", "Swim"] {
        let event = json!({ "title": title, "body_html": "<p>Hi</p>", "starts_at": "2030-05-01T10:00:00Z", "timezone": "UTC" });
        events.push(id(&make(&app, "/api/v1/events", &bob, event).await));
    }
    let group = json!({ "display_name": "Asked", "join_policy": "approval" });
    let asked = id(&make(&app, "/api/v1/groups", &bob, group).await);
    let open = id(&make(
        &app,
        "/api/v1/groups",
        &bob,
        json!({ "display_name": "Open" }),
    )
    .await);
    let joined = format!("/api/v1/groups/{open}/membership");
    app.post(&joined, &cyd.auth, json!({})).await.assert_ok();
    let going = json!({ "status": "going" });
    app.put(
        &format!("/api/v1/events/{}/rsvp", events[0]),
        &ana.auth,
        going,
    )
    .await
    .assert_ok();
    app.post(
        &format!("/api/v1/groups/{asked}/membership"),
        &ana.auth,
        json!({}),
    )
    .await
    .assert_ok();
    app.post(
        &format!("/api/v1/profiles/{}/follow", bob.profile_id),
        &ana.auth,
        json!({}),
    )
    .await
    .assert_status(StatusCode::NO_CONTENT);

    let states = async |list: &str, row: &str, action: &str| -> Option<String> {
        let page = app.get(list, &ana.auth).await.body;
        let rows = page["items"].as_array();
        let row = rows
            .unwrap_or_else(|| panic!("{list}: {page}"))
            .iter()
            .find(|r| r["id"] == row || r["profile"]["id"] == row)
            .unwrap_or_else(|| panic!("{list}: no {row} in {page}"));
        let mut actions = row["actions"].as_array().into_iter().flatten();
        let found = actions.find(|a| a["action"] == action)?;
        Some(found["state"].as_str().unwrap().to_owned())
    };
    let (bob, cyd) = (bob.profile_id.to_string(), cyd.profile_id.to_string());
    let (groups, list) = ("/api/v1/groups", "/api/v1/events");
    // Someone suspended sees no people list, but a group's members still.
    let people = &*format!("/api/v1/groups/{open}/members");
    // The list, the row, the action, and its state in good standing and
    // while suspended.
    let rows = [
        (
            list,
            &events[0],
            "events.rsvp",
            "attending",
            Some("attending"),
        ),
        (list, &events[1], "events.rsvp", "attend", None),
        (
            groups,
            &asked,
            "groups.join",
            "requested",
            Some("requested"),
        ),
        (groups, &open, "groups.join", "join", None),
        (people, &bob, "graph.follow", "following", Some("following")),
        (people, &cyd, "graph.follow", "follow", None),
    ];
    for (list, row, action, before, _) in rows {
        assert_eq!(states(list, row, action).await.as_deref(), Some(before));
    }
    // Waiting for approval they are offered the same: what is refused then
    // says what it waits for.
    let approve = async |status: &str| {
        sqlx::query("UPDATE profiles SET status = $2::text::profile_status WHERE id = $1")
            .bind(ana.profile_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    approve("pending").await;
    for (list, row, action, before, _) in rows {
        let now = states(list, row, action).await;
        assert_eq!(now.as_deref(), Some(before), "{action} on {row}");
    }
    approve("active").await;
    sqlx::query("UPDATE accounts SET status = 'suspended' WHERE id = $1")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    for (list, row, action, _, after) in rows {
        let now = states(list, row, action).await;
        assert_eq!(now.as_deref(), after, "{action} on {row}");
    }
}

/// A profile's own fields are cleared while it is suspended, however a
/// client says so, and given nothing new.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_suspended_clears_the_fields_of_their_profile(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    sqlx::query(
        "INSERT INTO field_defs (id, form, name, type, list_key, displays, position, module) VALUES
             (100, 'person', 'motto', 'text', NULL, '{edit,info}', 10, 'custom'),
             (101, 'person', 'story', 'rich_text', NULL, '{edit,info}', 11, 'custom'),
             (102, 'person', 'visited', 'checkboxes', 'Country', '{edit,info}', 12, 'custom')",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let ana = app.member("ana").await;
    let profile = format!("/api/v1/profiles/{}", ana.profile_id);
    let send = async |motto: Value, story: Value, visited: Value| {
        let body = json!({ "fields": [
            { "field": "motto", "value": motto },
            { "field": "story", "value": story },
            { "field": "visited", "value": visited },
        ] });
        app.patch(&profile, &ana.auth, body).await
    };
    let stand = async |status: &str| {
        sqlx::query("UPDATE accounts SET status = $2::text::account_status WHERE id = $1")
            .bind(ana.account_id.get())
            .bind(status)
            .execute(&pool)
            .await
            .unwrap();
        app.sync().await;
    };
    let motto = |text: &str| json!({ "type": "text", "value": text });
    let story = |html: &str| json!({ "type": "rich_text", "value_html": html });
    let visited = |all: &[&str]| json!({ "type": "checkboxes", "values": all });
    let kept = async || {
        let info = app.get(&format!("{profile}/info"), &ana.auth).await;
        info.assert_ok();
        let fields = info.body["fields"].as_array().unwrap();
        let ours = ["motto", "story", "visited"];
        let held = |f: &&Value| ours.contains(&f["name"].as_str().unwrap());
        fields.iter().filter(held).count()
    };
    let shows_text = story("<p><br></p><<p>br>");
    let full = (motto("Onwards"), story("<p>Born</p>"), visited(&["PT"]));
    let blank = [
        (Value::Null, Value::Null, Value::Null),
        (motto("  "), story(""), visited(&[])),
        (motto(""), story("<p><br></p> <p>&nbsp;</p>"), visited(&[])),
    ];
    for (motto, story, visited) in blank {
        send(full.0.clone(), full.1.clone(), full.2.clone())
            .await
            .assert_ok();
        assert_eq!(kept().await, 3);
        stand("suspended").await;
        for new in [
            (full.0.clone(), Value::Null, Value::Null),
            (Value::Null, shows_text.clone(), Value::Null),
            (Value::Null, Value::Null, full.2.clone()),
        ] {
            let refused = send(new.0, new.1, new.2).await;
            assert_eq!(refused.code(), Some("account_suspended"));
        }
        send(motto, story, visited).await.assert_ok();
        assert_eq!(kept().await, 0);
        stand("active").await;
    }
}
