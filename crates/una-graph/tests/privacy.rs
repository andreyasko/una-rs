//! Profile privacy where the graph decides it: who a profile's `visible_to`
//! reaches (its page, its lists of connections, its counts) and who its
//! `contactable_by` takes a conversation from, for every kind of viewer.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

const AUDIENCES: [&str; 5] = ["public", "members", "followers", "friends", "private"];
const ABOUT: &str = "Sails on weekends.";

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(pool, vec![Arc::new(una_graph::GraphModule)]).await
}

/// Ana and everyone who may look at her.
struct Cast {
    ana: Member,
    /// Signed in, with no tie to ana.
    member: Member,
    follower: Member,
    friend: Member,
    /// Ana blocked them.
    blocked: Member,
    /// They blocked ana.
    blocker: Member,
    /// A moderator holding `identity.profiles.view_restricted`, with an
    /// elevation of it open: past every audience and block, each read
    /// recorded.
    staff: Member,
}

impl Cast {
    /// Every viewer by name, the guest and ana herself included.
    fn viewers(&self) -> [(&'static str, Auth); 8] {
        [
            ("guest", Auth::None),
            ("member", self.member.auth.clone()),
            ("follower", self.follower.auth.clone()),
            ("friend", self.friend.auth.clone()),
            ("blocked", self.blocked.auth.clone()),
            ("blocker", self.blocker.auth.clone()),
            ("owner", self.ana.auth.clone()),
            ("staff", self.staff.auth.clone()),
        ]
    }
}

/// Whom an audience reaches, of [`Cast::viewers`]. A block either way
/// leaves a viewer out of every audience, the public one too: either one
/// sees her profile restricted.
fn reached(audience: &str) -> &'static [&'static str] {
    match audience {
        "public" => &["guest", "member", "follower", "friend", "owner", "staff"],
        "members" => &["member", "follower", "friend", "owner", "staff"],
        "followers" => &["follower", "friend", "owner", "staff"],
        "friends" => &["friend", "owner", "staff"],
        "private" => &["owner", "staff"],
        other => panic!("{other}"),
    }
}

const RESTRICTED: &str = "identity.profiles.view_restricted";

/// Gives moderators the sensitive permission and opens it on `who`'s
/// session, with a reason.
async fn elevate(app: &TestApp, who: &Member) {
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(
            app.state().db(),
            "moderator",
            RESTRICTED,
            Some(una_acl::Grant {
                allowed: true,
                quota: None,
            }),
        )
        .await
        .unwrap();
    app.confirm(who).await;
    let opened = app
        .post(
            "/api/v1/me/elevations",
            &who.auth,
            json!({ "permission": RESTRICTED, "reason": "Report 77 names this profile" }),
        )
        .await;
    assert_eq!(opened.status, StatusCode::CREATED, "{}", opened.body);
}

async fn post_ok(app: &TestApp, uri: &str, who: &Member) {
    let reply = app.post(uri, &who.auth, json!({})).await;
    assert!(reply.status.is_success(), "{uri}: {}", reply.body);
}

async fn cast(app: &TestApp) -> Cast {
    let cast = Cast {
        ana: app.member("ana").await,
        member: app.member("member").await,
        follower: app.member("follower").await,
        friend: app.member("friend").await,
        blocked: app.member("blocked").await,
        blocker: app.member("blocker").await,
        staff: app.member("staff").await,
    };
    app.grant(&cast.staff, "moderator").await;
    elevate(app, &cast.staff).await;
    let ana = cast.ana.profile_id;
    post_ok(
        app,
        &format!("/api/v1/profiles/{ana}/follow"),
        &cast.follower,
    )
    .await;
    post_ok(app, &format!("/api/v1/profiles/{ana}/friend"), &cast.friend).await;
    post_ok(
        app,
        &format!("/api/v1/profiles/{}/friend", cast.friend.profile_id),
        &cast.ana,
    )
    .await;
    post_ok(
        app,
        &format!("/api/v1/profiles/{}/block", cast.blocked.profile_id),
        &cast.ana,
    )
    .await;
    post_ok(app, &format!("/api/v1/profiles/{ana}/block"), &cast.blocker).await;
    let about = app
        .patch(
            &format!("/api/v1/profiles/{ana}"),
            &cast.ana.auth,
            json!({ "about": ABOUT }),
        )
        .await;
    assert_eq!(about.status, StatusCode::OK, "{}", about.body);
    cast
}

async fn set(app: &TestApp, who: &Member, changes: Value) {
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", who.profile_id),
            &who.auth,
            changes,
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
}

/// The profile read: in full for those `visible_to` reaches, and by name
/// and picture alone, marked `restricted`, for everyone else, by id and by
/// handle alike.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_is_read_in_full_only_by_its_audience(pool: PgPool) {
    let app = app(&pool).await;
    let cast = cast(&app).await;
    let by_id = format!("/api/v1/profiles/{}", cast.ana.profile_id);
    for audience in AUDIENCES {
        set(&app, &cast.ana, json!({ "visible_to": audience })).await;
        for (who, auth) in cast.viewers() {
            let allowed = reached(audience).contains(&who);
            for uri in [by_id.as_str(), "/api/v1/profiles/by-handle/ana"] {
                let reply = app.get(uri, &auth).await;
                let at = format!("{audience} profile, {who}, {uri}");
                assert_eq!(reply.status, StatusCode::OK, "{at}: {}", reply.body);
                let profile = &reply.body;
                assert_eq!(profile["visible_to"], audience, "{at}");
                assert_eq!(profile["restricted"], !allowed, "{at}");
                assert_eq!(profile["about"], if allowed { ABOUT } else { "" }, "{at}");
                // What a private profile still shows.
                assert_eq!(profile["display_name"], "ana", "{at}");
                assert_eq!(profile["handle"], "ana", "{at}");
                // Who may contact it is the edit form's alone.
                assert!(profile.get("contactable_by").is_none(), "{at}");
            }
        }
    }
}

/// Followers, following and friends are listed only to the profile's
/// audience; everyone else is refused, never asked to sign in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn connections_are_listed_only_to_the_audience(pool: PgPool) {
    let app = app(&pool).await;
    let cast = cast(&app).await;
    let ana = cast.ana.profile_id;
    for audience in AUDIENCES {
        set(&app, &cast.ana, json!({ "visible_to": audience })).await;
        for (who, auth) in cast.viewers() {
            let allowed = reached(audience).contains(&who);
            for (list, expected) in [("followers", 2), ("following", 1), ("friends", 1)] {
                let reply = app
                    .get(&format!("/api/v1/profiles/{ana}/{list}"), &auth)
                    .await;
                let at = format!("{audience} profile, {who}, {list}");
                if allowed {
                    assert_eq!(reply.status, StatusCode::OK, "{at}: {}", reply.body);
                    assert_eq!(
                        reply.body["items"].as_array().unwrap().len(),
                        expected,
                        "{at}"
                    );
                } else {
                    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{at}: {}", reply.body);
                    assert_eq!(reply.code(), Some("profile_restricted"), "{at}");
                }
            }
        }
    }
}

/// The counts are zero for a viewer who may not list them, while the
/// viewer's own ties to the profile stay as they are.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn counts_are_withheld_and_the_viewers_ties_are_not(pool: PgPool) {
    let app = app(&pool).await;
    let cast = cast(&app).await;
    let uri = format!("/api/v1/profiles/{}/connections", cast.ana.profile_id);
    for audience in AUDIENCES {
        set(&app, &cast.ana, json!({ "visible_to": audience })).await;
        for (who, auth) in cast.viewers() {
            let allowed = reached(audience).contains(&who);
            let reply = app.get(&uri, &auth).await;
            let at = format!("{audience} profile, {who}");
            assert_eq!(reply.status, StatusCode::OK, "{at}: {}", reply.body);
            let counts = (
                reply.body["followers"].as_i64().unwrap(),
                reply.body["following"].as_i64().unwrap(),
                reply.body["friends"].as_i64().unwrap(),
            );
            assert_eq!(counts, if allowed { (2, 1, 1) } else { (0, 0, 0) }, "{at}");
            let ties = &reply.body["viewer"];
            match who {
                "guest" | "owner" => assert!(ties.is_null(), "{at}"),
                _ => {
                    assert_eq!(
                        ties["following"],
                        matches!(who, "follower" | "friend"),
                        "{at}"
                    );
                    assert_eq!(ties["friends"], who == "friend", "{at}");
                    assert_eq!(ties["blocking"], who == "blocker", "{at}");
                    // Being blocked isn't told.
                    assert!(ties.get("blocked_by").is_none(), "{at}");
                }
            }
        }
    }
}

/// `can_contact` follows `contactable_by`, whatever `visible_to` says:
/// never for a guest, for the profile itself or across a block; always for
/// staff.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn who_may_contact_follows_the_profiles_choice(pool: PgPool) {
    let app = app(&pool).await;
    let cast = cast(&app).await;
    let uri = format!("/api/v1/profiles/{}/connections", cast.ana.profile_id);
    // Not being able to see the profile doesn't matter.
    set(&app, &cast.ana, json!({ "visible_to": "private" })).await;
    for audience in AUDIENCES {
        set(&app, &cast.ana, json!({ "contactable_by": audience })).await;
        let takes: &[&str] = match audience {
            "public" | "members" => &["member", "follower", "friend", "staff"],
            "followers" => &["follower", "friend", "staff"],
            "friends" => &["friend", "staff"],
            _ => &["staff"],
        };
        for (who, auth) in cast.viewers() {
            let reply = app.get(&uri, &auth).await;
            assert_eq!(
                reply.body["can_contact"],
                takes.contains(&who),
                "contactable by {audience}, {who}: {}",
                reply.body
            );
        }
    }
}

/// Another profile of the same account is its owner's: seen in full and
/// open to contact whatever it is set to.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_accounts_other_profile_is_its_own(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let made = app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({
                "kind": "organization", "display_name": "Ana's Boats", "handle": "boats",
                "visible_to": "private", "contactable_by": "private",
            }),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    assert_eq!(made.body["visible_to"], "private");
    let org = made.body["id"].as_str().unwrap();

    let own = app.get(&format!("/api/v1/profiles/{org}"), &ana.auth).await;
    assert_eq!(own.body["restricted"], false, "{}", own.body);
    let own = app
        .get(&format!("/api/v1/profiles/{org}/connections"), &ana.auth)
        .await;
    assert_eq!(own.body["can_contact"], true, "{}", own.body);
    assert!(own.body["viewer"].is_object());

    let other = app.get(&format!("/api/v1/profiles/{org}"), &bob.auth).await;
    assert_eq!(other.body["restricted"], true, "{}", other.body);
    let other = app
        .get(&format!("/api/v1/profiles/{org}/connections"), &bob.auth)
        .await;
    assert_eq!(other.body["can_contact"], false, "{}", other.body);
}

/// Following and asking to be a friend stay open: that is how a viewer
/// comes to be in a profile's audience. Once they are, the profile opens.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_private_profile_can_still_be_followed_and_befriended(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    set(
        &app,
        &ana,
        json!({ "about": ABOUT, "visible_to": "friends", "contactable_by": "friends" }),
    )
    .await;
    let profile = format!("/api/v1/profiles/{}", ana.profile_id);
    let read = async |app: &TestApp| app.get(&profile, &bob.auth).await.body;
    assert_eq!(read(&app).await["restricted"], true);

    let follow = app
        .post(&format!("{profile}/follow"), &bob.auth, json!({}))
        .await;
    assert_eq!(follow.status, StatusCode::NO_CONTENT, "{}", follow.body);
    // A follower isn't a friend.
    assert_eq!(read(&app).await["restricted"], true);
    let asked = app
        .post(&format!("{profile}/friend"), &bob.auth, json!({}))
        .await;
    assert_eq!(asked.body["status"], "requested", "{}", asked.body);
    assert_eq!(read(&app).await["restricted"], true, "asking isn't being");

    let accepted = app
        .post(
            &format!("/api/v1/profiles/{}/friend", bob.profile_id),
            &ana.auth,
            json!({}),
        )
        .await;
    assert_eq!(accepted.body["status"], "friends", "{}", accepted.body);
    let opened = read(&app).await;
    assert_eq!(opened["restricted"], false, "{opened}");
    assert_eq!(opened["about"], ABOUT);
    let ties = app.get(&format!("{profile}/connections"), &bob.auth).await;
    assert_eq!(ties.body["can_contact"], true, "{}", ties.body);
    assert_eq!(ties.body["friends"], 1);

    // Ending the friendship closes it again.
    app.delete(&format!("{profile}/friend"), &bob.auth).await;
    assert_eq!(read(&app).await["restricted"], true);
    let lists = app.get(&format!("{profile}/friends"), &bob.auth).await;
    assert_eq!(lists.code(), Some("profile_restricted"), "{}", lists.body);
}

/// Where a profile is embedded it is the same copy for every viewer: one
/// that isn't public comes without `about` and `cover`, also to its
/// friends and to itself, and a change of `visible_to` reaches the copies
/// kept in memory.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn embedded_copies_follow_a_change_of_audience(pool: PgPool) {
    let app = app(&pool).await;
    let cast = cast(&app).await;
    // Ana in someone else's list: the first of those her follower follows.
    let uri = format!("/api/v1/profiles/{}/following", cast.follower.profile_id);
    let embedded = async |app: &TestApp, auth: Auth| {
        app.get(&uri, &auth).await.body["items"][0]["profile"].clone()
    };
    let before = embedded(&app, Auth::None).await;
    assert_eq!(before["handle"], "ana");
    assert_eq!(
        (
            &before["about"],
            &before["restricted"],
            &before["visible_to"]
        ),
        (&json!(ABOUT), &json!(false), &json!("public")),
    );

    set(&app, &cast.ana, json!({ "visible_to": "friends" })).await;
    for auth in [
        Auth::None,
        cast.member.auth.clone(),
        cast.friend.auth.clone(),
        cast.ana.auth.clone(),
        cast.staff.auth.clone(),
    ] {
        let after = embedded(&app, auth).await;
        assert_eq!(after["handle"], "ana");
        assert_eq!(after["display_name"], "ana");
        assert_eq!(
            (&after["about"], &after["restricted"], &after["visible_to"]),
            (&json!(""), &json!(true), &json!("friends")),
            "{after}"
        );
        assert!(after["cover"].is_null());
    }

    set(&app, &cast.ana, json!({ "visible_to": "public" })).await;
    let again = embedded(&app, Auth::None).await;
    assert_eq!(
        (&again["about"], &again["restricted"]),
        (&json!(ABOUT), &json!(false))
    );
}

/// A public profile costs no query more than before audiences were, and
/// one that isn't costs a signed-in stranger exactly one: their ties.
/// Guests and the owner never need them read, nor a viewer across a
/// block, which is read with the profile. Staff past the audience read
/// theirs too, to tell a read the audience wouldn't let through, and pay
/// for recording it (their elevation, and the row).
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn only_a_signed_in_viewer_of_a_closed_profile_pays_for_ties(pool: PgPool) {
    let app = app(&pool).await;
    let cast = cast(&app).await;
    let ana = cast.ana.profile_id;
    let routes = [
        format!("/api/v1/profiles/{ana}"),
        format!("/api/v1/profiles/{ana}/followers"),
        format!("/api/v1/profiles/{ana}/following"),
        format!("/api/v1/profiles/{ana}/friends"),
    ];
    let ties = |statements: &[(String, i64)]| -> i64 {
        statements
            .iter()
            .filter(|(sql, _)| {
                sql.contains("FROM friendships")
                    && sql.contains("FROM blocks")
                    && sql.contains("UNNEST")
            })
            .map(|(_, calls)| calls)
            .sum()
    };
    for uri in &routes {
        for (who, auth) in cast.viewers() {
            set(&app, &cast.ana, json!({ "visible_to": "public" })).await;
            app.get(uri, &auth).await;
            let (_, open) = app.statements(|| app.get(uri, &auth)).await;
            assert_eq!(ties(&open), 0, "public, {who}, {uri}: {open:#?}");
            let open: i64 = open.iter().map(|(_, calls)| calls).sum();

            set(&app, &cast.ana, json!({ "visible_to": "friends" })).await;
            app.get(uri, &auth).await;
            let (_, closed) = app.statements(|| app.get(uri, &auth)).await;
            // A block is read with the profile, and settles it.
            let asked = i64::from(!matches!(who, "guest" | "owner" | "blocked" | "blocker"));
            assert_eq!(ties(&closed), asked, "friends, {who}, {uri}: {closed:#?}");
            let recorded = if who == "staff" { 2 } else { 0 };
            // A refused viewer's list ends there, so it may cost less.
            let closed: i64 = closed.iter().map(|(_, calls)| calls).sum();
            assert!(
                closed <= open + asked + recorded,
                "{who}, {uri}: {closed} > {open} + {asked} + {recorded}"
            );
        }
    }
}

/// Editing any profile doesn't pass its audience (A5): a moderator sees a
/// friends-only profile restricted, and a block keeps them out, until
/// they open the sensitive `identity.profiles.view_restricted` with a
/// reason; each read past the audience is then recorded about its owner.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn staff_pass_a_profiles_audience_only_under_an_elevation_recorded(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, moe) = (app.member("ana").await, app.member("moe").await);
    app.grant(&moe, "moderator").await;
    set(
        &app,
        &ana,
        json!({ "visible_to": "friends", "about": ABOUT }),
    )
    .await;
    let by_id = format!("/api/v1/profiles/{}", ana.profile_id);
    let followers = format!("{by_id}/followers");
    let reads = || async {
        sqlx::query_as::<_, (i64, Option<i64>, Option<String>)>(
            "SELECT count(*), max(subject_account_id), max(details->>'reason') FROM admin_audit
             WHERE action = 'elevation.read'",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };

    let page = app.get(&by_id, &moe.auth).await;
    assert_eq!(page.body["restricted"], true, "{}", page.body);
    let listed = app.get(&followers, &moe.auth).await;
    assert_eq!(listed.code(), Some("profile_restricted"), "{}", listed.body);
    assert_eq!(reads().await.0, 0);

    elevate(&app, &moe).await;
    let page = app.get(&by_id, &moe.auth).await;
    assert_eq!(page.body["restricted"], false, "{}", page.body);
    assert_eq!(page.body["about"], ABOUT);
    let listed = app.get(&followers, &moe.auth).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.body);
    assert_eq!(
        reads().await,
        (
            2,
            Some(ana.account_id.get()),
            Some("Report 77 names this profile".to_owned())
        )
    );
    // A public profile is no read past an audience.
    set(&app, &ana, json!({ "visible_to": "public" })).await;
    assert_eq!(app.get(&by_id, &moe.auth).await.status, StatusCode::OK);
    assert_eq!(reads().await.0, 2);
}
