//! Pages for guests, rendered by una-rs (docs/web-public.md): every
//! module of the `una` binary, the small build in `tests/fixture/dist`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Cursor;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use futures::future::BoxFuture;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;
use una_core::Id;
use una_kernel::Job;
use una_testkit::{Auth, Member, TestApp};
use una_web::{Cdn, DrainPurges, EVERYTHING_AT, Purger, WebSettings};

const SHELL: &str = include_str!("fixture/dist/index.html");

/// `body` without the list of pages the app answers for members
/// (`una-web`), which every HTML answer carries after the app's element.
fn without_gate(body: &str) -> String {
    let open = "<script type=\"application/json\" id=\"una-web\">";
    match body.find(open) {
        Some(start) => {
            let end = body[start..].find("</script>").unwrap() + start + "</script>".len();
            format!("{}{}", &body[..start], &body[end..])
        }
        None => body.to_owned(),
    }
}

/// `body` without when its media links expire and their signatures: a page
/// drawn a second later signs the same pictures anew.
fn without_signatures(body: &str) -> String {
    let mut out = body.to_owned();
    for name in ["expires=", "signature="] {
        out = out
            .split(name)
            .enumerate()
            .map(|(i, part)| match i {
                0 => part,
                _ => part.trim_start_matches(|c: char| {
                    c.is_ascii_alphanumeric() || c == '-' || c == '_'
                }),
            })
            .collect::<Vec<_>>()
            .join(name);
    }
    out
}

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/dist")
}

async fn app(pool: &PgPool) -> TestApp {
    TestApp::with_modules(pool, una_server::standard_modules(), |config| {
        config
            .sections
            .insert("web".into(), json!({ "dir": fixture() }));
    })
    .await
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(|v| v.to_str().unwrap())
    }

    fn is_shell(&self) -> bool {
        self.body.contains("id=\"una-web\"") && without_gate(&self.body) == SHELL
    }

    /// The JSON in `<script type="application/json" id="{id}">`.
    fn data(&self, id: &str) -> Value {
        let open = format!("<script type=\"application/json\" id=\"{id}\">");
        let start = self
            .body
            .find(&open)
            .unwrap_or_else(|| panic!("no {id} in {}", self.body))
            + open.len();
        let end = self.body[start..].find("</script>").unwrap() + start;
        serde_json::from_str(&self.body[start..end]).unwrap()
    }
}

async fn send(app: &TestApp, uri: &str, headers: &[(&str, &str)]) -> Answer {
    app.sync().await;
    let mut request = Request::builder().method(Method::GET).uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = app
        .router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    Answer {
        status,
        headers,
        body: String::from_utf8(body.to_vec()).unwrap(),
    }
}

async fn guest(app: &TestApp, uri: &str) -> Answer {
    send(app, uri, &[]).await
}

/// A browser's session: registered on the web, so it has the cookies.
async fn browser(app: &TestApp, name: &str) -> String {
    let request = Request::post("/api/v1/auth/register")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({
                "email": format!("{name}@example.com"),
                "password": "a long passphrase",
                "display_name": name,
                "handle": name,
            })
            .to_string(),
        ))
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let account: Id = serde_json::from_value(body["account_id"].clone()).unwrap();
    una_identity::mark_email_verified(app.state().db(), account)
        .await
        .unwrap();
    headers
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_owned())
        .collect::<Vec<_>>()
        .join("; ")
}

async fn post(app: &TestApp, member: &Member, title: &str, audience: &str) -> Id {
    let reply = app
        .post(
            "/api/v1/posts",
            &member.auth,
            json!({ "title": title, "body_html": "<p>Hello <b>there</b></p>", "audience": audience }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    serde_json::from_value(reply.body["id"].clone()).unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_post_is_rendered_for_guests_the_same_for_everyone(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = post(&app, &ana, "A first <post>", "public").await;
    let reply = app
        .post(
            &format!("/api/v1/content/{id}/comments"),
            &ana.auth,
            json!({ "body": "Nice </script>" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    let page = guest(&app, &format!("/posts/{id}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert_eq!(
        page.header("cache-control"),
        Some("public, max-age=0, s-maxage=60, stale-while-revalidate=600")
    );
    assert_eq!(page.header("vary"), Some("accept-encoding"));
    assert!(page.header("set-cookie").is_none());
    assert_eq!(
        page.header("cache-tag"),
        Some(format!("content:{id},profile:{},site", ana.profile_id).as_str())
    );
    assert!(page.header("etag").unwrap().starts_with("W/\"p-"));
    // The frame's place, so nothing moves when the app's replaces it.
    assert!(
        page.body.contains(
            "<header class=\"bar\" data-width=\"contained\"><a class=\"brand\" href=\"/\">"
        ),
        "{}",
        page.body
    );
    assert!(page.header("content-security-policy").is_some());
    // The markup: the post, escaped, its sanitized body, the comment.
    assert!(
        page.body.contains("<h1>A first &lt;post&gt;</h1>"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("<div class=\"body prose\"><p>Hello <b>there</b></p></div>")
    );
    assert!(page.body.contains("Nice &lt;/script&gt;"));
    assert!(page.body.contains("href=\"/people/"));
    // The meta, for search engines and link previews.
    assert!(
        page.body
            .contains("<title>A first &lt;post&gt; · UNA</title>")
    );
    let canonical = format!(
        "<link rel=\"canonical\" href=\"{}/posts/{id}\">",
        app.state().config().http.public_url.trim_end_matches('/')
    );
    assert!(page.body.contains(&canonical), "{}", page.body);
    assert!(
        page.body
            .contains("<meta property=\"og:type\" content=\"article\">")
    );
    assert!(
        page.body
            .contains("<meta name=\"twitter:card\" content=\"summary\">")
    );
    // A page with no picture, on a site with no cover or icon of its own,
    // is previewed with the build's 512-pixel icon, small, as UNA's.
    let origin = app
        .state()
        .config()
        .http
        .public_url
        .trim_end_matches('/')
        .to_owned();
    for tag in [
        format!("<meta property=\"og:image\" content=\"{origin}/icons/512.png\">"),
        "<meta property=\"og:image:width\" content=\"512\">".to_owned(),
        "<meta property=\"og:image:height\" content=\"512\">".to_owned(),
    ] {
        assert!(page.body.contains(&tag), "{tag}: {}", page.body);
    }
    // The data the app starts from, which can't close its element.
    let data = page.data("una-page");
    assert_eq!(data["path"], format!("/posts/{id}"));
    // The branding the app would otherwise ask for.
    assert_eq!(data["branding"]["name"], "UNA");
    assert_eq!(
        data["page"]["cells"][0]["blocks"][0]["data"]["title"],
        "A first <post>"
    );
    // The build's scripts and styles are still there.
    assert!(page.body.contains("/assets/index-Ab12Cd34.js"));

    // A member gets the same bytes: nothing reads the cookie.
    let cookie = browser(&app, "bob").await;
    let theirs = send(&app, &format!("/posts/{id}"), &[("cookie", &cookie)]).await;
    assert_eq!(theirs.status, StatusCode::OK);
    assert_eq!(theirs.body, page.body);
    assert_eq!(theirs.header("etag"), page.header("etag"));
    let bearer = match &ana.auth {
        Auth::Bearer(token) => format!("Bearer {token}"),
        Auth::None => unreachable!(),
    };
    let author = send(&app, &format!("/posts/{id}"), &[("authorization", &bearer)]).await;
    assert_eq!(author.body, page.body);

    // Another spelling of the address names the same canonical one.
    for path in [format!("/posts/{id}/"), format!("/posts/0{id}")] {
        let variant = guest(&app, &path).await;
        assert!(!variant.is_shell(), "{path}");
        assert!(
            variant.body.contains(&canonical),
            "{path}: {}",
            variant.body
        );
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_guest_home_welcomes_to_the_site_and_describes_it(pool: PgPool) {
    let app = app(&pool).await;
    let page = guest(&app, "/").await;
    assert_eq!(page.status, StatusCode::OK);
    let description = "UNA is an online community where people share, discuss and stay in touch with others who care about the same things.";
    // UNA's home page title, not followed by the site's name again.
    for tag in [
        "<title>Welcome to UNA</title>".to_owned(),
        "<meta property=\"og:title\" content=\"Welcome to UNA\">".to_owned(),
        format!("<meta name=\"description\" content=\"{description}\">"),
        format!("<meta property=\"og:description\" content=\"{description}\">"),
        "<meta name=\"twitter:card\" content=\"summary\">".to_owned(),
    ] {
        assert!(page.body.contains(&tag), "{tag}: {}", page.body);
    }
    // The server sends no theme-color: the shell's, one per scheme, stay.
    assert!(
        !page.body.contains("name=\"theme-color\" content="),
        "{}",
        page.body
    );
}

/// A site's own title names its home, and its landing has the button and the
/// picture the site chose.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_sites_own_landing_has_its_title_its_button_and_its_picture(pool: PgPool) {
    let app = app(&pool).await;
    sqlx::query("UPDATE pages SET title = 'Boats for hire', title_key = NULL WHERE uri = '/home'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE page_blocks SET params = $1 WHERE kind = 'layout.intro'")
        .bind(json!({
            "title": "Boats", "slogan": "By the hour.", "illustration": true, "picture": "phone",
            "action": { "label": "Get <in> touch", "href": "https://example.com/?a=1&b=2" },
        }))
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let page = guest(&app, "/").await;
    assert_eq!(page.status, StatusCode::OK);
    for part in [
        "<title>Boats for hire · UNA</title>",
        "<div class=\"phone\">",
        "data-ui=\"landing-action\">Get &lt;in&gt; touch</a>",
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    assert!(!page.body.contains("Welcome to"));
}

/// Every guest page ends with the site's footer (UNA's `sys_footer`), as
/// the app draws it: the full one by default, the footer menu's links,
/// the copyright line with this year and the site's name, and the UNA
/// logo; none when guests' footer is off. A change to the menu purges
/// the site.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_page_ends_with_the_sites_footer(pool: PgPool) {
    use chrono::Datelike as _;
    let app = app(&pool).await;
    let page = guest(&app, "/about").await;
    assert_eq!(page.status, StatusCode::OK);
    let year = chrono::Utc::now().year();
    for part in [
        r#"</main><footer class="site-footer" data-style="full" data-ui="site-footer">"#.to_owned(),
        r#"<nav class="site-footer-links" aria-label="Site links"><a href="/about">About</a><a href="/terms">Terms</a><a href="/privacy">Privacy</a><a href="/contact">Contact</a></nav>"#.to_owned(),
        format!(r#"<small class="site-footer-copyright">© {year} UNA. All rights reserved.</small>"#),
        r#"<a class="site-footer-powered" href="https://unacms.com" target="_blank" rel="noopener noreferrer"><span class="site-footer-una" aria-hidden="true"></span>Powered by UNA</a>"#.to_owned(),
    ] {
        assert!(page.body.contains(&part), "{part}: {}", page.body);
    }
    assert_eq!(page.body.matches("<footer").count(), 1);

    let cdn = with_cdn(&app).await;
    sqlx::query(
        "DELETE FROM menu_items WHERE menu = 'footer' AND target @> '{\"type\": \"powered_by\"}'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(queued(&pool).await, ["site"]);
    assert_eq!(drained(&app, &cdn).await, [vec!["site".to_owned()]]);
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::NavigationSettings {
                guest_footer: una_layout::FooterStyle::None,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let page = guest(&app, "/about").await;
    assert!(!page.body.contains("<footer"), "{}", page.body);
}

/// A guest's first frame draws the top bar as the app will: its content in
/// a 1280 px column by default, the whole width once Studio says so.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_header_keeps_to_the_sites_column(pool: PgPool) {
    let app = app(&pool).await;
    let page = guest(&app, "/about").await;
    assert!(
        page.body
            .contains(r#"<header class="bar" data-width="contained">"#),
        "{}",
        page.body
    );
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::NavigationSettings {
                guest_header: una_layout::HeaderWidth::Full,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    app.sync().await;
    let page = guest(&app, "/about").await;
    assert!(
        page.body
            .contains(r#"<header class="bar" data-width="full">"#),
        "{}",
        page.body
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_page_tabs_are_the_apps_capsules_that_crossfade(pool: PgPool) {
    let app = app(&pool).await;
    let page = guest(&app, "/discussions").await;
    assert_eq!(page.status, StatusCode::OK);
    // The same tabs the app draws, so nothing changes when it takes over: capsules with no sliding mark, the chosen
    // one's fill crossfading in place as the sidebar's does.
    for part in [
        r#"data-vt-tabs="" data-vt-indicator="none" data-variant="capsule""#,
        r#"<div class="u-tabs" data-vt-indicator-host="" data-variant="capsule""#,
        r#"<a href="/discussions" class="u-tab" aria-current="page" data-ui="page-tab"><span>"#,
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guests_categories_say_how_much_they_hold(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    sqlx::query(
        "INSERT INTO post_categories (id, slug, name, position)
         VALUES (1, 'none', 'None', 1), (2, 'few', 'Few', 2), (3, 'many', 'Many', 3)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "WITH made AS (
             INSERT INTO content (id, kind, author_id, audience, state, published_at)
             SELECT 1000 + n, 'post', $1, 'public', 'published', now() FROM generate_series(1, 102) n
             RETURNING id
         ), posts AS (
             INSERT INTO posts (id, title, summary, body_html, body_text, category_id)
             SELECT id, 'T', '', '', '', CASE WHEN id <= 1002 THEN 2 ELSE 3 END FROM made
         )
         INSERT INTO content_stats (content_id) SELECT id FROM made ON CONFLICT DO NOTHING",
    )
    .bind(ana.profile_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let page = guest(&app, "/posts").await;
    assert_eq!(page.status, StatusCode::OK);
    for row in [
        // Every category at once is what the page shows, marked as the app marks it, so nothing lights up at the takeover.
        r#"<a class="u-menu-row categories-item" href="/posts" aria-current="page">"#,
        r#"<span class="u-menu-row-label" title="None">None</span></a>"#,
        r#"<span class="u-menu-row-label" title="Few">Few</span><span class="u-count">2</span></a>"#,
        r#"<span class="u-menu-row-label" title="Many">Many</span><span class="u-count">99+</span></a>"#,
    ] {
        assert!(page.body.contains(row), "{row} in {}", page.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_tag_answers_304_until_the_page_changes(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = post(&app, &ana, "Before", "public").await;
    let path = format!("/posts/{id}");
    let first = guest(&app, &path).await;
    let tag = first.header("etag").unwrap().to_owned();

    let held = send(&app, &path, &[("if-none-match", &tag)]).await;
    assert_eq!(held.status, StatusCode::NOT_MODIFIED);
    assert!(held.body.is_empty());
    assert_eq!(held.header("etag"), Some(tag.as_str()));
    assert_eq!(held.header("cache-tag"), first.header("cache-tag"));
    assert_eq!(held.header("cache-control"), first.header("cache-control"));
    // The same again: the tag doesn't change by itself.
    assert_eq!(guest(&app, &path).await.header("etag"), Some(tag.as_str()));

    let reply = app
        .patch(
            &path.replace("/posts", "/api/v1/posts"),
            &ana.auth,
            json!({ "title": "After" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let changed = send(&app, &path, &[("if-none-match", &tag)]).await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_ne!(changed.header("etag"), Some(tag.as_str()));
    assert!(changed.body.contains("<h1>After</h1>"));
    let tag = changed.header("etag").unwrap().to_owned();

    // The site's own words for a block's title change the page, and its
    // tag, though no document did.
    let key = changed.data("una-page")["page"]["cells"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|cell| cell["blocks"].as_array().unwrap())
        .find_map(|block| block["title_key"].as_str().map(str::to_owned))
        .expect("a block worded by its key");
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ('en', $1, 'Replies OVERRIDDEN', 'admin')",
    )
    .bind(&key)
    .execute(&pool)
    .await
    .unwrap();
    let worded = send(&app, &path, &[("if-none-match", &tag)]).await;
    assert_eq!(worded.status, StatusCode::OK, "{key}");
    assert!(worded.body.contains("Replies OVERRIDDEN"), "{key}");
    assert_ne!(worded.header("etag"), Some(tag.as_str()));
    // Asked at another spelling of its address, its data says so: another tag.
    let other = guest(&app, &format!("{path}/")).await;
    assert_ne!(other.header("etag"), worded.header("etag"));
}

/// `path` is an address with no page for whoever asks: the app's shell with
/// `404`, which nothing keeps and no search engine indexes.
fn assert_no_page(answer: &Answer, path: &str) {
    assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
    assert_eq!(answer.header("x-robots-tag"), Some("noindex"), "{path}");
    let kept = answer.header("cache-control").unwrap();
    assert!(kept.contains("no-store"), "{path}: {kept}");
    assert!(answer.header("etag").is_none(), "{path}");
    assert!(answer.header("cache-tag").is_none(), "{path}");
    let html = answer.header("content-type");
    assert_eq!(html, Some("text/html; charset=utf-8"), "{path}");
    assert!(answer.header("content-security-policy").is_some(), "{path}");
}

/// Makes `pages` as an admin does. Tests' admins have no second factor.
async fn make_pages(app: &TestApp, pages: &[Value]) {
    let studio = una_admin::StudioSettings {
        require_two_factor: false,
        ..Default::default()
    };
    app.state()
        .settings()
        .update(app.state().db(), studio)
        .await
        .unwrap();
    let boss = app.member("boss").await;
    app.grant(&boss, "admin").await;
    app.grant_studio(&boss, "owner").await;
    app.confirm(&boss).await;
    for page in pages {
        app.post("/api/v1/admin/layout/pages", &boss.auth, page.clone())
            .await
            .assert_status(StatusCode::CREATED);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_address_with_no_page_answers_404_with_the_shell(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let friends = post(&app, &ana, "Friends only", "friends").await;
    let deleted = post(&app, &ana, "Gone", "public").await;
    let gone = app
        .delete(&format!("/api/v1/posts/{deleted}"), &ana.auth)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    // Pages an admin made: one for everyone, one for members.
    let made = [("/team", json!(null)), ("/crew", json!(["member"]))].map(|(uri, roles)| {
        json!({
            "uri": uri, "title": "Ours", "layout": "single", "visible_to": roles,
            "blocks": [{ "cell": "main", "kind": "layout.text", "params": { "body_html": "<p>Hi</p>" } }],
        })
    });
    make_pages(&app, &made).await;
    let cookie = browser(&app, "bob").await;

    let nobodys = [
        "/nowhere".to_owned(),
        "/nowhere/".to_owned(),
        "/nowhere/at/all".to_owned(),
        "/nowhere?utm_source=x".to_owned(),
        // An old address of UNA's that leads nowhere, and any other query.
        "/page.php?i=nowhere".to_owned(),
        "/nowhere/at/all?page=2".to_owned(),
        "/people/nobody".to_owned(),
        "/people/1".to_owned(),
        "/people/1/photos".to_owned(),
        "/sign-in/nowhere".to_owned(),
        "/posts/1".to_owned(),
        "/posts/not-an-id".to_owned(),
        format!("/posts/{deleted}"),
        // The API answers it as one that never was, and so does its page.
        format!("/posts/{friends}"),
        // About what una-web draws no block of: its page's one block.
        "/agents/1".to_owned(),
    ];
    let tag = guest(&app, "/notifications").await;
    let tag = tag.header("etag").unwrap();
    for path in &nobodys {
        // Whatever the browser holds: a `304` would be the page it has.
        let answer = send(&app, path, &[("if-none-match", tag)]).await;
        assert_no_page(&answer, path);
        assert!(answer.is_shell(), "{path}: {}", answer.body);
        let answer = send(&app, path, &[("cookie", &cookie)]).await;
        assert_no_page(&answer, path);
        assert_eq!(
            answer.data("una-first")["me"]["account"]["email"],
            "bob@example.com"
        );
    }
    // A page for members is to a guest as one that isn't there.
    let theirs = guest(&app, "/crew").await;
    assert_no_page(&theirs, "/crew");
    assert_eq!(theirs.body, guest(&app, "/crewe").await.body);
    assert_no_page(&guest(&app, "/crew?x=1").await, "/crew?x=1");
    let made_up = "/nowhere/at/all?page=2";
    let (answer, asked) = app.statements(|| guest(&app, made_up)).await;
    assert_no_page(&answer, made_up);
    assert!(asked.is_empty(), "{asked:?}");
    // With a query the page is the app's to draw, and one there is stays.
    for path in ["/team?x=1", "/?x=1", "/people/1?x=1", "/profiles/1?x=1"] {
        assert_eq!(guest(&app, path).await.status, StatusCode::OK, "{path}");
    }
    let crew = send(&app, "/crew", &[("cookie", &cookie)]).await;
    assert_eq!(crew.status, StatusCode::OK);
    assert_eq!(guest(&app, "/team").await.status, StatusCode::OK);
}

/// A page is about what its address names: a group an admin put on every
/// person's page, before the person's own block, says neither that a person
/// who is there isn't nor that one who isn't is.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_page_is_about_what_its_address_names(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let club = json!({ "display_name": "Club" });
    let club = made(&app, &ana, "/api/v1/groups", club).await;
    let beside = |uri: &str, group: &str| {
        json!({
            "uri": uri, "title": "Ours", "layout": "sidebar_left",
            "blocks": [
                { "cell": "side", "kind": "groups.view", "params": { "id": group } },
                { "cell": "main", "kind": "identity.profile", "params": {} },
            ],
        })
    };
    let pages = [beside("/friends/{id}", &club), beside("/others/{id}", "1")];
    make_pages(&app, &pages).await;
    let cookie = browser(&app, "bob").await;
    for page in ["friends", "others"] {
        let there = format!("/{page}/{}", ana.profile_id);
        let answer = guest(&app, &there).await;
        assert_eq!(answer.status, StatusCode::OK, "{there}");
        assert!(!answer.is_shell(), "{there}: {}", answer.body);
        assert!(answer.body.contains("<title>ana "), "{}", answer.body);
        let answer = send(&app, &there, &[("cookie", &cookie)]).await;
        assert_eq!(answer.status, StatusCode::OK, "{there}");

        let nobody = format!("/{page}/1");
        assert_no_page(&guest(&app, &nobody).await, &nobody);
        let answer = send(&app, &nobody, &[("cookie", &cookie)]).await;
        assert_no_page(&answer, &nobody);
    }
}

/// Every address the app draws a page at answers `200`, also where the
/// layout has none: the list is the gate's, the app's own pages with it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_address_the_app_has_is_never_a_404(pool: PgPool) {
    let app = app(&pool).await;
    let cookie = browser(&app, "bob").await;
    for route in una_web::MEMBER_ROUTES {
        // One about an item there isn't is the item's `404`.
        if route.contains('{')
            && !["/messages/", "/payments/", "/join", "/edit", "/threads"]
                .iter()
                .any(|own| route.contains(own))
        {
            continue;
        }
        let path = route
            .replace("{id}", "1")
            .replace("{channel}", "2")
            .replace("{message}", "3");
        for headers in [&[][..], &[("cookie", cookie.as_str())]] {
            let answer = send(&app, &path, headers).await;
            assert_ne!(answer.status, StatusCode::NOT_FOUND, "{path}");
        }
    }
    for path in [
        "/sign-in",
        "/auth/callback/github",
        "/recover-account",
        "/studio",
        "/studio/anything",
    ] {
        for headers in [&[][..], &[("cookie", cookie.as_str())]] {
            let answer = send(&app, path, headers).await;
            assert_eq!(answer.status, StatusCode::OK, "{path}");
        }
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_guest_cant_see_answers_the_shell(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for path in [
        "/notifications".to_owned(),
        // The app's own pages, though the layout has a page at some of these paths.
        "/sign-up".to_owned(),
        "/forgot-password".to_owned(),
        "/reset-password".to_owned(),
        "/verify-email".to_owned(),
    ] {
        let page = guest(&app, &path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.is_shell(), "{path}: {}", page.body);
        assert_eq!(page.header("cache-control"), Some("no-cache"), "{path}");
        assert!(page.header("cache-tag").is_none(), "{path}");
    }
    // A query string other than a link's tracking: the shell, whose app asks.
    let id = post(&app, &ana, "Public", "public").await;
    assert!(
        guest(&app, &format!("/posts/{id}?cursor=x"))
            .await
            .is_shell()
    );
    assert!(
        !guest(&app, &format!("/posts/{id}?utm_source=x"))
            .await
            .is_shell()
    );

    // A profile that hides itself from the public: its page is the shell.
    let bo = app.member("bob").await;
    let profile = guest(&app, &format!("/people/{}", bo.profile_id)).await;
    assert!(!profile.is_shell());
    assert!(
        profile
            .body
            .contains("<h1 class=\"page-head-title\">bob</h1>")
    );
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", bo.profile_id),
            &bo.auth,
            json!({ "visible_to": "members" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(
        guest(&app, &format!("/people/{}", bo.profile_id))
            .await
            .is_shell()
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_members_shell_carries_their_first_answers(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let friends = post(&app, &ana, "Friends only", "friends").await;
    let cookie = browser(&app, "bob").await;

    for (path, status) in [
        ("/settings".to_owned(), StatusCode::OK),
        (format!("/posts/{friends}"), StatusCode::NOT_FOUND),
    ] {
        let page = send(&app, &path, &[("cookie", &cookie)]).await;
        assert_eq!(page.status, status, "{path}");
        assert_eq!(
            page.header("cache-control"),
            Some("private, no-store"),
            "{path}"
        );
        assert!(page.header("etag").is_none());
        assert!(page.header("cache-tag").is_none());
        let first = page.data("una-first");
        assert_eq!(first["path"], path);
        assert_eq!(first["me"]["account"]["email"], "bob@example.com");
        // The app reads the token from its cookie: the page doesn't carry it.
        assert!(first["me"].get("csrf_token").is_none(), "{first}");
        // The page as they see it: the settings, a post they may not see.
        assert!(first["page"]["uri"].as_str().is_some(), "{first}");
        assert!(!page.body.contains("una-page"));
    }
    let post = send(&app, &format!("/posts/{friends}"), &[("cookie", &cookie)]).await;
    let block = &post.data("una-first")["page"]["cells"][0]["blocks"][0];
    assert_eq!(block["error"]["status"], 404, "{block}");
    // The app's own pages carry who is signed in and no page. `/`, which
    // guests get as the landing's HTML, carries the member's own page there
    // (their dashboard): a member never sees the guests' landing at `/`, and
    // their page needs no request.
    for path in ["/sign-in", "/"] {
        let page = send(&app, path, &[("cookie", &cookie)]).await;
        let first = page.data("una-first");
        if path == "/" {
            assert_eq!(first["page"]["uri"], "/dashboard", "{first}");
            assert!(first["page"]["splash"].is_null(), "{first}");
        } else {
            assert!(first["page"].is_null(), "{path}");
        }
        assert_eq!(page.header("cache-control"), Some("private, no-store"));
        assert!(!page.body.contains("una-page"), "{path}");
    }
    assert!(!guest(&app, "/").await.is_shell());
    // A session that isn't one any more: the plain shell.
    let stale = send(&app, "/settings", &[("cookie", "una_session=nope")]).await;
    assert!(stale.is_shell());
    // A guest's shell carries nothing.
    assert!(guest(&app, "/notifications").await.is_shell());
}

/// `/app-shell`, what the service worker keeps to open a member's pages offline (docs/web-offline.md): the bare
/// shell whoever asks, a member's cookie or none, so a copy one browser kept never carries anyone's answers.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_app_shell_is_the_same_for_everyone(pool: PgPool) {
    let app = app(&pool).await;
    let cookie = browser(&app, "bob").await;
    let theirs = send(&app, "/app-shell", &[("cookie", &cookie)]).await;
    let nobodys = guest(&app, "/app-shell").await;
    for shell in [&theirs, &nobodys] {
        assert_eq!(shell.status, StatusCode::OK);
        assert!(shell.is_shell(), "{}", shell.body);
        assert!(!shell.body.contains("una-first"));
        assert!(!shell.body.contains("una-page"));
        assert!(!shell.body.contains("bob"));
        assert_eq!(shell.header("cache-control"), Some("no-cache"));
        assert_eq!(shell.header("x-robots-tag"), Some("noindex"));
        assert!(shell.header("vary").is_none_or(|v| !v.contains("cookie")));
        assert!(
            shell
                .header("content-security-policy")
                .is_some_and(|p| p.contains("script-src 'self'") && !p.contains("wasm")),
        );
    }
    assert_eq!(theirs.body, nobodys.body);
    assert_eq!(theirs.header("etag"), nobodys.header("etag"));
    let tag = theirs.header("etag").unwrap().to_owned();
    let held = send(&app, "/app-shell", &[("if-none-match", &tag)]).await;
    assert_eq!(held.status, StatusCode::NOT_MODIFIED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_public_route_renders_for_guests_and_members(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let post_id = post(&app, &ana, "Listed", "public").await;
    let reply = app
        .post(
            "/api/v1/discussions",
            &ana.auth,
            json!({ "title": "A question", "body_html": "<p>Why?</p>", "audience": "public" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let discussion = reply.body["id"].as_str().unwrap().to_owned();
    let reply = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Fed</p>", "audience": "public" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let feed_post = reply.body["object"]["id"]
        .as_str()
        .or(reply.body["id"].as_str())
        .unwrap()
        .to_owned();
    let reply = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Makers", "handle": "makers", "about": "We make." }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let group = reply.body["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();

    let cookie = browser(&app, "bob").await;
    for (path, shows) in [
        (format!("/posts/{post_id}"), "<h1>Listed</h1>".to_owned()),
        ("/posts".to_owned(), format!("href=\"/posts/{post_id}\"")),
        (
            format!("/discussions/{discussion}"),
            "<h1>A question</h1>".to_owned(),
        ),
        (
            "/discussions".to_owned(),
            format!("href=\"/discussions/{discussion}\""),
        ),
        (
            format!("/people/{}", ana.profile_id),
            "<h1 class=\"page-head-title\">ana</h1>".to_owned(),
        ),
        (
            format!("/groups/{group}"),
            "<h1 class=\"page-head-title\">Makers</h1>".to_owned(),
        ),
        ("/groups".to_owned(), format!("href=\"/groups/{group}\"")),
        (
            "/people".to_owned(),
            format!("href=\"/people/{}\"", ana.profile_id),
        ),
        ("/updates".to_owned(), "<p>Fed</p>".to_owned()),
        (format!("/feed-posts/{feed_post}"), "<p>Fed</p>".to_owned()),
        ("/".to_owned(), "data-ui=\"landing-intro\"".to_owned()),
        ("/home".to_owned(), "data-ui=\"sign-in-form\"".to_owned()),
        ("/about".to_owned(), "class=\"block block-text\"".to_owned()),
    ] {
        let page = guest(&app, &path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(!page.is_shell(), "{path} answered the shell");
        assert!(
            page.body.contains(&shows),
            "{path} lacks {shows}:\n{}",
            page.body
        );
        assert_eq!(page.data("una-page")["path"], path);
        // One <h1> on every page: a subject's or the splash's own, else the first block's title.
        assert_eq!(page.body.matches("<h1").count(), 1, "{path} has one <h1>");
        let theirs = send(&app, &path, &[("cookie", &cookie)]).await;
        if path == "/" {
            // The home is the app's own for a member: their shell.
            assert!(theirs.body.contains("una-first"), "{path}");
        } else {
            assert_eq!(theirs.body, page.body, "{path}: a member's page differs");
        }
    }
    // A secret group is nobody's business but its members'.
    let reply = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Hidden", "visibility": "secret" }),
        )
        .await;
    let secret = reply.body["id"].as_str().unwrap().to_owned();
    assert!(guest(&app, &format!("/groups/{secret}")).await.is_shell());
}

/// Creates what `body` says at `uri` and answers its id.
async fn made(app: &TestApp, member: &Member, uri: &str, body: Value) -> String {
    let reply = app.post(uri, &member.auth, body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["id"].as_str().unwrap().to_owned()
}

/// An album's page: its title and description, then its photos from their
/// own block; one guests may not see says nothing, its photos included.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_album_is_rendered_for_guests_who_may_see_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let album = async |title: &str, audience: &str| {
        let photo = app.upload(&ana.auth, "leaf.jpg", &jpeg()).await;
        assert_eq!(photo.status, StatusCode::CREATED, "{}", photo.body);
        made(
            &app,
            &ana,
            "/api/v1/albums",
            json!({
                "title": title,
                "text_html": "<p>Along the <b>river</b></p><script>x()</script>",
                "media_ids": [photo.body["id"]],
                "audience": audience,
            }),
        )
        .await
    };
    let public = album("Autumn <walk>", "public").await;
    let hidden = [
        album("Friends only", "friends").await,
        album("Members only", "members").await,
    ];
    app.kernel.run_pending().await.unwrap();

    let path = format!("/albums/{public}");
    let page = guest(&app, &path).await;
    assert_eq!(page.status, StatusCode::OK);
    for part in [
        "<h1>Autumn &lt;walk&gt;</h1>",
        "<title>Autumn &lt;walk&gt; · UNA</title>",
        "<div class=\"body prose\"><p>Along the <b>river</b></p></div>",
        "<span class=\"num\">1</span>",
        "data-kind=\"albums.items\"",
        "href=\"/photos/",
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    assert_eq!(page.body.matches("<h1").count(), 1);
    let tags = page.header("cache-tag").unwrap();
    assert!(tags.starts_with(&format!("content:{public},")), "{tags}");
    let cookie = browser(&app, "bob").await;
    let theirs = send(&app, &path, &[("cookie", &cookie)]).await;
    assert_eq!(
        without_signatures(&theirs.body),
        without_signatures(&page.body)
    );

    for id in hidden {
        let path = format!("/albums/{id}");
        let page = guest(&app, &path).await;
        assert!(page.is_shell(), "{}", page.body);
        assert_no_page(&page, &path);
    }
    // Closed to guests after it was read: the page is the shell from then on.
    let reply = app
        .patch(
            &format!("/api/v1/albums/{public}"),
            &ana.auth,
            json!({ "audience": "members" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(guest(&app, &path).await.is_shell());
}

/// An event's page: when and where it is, who made it, its description; a
/// draft's and a friends-only one's are the shell.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_event_is_rendered_for_guests_who_may_see_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let event = async |title: &str, more: Value| {
        let mut body = json!({
            "title": title,
            "body_html": "<p>Talks and <b>pizza</b></p>",
            "starts_at": "2032-05-04T18:00:00Z",
            "ends_at": "2032-05-04T21:30:00Z",
            "timezone": "Europe/Berlin",
            "location": "Main <hall>",
            "online_url": "https://meet.example.com/rust",
            "audience": "public",
        });
        for (key, value) in more.as_object().unwrap() {
            body[key] = value.clone();
        }
        made(&app, &ana, "/api/v1/events", body).await
    };
    let public = event("Rust <meetup>", json!({})).await;
    // Midnight of the day, where it is.
    let all_day = event(
        "Fair",
        json!({ "all_day": true, "starts_at": "2032-05-03T14:00:00Z", "ends_at": null, "timezone": "Australia/Sydney" }),
    )
    .await;
    let hidden = [
        event("Friends only", json!({ "audience": "friends" })).await,
        event("Members only", json!({ "audience": "members" })).await,
        event("Draft", json!({ "status": "draft" })).await,
    ];
    let going = app.member("cleo").await;
    let reply = app
        .put(
            &format!("/api/v1/events/{public}/rsvp"),
            &going.auth,
            json!({ "status": "going" }),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();

    let path = format!("/events/{public}");
    let page = guest(&app, &path).await;
    assert_eq!(page.status, StatusCode::OK);
    for part in [
        "<h1 class=\"page-head-title\">Rust &lt;meetup&gt;</h1>",
        "<title>Rust &lt;meetup&gt; · UNA</title>",
        "<dt>Starts</dt>",
        "<dt>Where</dt>",
        "2032-05-04 20:00 Europe/Berlin</time>",
        "2032-05-04 23:30 Europe/Berlin</time>",
        "<dd>Main &lt;hall&gt;</dd>",
        "<dd>1</dd>",
        "<div class=\"body prose\"><p>Talks and <b>pizza</b></p></div>",
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    assert_eq!(page.body.matches("<h1").count(), 1);
    let tags = page.header("cache-tag").unwrap();
    assert!(tags.starts_with(&format!("content:{public},")), "{tags}");
    let cookie = browser(&app, "bob").await;
    let theirs = send(&app, &path, &[("cookie", &cookie)]).await;
    assert_eq!(theirs.body, page.body);

    // A day's event says the day alone, the one it is where it is held: on
    // its page, on the tile in its header and in the list.
    let day = guest(&app, &format!("/events/{all_day}")).await;
    assert!(day.body.contains("\">2032-05-04</time>"), "{}", day.body);
    assert!(!day.body.contains(">2032-05-03"), "{}", day.body);
    assert!(
        day.body.contains("<span class=\"page-head-day\">4</span>"),
        "{}",
        day.body
    );
    let list = guest(&app, "/events").await;
    assert!(!list.is_shell());
    assert!(
        list.body
            .contains("<time datetime=\"2032-05-03T14:00:00Z\">2032-05-04</time>"),
        "{}",
        list.body
    );

    for id in hidden {
        let path = format!("/events/{id}");
        let page = guest(&app, &path).await;
        assert!(page.is_shell(), "{}", page.body);
        assert_no_page(&page, &path);
    }
}

/// A discussion's page says what a guest can't act on but reads: its poll,
/// that it is resolved, how many replies a comment has, and the way to the
/// comments the page doesn't have.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_discussion_says_its_poll_its_state_and_that_there_is_more(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let discussion = made(
        &app,
        &ana,
        "/api/v1/discussions",
        json!({
            "title": "What next?", "body_html": "<p>Hm</p>", "audience": "public", "resolvable": true,
            "poll": { "question": "Tea or <coffee>?", "options": ["Tea", "Coffee"] },
        }),
    )
    .await;
    let path = format!("/discussions/{discussion}");
    let more = format!("href=\"/sign-in?next=%2Fdiscussions%2F{discussion}%23comments\"");
    let plain = guest(&app, &path).await;
    assert!(!plain.is_shell());
    assert!(!plain.body.contains(&more), "{}", plain.body);
    assert!(!plain.body.contains("Resolved"), "{}", plain.body);

    let comments = format!("/api/v1/content/{discussion}/comments");
    let first = made(&app, &ana, &comments, json!({ "body": "Tea" })).await;
    made(
        &app,
        &ana,
        &comments,
        json!({ "body": "Under it", "parent_id": first }),
    )
    .await;
    let reply = app
        .post(
            &format!("/api/v1/discussions/{discussion}/resolution"),
            &ana.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();

    let page = guest(&app, &path).await;
    for part in [
        "<span class=\"chip accent\">Resolved</span>",
        "Tea or &lt;coffee&gt;?",
        "<dt>Coffee</dt>",
        "Replies: 1",
        more.as_str(),
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_feed_page_costs_the_same_queries_for_one_post_or_three(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let feed = async |n: usize| {
        for i in 0..n {
            let reply = app
                .post(
                    "/api/v1/feed-posts",
                    &ana.auth,
                    json!({ "body_html": format!("<p>{i}</p>"), "audience": "public" }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::CREATED);
        }
        app.kernel.run_pending().await.unwrap();
        // Warm, as a server is: the documents built, the guests' page
        // cache off so each request resolves.
        guest(&app, "/updates").await;
        app.count_queries(|| async { guest(&app, "/updates").await })
            .await
            .1
    };
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::LayoutSettings {
                guest_cache_seconds: 0,
            },
        )
        .await
        .unwrap();
    let one = feed(1).await;
    let three = feed(2).await;
    assert_eq!(one, three, "a page of 3 made {three} queries, of 1 {one}");
    // Resolving the page and its blocks, and the branding: a handful.
    assert!(one <= 12, "{one} queries");
}

/// An item's page and a profile's: the same queries for a post with one
/// comment or three, and for a profile with one post or three.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn item_and_profile_pages_cost_a_fixed_number_of_queries(pool: PgPool) {
    let app = app(&pool).await;
    app.state()
        .settings()
        .update(
            app.state().db(),
            una_layout::LayoutSettings {
                guest_cache_seconds: 0,
            },
        )
        .await
        .unwrap();
    let ana = app.member("ana").await;
    let bo = app.member("bob").await;
    let id = post(&app, &ana, "Counted", "public").await;
    let cost = async |path: &str| {
        app.kernel.run_pending().await.unwrap();
        guest(&app, path).await;
        app.count_queries(|| async { guest(&app, path).await })
            .await
            .1
    };
    let comment = async |n: usize| {
        for i in 0..n {
            let reply = app
                .post(
                    &format!("/api/v1/content/{id}/comments"),
                    &bo.auth,
                    json!({ "body": format!("Comment {i}") }),
                )
                .await;
            assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        }
    };
    let path = format!("/posts/{id}");
    comment(1).await;
    let one = cost(&path).await;
    comment(2).await;
    let three = cost(&path).await;
    assert_eq!(
        one, three,
        "a post with 3 comments made {three} queries, with 1 {one}"
    );
    assert!(one <= 14, "{one} queries for a post's page");

    let path = format!("/people/{}", ana.profile_id);
    let one = cost(&path).await;
    post(&app, &ana, "Two", "public").await;
    post(&app, &ana, "Three", "public").await;
    let three = cost(&path).await;
    assert_eq!(
        one, three,
        "a profile with 3 posts made {three} queries, with 1 {one}"
    );
    assert!(one <= 16, "{one} queries for a profile's page");
}

/// Records what it was asked to purge.
#[derive(Default)]
struct FakeCdn {
    calls: Mutex<Vec<Vec<String>>>,
}

impl Purger for FakeCdn {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn purge<'a>(&'a self, tags: &'a [String]) -> BoxFuture<'a, anyhow::Result<()>> {
        self.calls.lock().unwrap().push(tags.to_vec());
        Box::pin(async { Ok(()) })
    }
}

async fn queued(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar("SELECT tag FROM web_purge_queue ORDER BY tag")
        .fetch_all(pool)
        .await
        .unwrap()
}

/// A fake CDN, configured: the next drain tells the triggers there is one.
async fn with_cdn(app: &TestApp) -> Arc<FakeCdn> {
    let cdn = Arc::new(FakeCdn::default());
    app.state()
        .ext::<Cdn>()
        .set_purger(Some(cdn.clone() as Arc<dyn Purger>));
    DrainPurges.run(app.state().clone()).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    cdn
}

/// Drains the queue and delivers its events (each twice), and what the
/// CDN was asked, sorted.
async fn drained(app: &TestApp, cdn: &FakeCdn) -> Vec<Vec<String>> {
    DrainPurges.run(app.state().clone()).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    let mut calls = std::mem::take(&mut *cdn.calls.lock().unwrap());
    for call in &mut calls {
        call.sort();
    }
    calls.sort();
    calls
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn changes_purge_their_tags_once(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    // Without a CDN the triggers queue nothing.
    let id = post(&app, &ana, "Before", "public").await;
    app.kernel.run_pending().await.unwrap();
    assert!(queued(&pool).await.is_empty());
    let cdn = with_cdn(&app).await;

    // An edit to the post, and to its author's name.
    let reply = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "title": "After" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", ana.profile_id),
            &ana.auth,
            json!({ "display_name": "Ana Lee" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let tags = queued(&pool).await;
    assert!(tags.contains(&format!("content:{id}")), "{tags:?}");
    assert!(
        tags.contains(&format!("profile:{}", ana.profile_id)),
        "{tags:?}"
    );

    // Drained into one event; its subscriber runs twice (run_pending
    // delivers every job twice) and purges once.
    DrainPurges.run(app.state().clone()).await.unwrap();
    assert!(queued(&pool).await.is_empty());
    app.kernel.run_pending().await.unwrap();
    let calls = cdn.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 1, "{calls:?}");
    let mut purged = calls[0].clone();
    purged.sort();
    assert_eq!(purged, tags);
    let sent: i64 = sqlx::query_scalar("SELECT count(*) FROM web_purges_sent")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sent, 1);

    // Made private: purged, so the CDN stops answering it to guests.
    cdn.calls.lock().unwrap().clear();
    let reply = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "audience": "friends" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(queued(&pool).await, [format!("content:{id}")]);

    // Without a CDN the queue is drained, nothing is sent, and the
    // triggers stop queueing.
    app.state().ext::<Cdn>().set_purger(None);
    DrainPurges.run(app.state().clone()).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    assert!(queued(&pool).await.is_empty());
    assert!(cdn.calls.lock().unwrap().is_empty());
    let reply = app
        .patch(
            &format!("/api/v1/posts/{id}"),
            &ana.auth,
            json!({ "title": "Unseen" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(queued(&pool).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_comment_purges_the_page_it_is_on(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bo = app.member("bob").await;
    let id = post(&app, &ana, "Commented", "public").await;
    let cdn = with_cdn(&app).await;
    let target = format!("content:{id}");

    // Written: the post's page shows it.
    let reply = app
        .post(
            &format!("/api/v1/content/{id}/comments"),
            &bo.auth,
            json!({ "body": "Something to take back" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let comment = reply.body["id"].as_str().unwrap().to_owned();
    app.kernel.run_pending().await.unwrap();
    assert!(queued(&pool).await.contains(&target));
    drained(&app, &cdn).await;

    // Deleted: the post's page is purged, not only the comment's tag,
    // which no page carries.
    let reply = app
        .delete(&format!("/api/v1/comments/{comment}"), &bo.auth)
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    app.kernel.run_pending().await.unwrap();
    let tags = queued(&pool).await;
    assert!(tags.contains(&target), "{tags:?}");
    let calls = drained(&app, &cdn).await;
    assert!(calls.iter().any(|c| c.contains(&target)), "{calls:?}");
}

/// Who may come is on an event's page for guests, though only who is going
/// is counted on its card: any answer, and taking one back, purges it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_answer_to_an_event_purges_its_page(pool: PgPool) {
    let app = app(&pool).await;
    let (ana, bob) = (app.member("ana").await, app.member("bob").await);
    let id = made(
        &app,
        &ana,
        "/api/v1/events",
        json!({
            "title": "Fair", "starts_at": "2032-05-04T18:00:00Z", "timezone": "Europe/Berlin",
            "audience": "public",
        }),
    )
    .await;
    let uri = format!("/api/v1/events/{id}/rsvp");
    let answer = async |status: &str| {
        let reply = app.put(&uri, &bob.auth, json!({ "status": status })).await;
        assert!(reply.status.is_success(), "{}", reply.body);
    };
    let withdraw = async || {
        let reply = app.delete(&uri, &bob.auth).await;
        assert!(reply.status.is_success(), "{}", reply.body);
    };
    // Without a CDN nothing is queued.
    answer("maybe").await;
    withdraw().await;
    app.kernel.run_pending().await.unwrap();
    assert!(queued(&pool).await.is_empty());

    let cdn = with_cdn(&app).await;
    let target = format!("content:{id}");
    answer("maybe").await;
    assert_eq!(queued(&pool).await, std::slice::from_ref(&target));
    drained(&app, &cdn).await;
    withdraw().await;
    assert_eq!(queued(&pool).await, std::slice::from_ref(&target));
    drained(&app, &cdn).await;

    // When someone answered moves them in the list, and no count.
    answer("maybe").await;
    drained(&app, &cdn).await;
    sqlx::query("UPDATE event_attendees SET created_at = created_at - interval '1 day'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(queued(&pool).await, std::slice::from_ref(&target));
    assert_eq!(drained(&app, &cdn).await, [vec![target]]);
    // An update that changes nothing purges nothing.
    sqlx::query("UPDATE event_attendees SET status = status")
        .execute(&pool)
        .await
        .unwrap();
    assert!(queued(&pool).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profile_field_made_private_purges_the_profile(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let cdn = with_cdn(&app).await;
    // A value and who may see it, however they change.
    let field: i64 = sqlx::query_scalar(
        "SELECT id FROM field_defs WHERE form = 'person' AND type = 'text' AND deleted_at IS NULL ORDER BY id LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO profile_field_values (profile_id, field_id, ord, t, audience, searchable)
         VALUES ($1, $2, 0, '+1 555 0100', 'public', false)",
    )
    .bind(ana.profile_id.get())
    .bind(field)
    .execute(&pool)
    .await
    .unwrap();
    let profile = format!("profile:{}", ana.profile_id);
    assert_eq!(queued(&pool).await, std::slice::from_ref(&profile));
    drained(&app, &cdn).await;
    sqlx::query("UPDATE profile_field_values SET audience = 'friends' WHERE profile_id = $1")
        .bind(ana.profile_id.get())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(queued(&pool).await, std::slice::from_ref(&profile));
    assert_eq!(drained(&app, &cdn).await, [vec![profile]]);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_change_to_what_every_page_shows_purges_the_site(pool: PgPool) {
    let app = app(&pool).await;
    let cdn = with_cdn(&app).await;
    // The site's words, a page's roles: one purge of `site`, which every
    // page carries.
    sqlx::query(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ('en', 'block.comments', 'Replies', 'admin')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE pages SET visible_to = ARRAY['member'] WHERE uri = '/about'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(queued(&pool).await, ["site"]);
    assert_eq!(drained(&app, &cdn).await, [vec!["site".to_owned()]]);
    let page = guest(&app, "/posts").await;
    let tags = page.header("cache-tag").unwrap();
    assert!(tags.split(',').any(|t| t == "site"), "{tags}");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn many_tags_are_purged_in_few_calls(pool: PgPool) {
    let app = app(&pool).await;
    let cdn = with_cdn(&app).await;
    let queue = async |n: i64| {
        sqlx::query(
            "SELECT web_purge(ARRAY(SELECT 'content:' || g FROM generate_series(1, $1) g))",
        )
        .bind(n)
        .execute(&pool)
        .await
        .unwrap();
    };
    // A call per hundred, an event each, so a call refused again is only
    // its own.
    queue(250).await;
    let calls = drained(&app, &cdn).await;
    assert_eq!(calls.len(), 3, "{}", calls.len());
    assert!(calls.iter().all(|c| c.len() <= 100));
    assert_eq!(calls.iter().map(Vec::len).sum::<usize>(), 250);
    // An import's worth: everything at once, in one call.
    queue(EVERYTHING_AT + 1).await;
    assert_eq!(drained(&app, &cdn).await, [vec!["site".to_owned()]]);
    assert!(queued(&pool).await.is_empty());
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deploy_of_another_build_purges_the_site(pool: PgPool) {
    let app = app(&pool).await;
    let recorded = async || -> Option<String> {
        sqlx::query_scalar("SELECT build FROM web_cdn")
            .fetch_one(&pool)
            .await
            .unwrap()
    };
    let tag = app
        .state()
        .ext::<una_web::Web>()
        .build()
        .unwrap()
        .tag()
        .to_owned();
    // Without a CDN the build is recorded and nothing is queued.
    una_web::announce_build(app.state()).await.unwrap();
    assert_eq!(recorded().await.as_deref(), Some(tag.as_str()));
    assert!(queued(&pool).await.is_empty());

    let cdn = with_cdn(&app).await;
    // The same build starting again (a restart) purges nothing, nor does
    // it stopping while it is the recorded one.
    una_web::announce_build(app.state()).await.unwrap();
    una_web::retire_build(app.state()).await.unwrap();
    assert!(drained(&app, &cdn).await.is_empty());

    // A deploy: the pages the CDN keeps name the old build's chunks.
    sqlx::query("UPDATE web_cdn SET build = 'the-old-build'")
        .execute(&pool)
        .await
        .unwrap();
    una_web::announce_build(app.state()).await.unwrap();
    assert_eq!(recorded().await.as_deref(), Some(tag.as_str()));
    assert_eq!(drained(&app, &cdn).await, [vec!["site".to_owned()]]);

    // A process of the old build stopping once the next one is recorded
    // (a rolling deploy) purges again what the CDN took from it meanwhile.
    sqlx::query("UPDATE web_cdn SET build = 'the-next-build'")
        .execute(&pool)
        .await
        .unwrap();
    una_web::retire_build(app.state()).await.unwrap();
    assert_eq!(drained(&app, &cdn).await, [vec!["site".to_owned()]]);
    assert_eq!(recorded().await.as_deref(), Some("the-next-build"));
}

async fn set_web(app: &TestApp, settings: WebSettings) {
    app.state()
        .settings()
        .update(app.state().db(), settings)
        .await
        .unwrap();
}

/// The `<loc>`s of a sitemap or an index, without the origin.
fn locs(app: &TestApp, xml: &str) -> Vec<String> {
    let origin = app
        .state()
        .config()
        .http
        .public_url
        .trim_end_matches('/')
        .to_owned();
    xml.split("<loc>")
        .skip(1)
        .map(|rest| rest.split("</loc>").next().unwrap().replace(&origin, ""))
        .collect()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn sitemaps_page_through_what_guests_may_see(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bo = app.member("bob").await;
    let shown = [
        post(&app, &ana, "One", "public").await,
        post(&app, &ana, "Two", "public").await,
        post(&app, &bo, "Three", "public").await,
    ];
    let hidden = post(&app, &ana, "Friends", "friends").await;
    let members = post(&app, &ana, "Members", "members").await;
    let deleted = post(&app, &ana, "Gone", "public").await;
    let reply = app
        .delete(&format!("/api/v1/posts/{deleted}"), &ana.auth)
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", bo.profile_id),
            &bo.auth,
            json!({ "visible_to": "members" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let secret = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Hidden", "visibility": "secret" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    set_web(
        &app,
        WebSettings {
            sitemap_urls: 2,
            ..WebSettings::default()
        },
    )
    .await;

    let (index, cold) = app
        .count_queries(|| async { guest(&app, "/sitemap.xml").await })
        .await;
    assert_eq!(index.status, StatusCode::OK);
    // Kept by the node: the next request numbers nothing.
    assert!(cold <= 4, "{cold} queries for the index");
    let (again, warm) = app
        .count_queries(|| async { guest(&app, "/sitemap.xml").await })
        .await;
    assert_eq!(again.body, index.body);
    assert_eq!(warm, 0, "the index was made again");
    assert_eq!(
        index.header("content-type"),
        Some("application/xml; charset=utf-8")
    );
    let sitemaps = locs(&app, &index.body);
    let content: Vec<&String> = sitemaps
        .iter()
        .filter(|s| s.contains("/content/"))
        .collect();
    // Three posts guests may see, two to a sitemap.
    assert_eq!(content.len(), 2, "{sitemaps:?}");
    let mut urls = Vec::new();
    for sitemap in &content {
        let (page, queries) = app
            .count_queries(|| async { guest(&app, sitemap).await })
            .await;
        assert!(queries <= 2, "{queries} queries for {sitemap}");
        assert_eq!(page.status, StatusCode::OK, "{sitemap}");
        let found = locs(&app, &page.body);
        assert!(found.len() <= 2);
        urls.extend(found);
    }
    let expected: Vec<String> = shown.iter().map(|id| format!("/posts/{id}")).collect();
    assert_eq!(urls, expected);
    for id in [hidden, members, deleted] {
        assert!(!urls.contains(&format!("/posts/{id}")));
    }
    let mut profiles = Vec::new();
    for sitemap in sitemaps.iter().filter(|s| s.contains("/profiles/")) {
        profiles.extend(locs(&app, &guest(&app, sitemap).await.body));
    }
    assert!(
        profiles.contains(&format!("/people/{}", ana.profile_id)),
        "{profiles:?}"
    );
    assert!(!profiles.contains(&format!("/people/{}", bo.profile_id)));
    assert!(!profiles.iter().any(|p| p.contains(&secret)));
    // The layout's pages guests get as HTML that name nothing, not those
    // for members or the app's own.
    let pages = locs(&app, &guest(&app, "/sitemaps/pages.xml").await.body);
    for page in ["/", "/about", "/posts", "/people"] {
        assert!(pages.iter().any(|p| p == page), "{page}: {pages:?}");
    }
    for page in ["/settings", "/sign-in", "/notifications"] {
        assert!(!pages.iter().any(|p| p == page), "{page}: {pages:?}");
    }
    assert!(!pages.iter().any(|p| p.contains('{')), "{pages:?}");
    // A sitemap is kept by the node too: asked again, it reads nothing.
    let (again, queries) = app
        .count_queries(|| async { guest(&app, content[0]).await })
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(queries, 0, "{} was made again", content[0]);
    // Numbers the index doesn't name aren't sitemaps, and cost no query:
    // between two starts, before the first, past the last.
    for start in [shown[0].get() + 1, 1, deleted.get() + 1] {
        let path = format!("/sitemaps/content/{start}.xml");
        let (page, queries) = app
            .count_queries(|| async { guest(&app, &path).await })
            .await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(page.header("cache-control"), Some("no-store"), "{path}");
        assert_eq!(queries, 0, "{queries} queries for {path}");
    }
    let path = format!("/sitemaps/profiles/{}.xml", shown[0]);
    assert_eq!(guest(&app, &path).await.status, StatusCode::NOT_FOUND);
    // Each answers only in its exact form: another spelling of a start the
    // index names, or a query string a CDN would key apart, is not found
    // and costs no query either.
    let named = content[0].trim_start_matches("/sitemaps/content/");
    for path in [
        format!("/sitemaps/content/0{named}"),
        format!("{}?r=1", content[0]),
        format!("{}?", content[0]),
        "/sitemap.xml?r=1".to_owned(),
        "/sitemaps/pages.xml?r=1".to_owned(),
        "/robots.txt?r=1".to_owned(),
    ] {
        let (page, queries) = app
            .count_queries(|| async { guest(&app, &path).await })
            .await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(page.header("cache-control"), Some("no-store"), "{path}");
        assert_eq!(queries, 0, "{queries} queries for {path}");
    }

    // One whose first row has gone since the index named it lists from
    // the next.
    set_web(
        &app,
        WebSettings {
            sitemap_urls: 1,
            ..WebSettings::default()
        },
    )
    .await;
    let index = locs(&app, &guest(&app, "/sitemap.xml").await.body);
    let second = format!("/sitemaps/content/{}.xml", shown[1]);
    assert!(index.contains(&second), "{index:?}");
    let reply = app
        .delete(&format!("/api/v1/posts/{}", shown[1]), &ana.auth)
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    assert_eq!(
        locs(&app, &guest(&app, &second).await.body),
        [format!("/posts/{}", shown[2])]
    );

    // robots.txt names the sitemap; off, there is none.
    let robots = guest(&app, "/robots.txt").await;
    assert_eq!(
        robots.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert!(
        robots.body.starts_with("User-agent: *\n"),
        "{}",
        robots.body
    );
    assert!(robots.body.contains("Sitemap: "), "{}", robots.body);
    set_web(
        &app,
        WebSettings {
            robots_txt: "User-agent: *\nDisallow: /".into(),
            sitemap: false,
            ..WebSettings::default()
        },
    )
    .await;
    assert_eq!(
        guest(&app, "/robots.txt").await.body,
        "User-agent: *\nDisallow: /\n"
    );
    assert_eq!(
        guest(&app, "/sitemap.xml").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn unas_addresses_redirect_to_their_pages(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = post(&app, &ana, "Imported", "public").await;
    let reply = app
        .post(
            "/api/v1/feed-posts",
            &ana.auth,
            json!({ "body_html": "<p>Fed</p>", "audience": "public" }),
        )
        .await;
    let activity: i64 = reply.body["id"].as_str().unwrap().parse().unwrap();
    let feed_post = reply.body["object"]["id"].as_str().unwrap().to_owned();
    let group = app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Makers" }),
        )
        .await
        .body["id"]
        .as_str()
        .unwrap()
        .parse::<i64>()
        .unwrap();
    for (entity, legacy, target) in [
        ("post", 12, id.get()),
        ("post_activity", 30, activity),
        ("profile_url:bx_persons", 5, ana.profile_id.get()),
        ("profile_url:bx_groups", 7, group),
    ] {
        sqlx::query("INSERT INTO import_ids (entity, legacy_id, id) VALUES ($1, $2, $3)")
            .bind(entity)
            .bind(legacy)
            .bind(target)
            .execute(&pool)
            .await
            .unwrap();
    }
    for (old, new) in [
        ("/page.php?i=view-post&id=12", format!("/posts/{id}")),
        ("/page/view-post?id=12", format!("/posts/{id}")),
        ("/page.php?i=item&id=30", format!("/feed-posts/{feed_post}")),
        (
            "/page.php?i=view-persons-profile&id=5",
            format!("/people/{}", ana.profile_id),
        ),
        ("/page/view-group-profile?id=7", format!("/groups/{group}")),
        (
            "/view-persons-profile/ana",
            format!("/people/{}", ana.profile_id),
        ),
        (
            "/view-persons-profile/ANA",
            format!("/people/{}", ana.profile_id),
        ),
        ("/posts-home", "/posts".to_owned()),
        ("/page.php?i=persons-home", "/people".to_owned()),
        ("/page/contact", "/contact".to_owned()),
        ("/page.php?i=about", "/about".to_owned()),
        ("/create-account", "/sign-up".to_owned()),
        ("/index.php", "/".to_owned()),
    ] {
        let answer = guest(&app, old).await;
        assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY, "{old}");
        assert_eq!(answer.header("location"), Some(new.as_str()), "{old}");
        assert_eq!(
            answer.header("cache-control"),
            Some("public, max-age=86400")
        );
    }
    // One UNA never had, or una-rs didn't bring: no redirect.
    for old in [
        "/page.php?i=view-post&id=99",
        "/page.php?i=view-post",
        "/view-persons-profile/nobody",
        "/view-post/some-title",
    ] {
        let answer = guest(&app, old).await;
        assert_no_page(&answer, old);
        assert!(answer.is_shell(), "{old}");
    }
    // An import that brings the missing one: found once the cache hears.
    sqlx::query("INSERT INTO import_ids (entity, legacy_id, id) VALUES ('post', 99, $1)")
        .bind(id.get())
        .execute(&pool)
        .await
        .unwrap();
    let answer = guest(&app, "/page.php?i=view-post&id=99").await;
    assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_old_addresses_lead_to_its_types_pages(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let id = |reply: una_testkit::Reply| reply.body["id"].as_str().unwrap().to_owned();
    let bakery = id(app
        .post(
            "/api/v1/profiles",
            &ana.auth,
            json!({ "kind": "organization", "display_name": "Ana's Bakery" }),
        )
        .await);
    let group = id(app
        .post(
            "/api/v1/groups",
            &ana.auth,
            json!({ "display_name": "Makers" }),
        )
        .await);
    let ana = ana.profile_id.to_string();
    let cookie = browser(&app, "bob").await;
    for headers in [vec![], vec![("cookie", cookie.as_str())]] {
        for (old, new) in [
            (format!("/profiles/{ana}"), format!("/people/{ana}")),
            (format!("/profiles/{ana}/"), format!("/people/{ana}")),
            (
                format!("/profiles/{bakery}"),
                format!("/organizations/{bakery}"),
            ),
            (format!("/profiles/{group}"), format!("/groups/{group}")),
            (
                format!("/profiles/{ana}/followers"),
                format!("/people/{ana}/followers"),
            ),
            (
                format!("/profiles/{ana}?section=about&ref=x"),
                format!("/people/{ana}/about?ref=x"),
            ),
            (
                format!("/people/{ana}?section=content&kind=photos"),
                format!("/people/{ana}/content?kind=photos"),
            ),
            // Under another type's segment: its own type's.
            (format!("/organizations/{ana}"), format!("/people/{ana}")),
            (
                format!("/people/{bakery}/friends"),
                format!("/organizations/{bakery}/friends"),
            ),
            (format!("/people/{group}"), format!("/groups/{group}")),
            (
                format!("/people/{group}/about"),
                format!("/groups/{group}/about"),
            ),
            (format!("/groups/{ana}/members"), format!("/people/{ana}")),
            (
                format!("/profiles/{ana}?section=members"),
                format!("/people/{ana}"),
            ),
            // A tab it added goes with it, and no other address of that shape.
            (
                format!("/people/{group}/tabs/7"),
                format!("/groups/{group}/tabs/7"),
            ),
            (
                format!("/groups/{bakery}/tabs/7?sort=top"),
                format!("/organizations/{bakery}/tabs/7?sort=top"),
            ),
            (
                format!("/profiles/{ana}?section=tabs/7"),
                format!("/people/{ana}/tabs/7"),
            ),
            (
                format!("/profiles/{ana}?section=tabs/../../../x"),
                format!("/people/{ana}"),
            ),
            (
                format!("/profiles/{ana}?section=tabs/7%0d%0aSet-Cookie:x"),
                format!("/people/{ana}"),
            ),
        ] {
            let answer = send(&app, &old, &headers).await;
            assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY, "{old}");
            assert_eq!(answer.header("location"), Some(new.as_str()), "{old}");
            assert_eq!(
                answer.header("cache-control"),
                Some("public, max-age=86400"),
                "{old}"
            );
        }
    }
    // Its own addresses, and what names no profile, stay as they are.
    for path in [
        format!("/people/{ana}"),
        format!("/people/{ana}/about"),
        format!("/people/{ana}?ref=x"),
        format!("/people/{ana}?section=nonsense"),
        format!("/organizations/{bakery}/content?kind=photos"),
        format!("/groups/{group}/members"),
        format!("/people/{ana}/tabs/7"),
        format!("/groups/{group}/tabs/7"),
        format!("/organizations/{bakery}/tabs/7?sort=top"),
        format!("/people/{group}/tabs/99999999999999999999x"),
        format!("/profiles/{ana}/tabs/7"),
        format!("/profiles/{ana}/edit"),
        "/profiles/new".to_owned(),
        "/profiles/999999999".to_owned(),
        "/people/999999999".to_owned(),
        "/people".to_owned(),
    ] {
        let answer = guest(&app, &path).await;
        assert_ne!(answer.status, StatusCode::MOVED_PERMANENTLY, "{path}");
        assert!(answer.header("location").is_none(), "{path}");
    }
    // A deleted profile's old address leads nowhere.
    sqlx::query("UPDATE profiles SET status = 'deleted' WHERE id = $1")
        .bind(bakery.parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let answer = guest(&app, &format!("/profiles/{bakery}")).await;
    assert_ne!(answer.status, StatusCode::MOVED_PERMANENTLY);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_profiles_sections_are_its_page_for_guests(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bob = app.member("bob").await;
    let reply = app
        .post(
            &format!("/api/v1/profiles/{}/follow", ana.profile_id),
            &bob.auth,
            json!({}),
        )
        .await;
    assert!(reply.status.is_success(), "{}", reply.body);
    let page = guest(&app, &format!("/people/{}", ana.profile_id)).await;
    assert!(!page.is_shell(), "{}", page.body);
    assert!(
        page.body.contains("<h1 class=\"page-head-title\">ana</h1>"),
        "{}",
        page.body
    );
    for section in ["about", "content", "followers", "following", "friends"] {
        let path = format!("/people/{}/{section}", ana.profile_id);
        let answer = guest(&app, &path).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert!(!answer.is_shell(), "{path}: {}", answer.body);
        assert!(
            answer
                .body
                .contains("<h1 class=\"page-head-title\">ana</h1>"),
            "{path}"
        );
        let data = answer.data("una-page");
        assert_eq!(data["path"], path.as_str());
        assert_eq!(data["page"]["uri"], "/people/{id}");
        assert_eq!(data["page"]["section"], section);
        // What guests get there is the profile's page, which is its canonical address.
        let canonical = format!(
            "<link rel=\"canonical\" href=\"{}/people/{}\">",
            app.state().config().http.public_url.trim_end_matches('/'),
            ana.profile_id
        );
        assert!(answer.body.contains(&canonical), "{path}: {}", answer.body);
    }
    // Where each type has its pages is in every page, for the app.
    assert_eq!(
        page.data("una-web")["profile_paths"],
        json!({ "person": "people", "organization": "organizations", "group": "groups" })
    );
    // A section that isn't one: no page.
    let answer = guest(&app, &format!("/people/{}/photos", ana.profile_id)).await;
    assert!(answer.is_shell());
}

/// An added tab and an event's attendees and comments are pages of their
/// own to a guest, and say so to search engines and link previews.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_tab_with_a_page_of_its_own_is_its_canonical_address(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let club = made(
        &app,
        &ana,
        "/api/v1/groups",
        json!({ "display_name": "Club" }),
    )
    .await;
    let mut pages = Vec::new();
    for page in [
        format!("people/{}", ana.profile_id),
        format!("groups/{club}"),
    ] {
        let profile = page.rsplit('/').next().unwrap();
        let tab = made(
            &app,
            &ana,
            &format!("/api/v1/profiles/{profile}/tabs"),
            json!({ "name": "Talks", "kind": "discussions.list" }),
        )
        .await;
        pages.push((format!("/{page}/tabs/{tab}"), format!("/{page}/tabs/{tab}")));
        pages.push((format!("/{page}"), format!("/{page}")));
    }
    let fair = made(
        &app,
        &ana,
        "/api/v1/events",
        json!({
            "title": "Fair", "starts_at": "2032-05-04T18:00:00Z", "timezone": "Europe/Berlin",
            "audience": "public",
        }),
    )
    .await;
    for (path, own) in [
        ("", ""),
        ("/attendees", "/attendees"),
        ("/attendees/", "/attendees"),
        ("/comments", "/comments"),
    ] {
        pages.push((
            format!("/events/{fair}{path}"),
            format!("/events/{fair}{own}"),
        ));
    }
    app.kernel.run_pending().await.unwrap();
    let site = &app.state().config().http.public_url;
    let site = site.trim_end_matches('/');
    for (path, own) in pages {
        let page = guest(&app, &path).await;
        assert!(!page.is_shell(), "{path}: {}", page.body);
        for part in [
            format!("<link rel=\"canonical\" href=\"{site}{own}\">"),
            format!("<meta property=\"og:url\" content=\"{site}{own}\">"),
        ] {
            assert!(page.body.contains(&part), "{path}: {part}: {}", page.body);
        }
    }
    // A tab that isn't there has no page, and so no address.
    let gone = guest(&app, &format!("/groups/{club}/tabs/7")).await;
    assert!(gone.is_shell(), "{}", gone.body);
}

fn jpeg() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(16, 12, image::Rgb([200, 100, 50]));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)
        .unwrap();
    bytes
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_previews_picture_stays_put_while_guests_may_see_it(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let cover = async || {
        let reply = app.upload(&ana.auth, "cover.jpg", &jpeg()).await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        reply.body["id"].as_str().unwrap().to_owned()
    };
    let with_cover = async |media: &str, audience: &str| {
        let reply = app
            .post(
                "/api/v1/posts",
                &ana.auth,
                json!({ "title": "Covered", "body_html": "<p>x</p>", "audience": audience, "cover_media_id": media }),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
        reply.body["id"].as_str().unwrap().to_owned()
    };
    let public = cover().await;
    let id = with_cover(&public, "public").await;
    let private = cover().await;
    with_cover(&private, "friends").await;
    app.kernel.run_pending().await.unwrap();

    // The page names a picture that isn't signed, so it outlives the
    // signature a link preview would otherwise keep.
    let page = guest(&app, &format!("/posts/{id}")).await;
    let origin = app
        .state()
        .config()
        .http
        .public_url
        .trim_end_matches('/')
        .to_owned();
    let image = format!("<meta property=\"og:image\" content=\"{origin}/og/{public}\">");
    assert!(page.body.contains(&image), "{}", page.body);
    assert!(
        page.body
            .contains("<meta name=\"twitter:card\" content=\"summary_large_image\">")
    );
    // A picture of the page has no size of the icon's.
    assert!(!page.body.contains("og:image:width"), "{}", page.body);

    let answer = guest(&app, &format!("/og/{public}")).await;
    assert_eq!(answer.status, StatusCode::FOUND);
    let location = answer.header("location").unwrap();
    assert!(location.contains("/api/v1/files/"), "{location}");
    assert!(location.contains("&signature="), "{location}");
    assert_eq!(
        answer.header("cache-tag"),
        Some(format!("content:{id},site").as_str())
    );
    assert!(
        answer
            .header("cache-control")
            .unwrap()
            .starts_with("public, max-age=")
    );
    // The picture of an item guests may not see, or of nothing: none.
    for path in [format!("/og/{private}"), "/og/1".to_owned()] {
        let answer = guest(&app, &path).await;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{path}");
        assert!(answer.header("location").is_none());
    }
}

async fn app_with(pool: &PgPool, web: Value) -> TestApp {
    TestApp::with_modules(pool, una_server::standard_modules(), |config| {
        let mut section = json!({ "dir": fixture() });
        for (key, value) in web.as_object().unwrap() {
            section[key] = value.clone();
        }
        config.sections.insert("web".into(), section);
    })
    .await
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn every_page_carries_the_pages_the_app_answers_for_members(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let public = post(&app, &ana, "For everyone", "public").await;
    let cookie = browser(&app, "bob").await;
    let rendered = guest(&app, &format!("/posts/{public}")).await;
    assert!(rendered.body.contains("una-page"));
    let shell = guest(&app, "/notifications").await;
    assert!(shell.is_shell());
    let theirs = send(&app, "/elsewhere", &[("cookie", &cookie)]).await;
    assert!(theirs.body.contains("una-first"));
    let mut tags = Vec::new();
    for page in [&rendered, &shell, &theirs] {
        let gate = page.data("una-web");
        let routes: Vec<&str> = gate["member_routes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.as_str().unwrap())
            .collect();
        assert_eq!(routes, una_web::MEMBER_ROUTES);
        assert_eq!(gate["neo_url"], "");
        // Before the page's own data: the app reads the list first.
        assert_eq!(page.body.matches("id=\"una-web\"").count(), 1);
        tags.push(page.header("etag").map(str::to_owned));
    }
    // With no other client nobody is sent anywhere: a member at an address
    // outside the list gets the app, which says so.
    assert_no_page(&theirs, "/elsewhere");
    assert!(theirs.header("location").is_none());
    // The shell's tag is of what it carries: another list, another tag.
    let other = app_with(&pool, json!({ "member_routes": ["/"] })).await;
    let narrowed = guest(&other, "/notifications").await;
    assert_eq!(narrowed.data("una-web")["member_routes"], json!(["/"]));
    assert_ne!(narrowed.header("etag").map(str::to_owned), tags[1]);
    let held = send(
        &app,
        "/notifications",
        &[("if-none-match", tags[1].as_deref().unwrap())],
    )
    .await;
    assert_eq!(held.status, StatusCode::NOT_MODIFIED);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_outside_the_apps_pages_is_sent_to_the_other_client(pool: PgPool) {
    let app = app_with(&pool, json!({ "neo_url": "https://neo.example/" })).await;
    let ana = app.member("ana").await;
    let public = post(&app, &ana, "For everyone", "public").await;
    let cookie = browser(&app, "bob").await;
    let member = [("cookie", cookie.as_str())];

    for (asked, to) in [
        ("/groups/12/files", "https://neo.example/groups/12/files"),
        ("/people/7/photos", "https://neo.example/people/7/photos"),
        (
            "/elsewhere?tab=email&x=a%20b",
            "https://neo.example/elsewhere?tab=email&x=a%20b",
        ),
        ("/organizations", "https://neo.example/organizations"),
        ("/posts/12/edit/x", "https://neo.example/posts/12/edit/x"),
        ("/register", "https://neo.example/register"),
        // Nothing in a path names another host.
        ("//evil.example/x", "https://neo.example//evil.example/x"),
        ("/@evil.example", "https://neo.example/@evil.example"),
        (
            "/%2F%2Fevil.example",
            "https://neo.example/%2F%2Fevil.example",
        ),
    ] {
        let answer = send(&app, asked, &member).await;
        assert_eq!(answer.status, StatusCode::FOUND, "{asked}");
        assert_eq!(answer.header("location"), Some(to), "{asked}");
        assert_eq!(answer.header("cache-control"), Some("private, no-store"));
        assert_eq!(answer.header("vary"), Some("cookie"));
        assert!(answer.body.is_empty(), "{asked}");
    }
    // The pages the app answers, and its own, stay.
    for path in [
        "/".to_owned(),
        "/updates".to_owned(),
        format!("/posts/{public}"),
        format!("/posts/{public}/edit"),
        "/posts/new".to_owned(),
        "/posts".to_owned(),
        "/events".to_owned(),
        "/feed-posts/1".to_owned(),
        "/people/1".to_owned(),
        "/people/1/followers".to_owned(),
        "/people".to_owned(),
        "/groups".to_owned(),
        "/groups/1/members".to_owned(),
        "/sign-in".to_owned(),
        "/studio".to_owned(),
        "/studio/roles".to_owned(),
        "/recover-account".to_owned(),
        "/sign-up".to_owned(),
        "/forgot-password".to_owned(),
        "/reset-password?token=x".to_owned(),
        "/verify-email?token=x".to_owned(),
        "/auth/callback/e2e?code=1".to_owned(),
    ] {
        let answer = send(&app, &path, &member).await;
        assert_ne!(answer.status, StatusCode::FOUND, "{path}");
        assert!(answer.header("location").is_none(), "{path}");
        assert_eq!(
            answer.data("una-web")["neo_url"],
            "https://neo.example",
            "{path}"
        );
    }
    // Guests keep their pages, with or without a cookie that was a session.
    for headers in [vec![], vec![("cookie", "una_session=nope; una_csrf=x")]] {
        for path in ["/people", "/notifications", &format!("/posts/{public}")] {
            let answer = send(&app, path, &headers).await;
            assert_eq!(answer.status, StatusCode::OK, "{path}");
            assert!(answer.header("location").is_none(), "{path}");
        }
        assert!(
            guest(&app, "/people")
                .await
                .header("cache-control")
                .is_some()
        );
    }
    // What the server answers itself isn't a page: files, the API, what
    // search engines read.
    for path in [
        "/assets/nope.js",
        "/favicon.ico",
        "/robots.txt",
        "/api/v1/nothing",
    ] {
        let answer = send(&app, path, &member).await;
        assert!(answer.header("location").is_none(), "{path}");
    }
    // Another method is the API's 404, as before.
    let request = Request::post("/elsewhere")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    // A HEAD is answered as its GET.
    let request = Request::builder()
        .method(Method::HEAD)
        .uri("/elsewhere")
        .header("cookie", &cookie)
        .body(Body::empty())
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FOUND);
}

/// Where the app answers the messenger: a guest on one of its addresses
/// signs in first and comes back, a member gets the app, and the old
/// addresses (NEO's and the emails' `/messenger…`) lead to theirs. Where
/// it doesn't, nothing of that happens.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_messengers_addresses_are_a_members(pool: PgPool) {
    let routes = json!(["/", "/messages", "/messages/new", "/messages/{id}"]);
    let app = app_with(&pool, json!({ "member_routes": routes })).await;
    let cookie = browser(&app, "bob").await;
    let member = [("cookie", cookie.as_str())];

    for (asked, to) in [
        ("/messages", "/sign-in?next=%2Fmessages"),
        ("/messages/12", "/sign-in?next=%2Fmessages%2F12"),
        (
            "/messages/new?to=12",
            "/sign-in?next=%2Fmessages%2Fnew%3Fto%3D12",
        ),
    ] {
        let answer = guest(&app, asked).await;
        assert_eq!(answer.status, StatusCode::FOUND, "{asked}");
        assert_eq!(answer.header("location"), Some(to), "{asked}");
        assert_eq!(answer.header("cache-control"), Some("private, no-store"));
        assert_eq!(answer.header("vary"), Some("cookie"));
    }
    for path in ["/messages", "/messages/12", "/messages/new?to=12"] {
        let answer = send(&app, path, &member).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert!(answer.body.contains("una-first"), "{path}");
    }
    for (asked, to) in [
        ("/messenger", "/messages"),
        ("/messenger/inbox/34", "/messages/34"),
        ("/messenger?profile_id=7", "/messages/new?to=7"),
        ("/messenger/saved", "/messages/saved"),
    ] {
        for headers in [vec![], member.to_vec()] {
            let answer = send(&app, asked, &headers).await;
            assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY, "{asked}");
            assert_eq!(answer.header("location"), Some(to), "{asked}");
        }
    }

    // A site whose members' messenger is elsewhere keeps its addresses.
    let elsewhere = app_with(&pool, json!({ "member_routes": ["/"] })).await;
    for (path, status) in [
        ("/messages", StatusCode::OK),
        ("/messenger/inbox/34", StatusCode::NOT_FOUND),
    ] {
        let answer = guest(&elsewhere, path).await;
        assert_eq!(answer.status, status, "{path}");
        assert!(answer.header("location").is_none(), "{path}");
    }
}

/// Where the app answers settings' sections (stages 4k and 4l list them): a
/// guest on one of their addresses, or on `/confirm`, signs in first and
/// comes back, a member gets the app, and NEO's pages lead to the sections
/// their jobs went to. By default every section is the app's, and
/// `/confirm`; an address that isn't a section is left alone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_settings_addresses_are_a_members(pool: PgPool) {
    let routes = json!([
        "/",
        "/settings",
        "/settings/security",
        "/settings/profiles/new",
        "/settings/data",
        "/settings/notifications",
        "/confirm",
    ]);
    let app = app_with(&pool, json!({ "member_routes": routes })).await;
    let cookie = browser(&app, "bob").await;
    let member = [("cookie", cookie.as_str())];

    for (asked, to) in [
        ("/settings", "/sign-in?next=%2Fsettings"),
        ("/settings/security", "/sign-in?next=%2Fsettings%2Fsecurity"),
        (
            "/settings/profiles/new",
            "/sign-in?next=%2Fsettings%2Fprofiles%2Fnew",
        ),
        (
            "/confirm?token=abc",
            "/sign-in?next=%2Fconfirm%3Ftoken%3Dabc",
        ),
    ] {
        let answer = guest(&app, asked).await;
        assert_eq!(answer.status, StatusCode::FOUND, "{asked}");
        assert_eq!(answer.header("location"), Some(to), "{asked}");
        assert_eq!(answer.header("cache-control"), Some("private, no-store"));
        assert_eq!(answer.header("vary"), Some("cookie"));
    }
    // A group's threads and a message's own address, by the default list.
    let threads = app_with(&pool, json!({})).await;
    for (asked, to) in [
        ("/groups/1/threads", "/sign-in?next=%2Fgroups%2F1%2Fthreads"),
        (
            "/groups/1/threads/2/3",
            "/sign-in?next=%2Fgroups%2F1%2Fthreads%2F2%2F3",
        ),
        ("/threads", "/sign-in?next=%2Fthreads"),
        ("/threads/3", "/sign-in?next=%2Fthreads%2F3"),
    ] {
        let answer = guest(&threads, asked).await;
        assert_eq!(answer.status, StatusCode::FOUND, "{asked}");
        assert_eq!(answer.header("location"), Some(to), "{asked}");
        let answer = send(&threads, asked, &member).await;
        assert_eq!(answer.status, StatusCode::OK, "{asked}");
    }
    for path in ["/settings", "/settings/security", "/confirm?token=abc"] {
        let answer = send(&app, path, &member).await;
        assert_eq!(answer.status, StatusCode::OK, "{path}");
        assert!(answer.body.contains("una-first"), "{path}");
    }
    for (asked, to) in [
        ("/settings/password", "/settings/security"),
        ("/settings/sessions", "/settings/security"),
        ("/settings/delete", "/settings/data"),
    ] {
        for headers in [vec![], member.to_vec()] {
            let answer = send(&app, asked, &headers).await;
            assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY, "{asked}");
            assert_eq!(answer.header("location"), Some(to), "{asked}");
        }
    }

    // The default list: a guest on any section's address signs in first,
    // and NEO's password, sessions and deletion pages lead to the sections
    // their jobs went to; an address that isn't a section is left as it was.
    let default = app_with(&pool, json!({})).await;
    for (asked, to) in [
        ("/settings", "/sign-in?next=%2Fsettings"),
        ("/settings/account", "/sign-in?next=%2Fsettings%2Faccount"),
        ("/settings/security", "/sign-in?next=%2Fsettings%2Fsecurity"),
        ("/settings/profiles", "/sign-in?next=%2Fsettings%2Fprofiles"),
        (
            "/settings/profiles/new",
            "/sign-in?next=%2Fsettings%2Fprofiles%2Fnew",
        ),
        ("/settings/data", "/sign-in?next=%2Fsettings%2Fdata"),
        ("/settings/privacy", "/sign-in?next=%2Fsettings%2Fprivacy"),
        (
            "/settings/notifications",
            "/sign-in?next=%2Fsettings%2Fnotifications",
        ),
        ("/settings/blocked", "/sign-in?next=%2Fsettings%2Fblocked"),
        ("/settings/payments", "/sign-in?next=%2Fsettings%2Fpayments"),
        // Payments' pages; a buyer back from paying whose session ended
        // meanwhile comes to their order all the same.
        ("/payments/roles", "/sign-in?next=%2Fpayments%2Froles"),
        (
            "/payments/orders/7",
            "/sign-in?next=%2Fpayments%2Forders%2F7",
        ),
        (
            "/payments/orders/7?cancelled=1",
            "/sign-in?next=%2Fpayments%2Forders%2F7%3Fcancelled%3D1",
        ),
        (
            "/confirm?token=abc",
            "/sign-in?next=%2Fconfirm%3Ftoken%3Dabc",
        ),
    ] {
        let answer = guest(&default, asked).await;
        assert_eq!(answer.status, StatusCode::FOUND, "{asked}");
        assert_eq!(answer.header("location"), Some(to), "{asked}");
    }
    for (asked, to) in [
        ("/settings/password", "/settings/security"),
        ("/settings/sessions", "/settings/security"),
        ("/settings/delete", "/settings/data"),
    ] {
        let answer = guest(&default, asked).await;
        assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY, "{asked}");
        assert_eq!(answer.header("location"), Some(to), "{asked}");
    }
    for path in [
        "/settings/whatever",
        "/settings/profiles/12",
        "/payments",
        "/payments/orders/7/x",
    ] {
        let answer = guest(&default, path).await;
        assert!(answer.header("location").is_none(), "{path}");
    }
}

/// The layout's sign-up and sign-in pages, which an invitation's email
/// names (`/register?invite=`), are the app's own: whoever opens one is
/// sent there, with the invitation still in the address.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_invitations_link_leads_to_the_apps_sign_up(pool: PgPool) {
    let app = app(&pool).await;
    let cookie = browser(&app, "bob").await;
    let member = [("cookie", cookie.as_str())];
    for (asked, to) in [
        ("/register", "/sign-up"),
        ("/register/", "/sign-up"),
        ("/register?invite=a-B_9", "/sign-up?invite=a-B_9"),
        ("/login?next=%2Fposts", "/sign-in?next=%2Fposts"),
    ] {
        for headers in [vec![], member.to_vec()] {
            let answer = send(&app, asked, &headers).await;
            assert_eq!(answer.status, StatusCode::MOVED_PERMANENTLY, "{asked}");
            assert_eq!(answer.header("location"), Some(to), "{asked}");
        }
    }
    for path in ["/registered", "/register/x"] {
        assert!(guest(&app, path).await.header("location").is_none());
    }
}

/// The forms open to guests are on their pages before the app starts: the
/// one that asks for an invitation, the one that writes to the site, and, on
/// an address with no token in it, that the unsubscribe link isn't good. With a token the app draws
/// the page.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_guest_asks_for_an_invitation_writes_to_the_site_and_unsubscribes(pool: PgPool) {
    let app = app(&pool).await;
    let page = guest(&app, "/request-invite").await;
    assert_eq!(page.status, StatusCode::OK);
    for part in [
        r#"<h1 class="block-title">Request an invitation</h1>"#,
        r#"data-ui="request-invite-form""#,
        r#"name="name""#,
        r#"name="email""#,
        r#"<textarea"#,
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    let page = guest(&app, "/contact").await;
    assert_eq!(page.status, StatusCode::OK);
    for part in [
        r#"<h1 class="block-title">Contact us</h1>"#,
        r#"<form class="stack" method="post" action="/contact" data-ui="contact-form">"#,
        r#"<span class="ui-label">Your name</span><input class="ui-input" name="name" autocomplete="name" maxlength="150" required>"#,
        r#"<span class="ui-label">Your email</span><input class="ui-input" name="email" type="email" autocomplete="email" required>"#,
        r#"<span class="ui-label">Message subject</span><input class="ui-input" name="subject" maxlength="250" required>"#,
        r#"<span class="ui-label">Message text</span><textarea class="ui-input" name="body" rows="8" maxlength="5000" required></textarea>"#,
        r#"data-ui="contact-send">Send</button>"#,
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    // A site that keeps the form from guests says so before they write.
    let taken = una_acl::Grant {
        allowed: false,
        quota: None,
    };
    app.state()
        .ext::<una_acl::Acl>()
        .set_grant(app.state().db(), "guest", "contact.send", Some(taken))
        .await
        .unwrap();
    app.sync().await;
    let page = guest(&app, "/contact").await;
    let denied =
        r#"<p class="muted" data-ui="form-denied">You don&#39;t have permission to do that.</p>"#;
    assert!(page.body.contains(denied), "{}", page.body);
    assert!(!page.body.contains("contact-form"), "{}", page.body);
    let page = guest(&app, "/unsubscribe").await;
    assert_eq!(page.status, StatusCode::OK);
    for part in [
        r#"<h1 class="block-title">Unsubscribe</h1>"#,
        "This link is invalid or has expired.",
    ] {
        assert!(page.body.contains(part), "{part}: {}", page.body);
    }
    let token = "A".repeat(34);
    let page = guest(&app, &format!("/unsubscribe?token={token}")).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.is_shell(), "{}", page.body);
}

/// Pages are a guest's, who is in the site's own workspace: what is in
/// another has no page, no preview, no redirect and no line in a sitemap.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_is_in_another_workspace_has_no_page(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bea = app.member_elsewhere("bea").await;
    let mut asked = Vec::new();
    for who in [&ana, &bea] {
        let post = post(&app, who, "Words", "public").await;
        let group = app.group_by(who).create().await.id;
        let profile = who.profile_id;
        asked.push([
            format!("/posts/{post}"),
            format!("/people/{profile}"),
            format!("/profiles/{profile}"),
            format!("/groups/{group}"),
        ]);
    }
    let missing = Id::from_raw(7);
    for ((here, there), nothing) in asked[0].iter().zip(&asked[1]).zip([
        format!("/posts/{missing}"),
        format!("/people/{missing}"),
        format!("/profiles/{missing}"),
        format!("/groups/{missing}"),
    ]) {
        let (here, there) = (guest(&app, here).await, guest(&app, there).await);
        let nothing = guest(&app, &nothing).await;
        assert!(!here.is_shell(), "{}", here.status);
        assert_eq!(there.status, nothing.status, "{}", there.body);
        assert_eq!(there.header("location"), nothing.header("location"));
        assert_eq!(there.is_shell(), nothing.is_shell());
        assert!(!there.body.contains("Words"), "{}", there.body);
    }
    for handle in ["/@bea", "/@nobody"] {
        let answer = guest(&app, handle).await;
        assert_eq!(answer.header("location"), None, "{handle}");
    }
    let index = guest(&app, "/sitemap.xml").await;
    let mut listed = Vec::new();
    for map in locs(&app, &index.body) {
        listed.extend(locs(&app, &guest(&app, &map).await.body));
    }
    assert!(listed.contains(&asked[0][0]), "{listed:?}");
    for there in &asked[1] {
        assert!(!listed.contains(there), "{there}");
    }
}
