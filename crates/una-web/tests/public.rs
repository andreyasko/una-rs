//! Pages for guests, rendered by una-rs (docs/web-public.md): every
//! module of the `una` binary, the small build in `tests/fixture/dist`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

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
use una_web::{Cdn, DrainPurges, Purger, WebSettings};

const SHELL: &str = include_str!("fixture/dist/index.html");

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
        self.body == SHELL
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
        Some(format!("content:{id},profile:{}", ana.profile_id).as_str())
    );
    assert!(page.header("etag").unwrap().starts_with("W/\"p-"));
    assert!(page.header("content-security-policy").is_some());
    // The markup: the post, escaped, its sanitized body, the comment.
    assert!(
        page.body.contains("<h1>A first &lt;post&gt;</h1>"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("<div class=\"body\"><p>Hello <b>there</b></p></div>")
    );
    assert!(page.body.contains("Nice &lt;/script&gt;"));
    assert!(page.body.contains("href=\"/profiles/"));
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
    // The data the app starts from, which can't close its element.
    let data = page.data("una-page");
    assert_eq!(data["path"], format!("/posts/{id}"));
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
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn what_a_guest_cant_see_answers_the_shell(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let friends = post(&app, &ana, "Friends only", "friends").await;
    let members = post(&app, &ana, "Members only", "members").await;
    for path in [
        format!("/posts/{friends}"),
        format!("/posts/{members}"),
        "/posts/1".to_owned(),
        "/posts/not-an-id".to_owned(),
        "/settings".to_owned(),
        "/nowhere/at/all".to_owned(),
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
    let profile = guest(&app, &format!("/profiles/{}", bo.profile_id)).await;
    assert!(!profile.is_shell());
    assert!(profile.body.contains("<h1>bob</h1>"));
    let reply = app
        .patch(
            &format!("/api/v1/profiles/{}", bo.profile_id),
            &bo.auth,
            json!({ "visible_to": "members" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(
        guest(&app, &format!("/profiles/{}", bo.profile_id))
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

    for path in ["/settings".to_owned(), format!("/posts/{friends}")] {
        let page = send(&app, &path, &[("cookie", &cookie)]).await;
        assert_eq!(page.status, StatusCode::OK);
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
        // The page as they see it: the settings, a post they may not see.
        assert!(first["page"]["uri"].as_str().is_some(), "{first}");
        assert!(!page.body.contains("una-page"));
    }
    let post = send(&app, &format!("/posts/{friends}"), &[("cookie", &cookie)]).await;
    let block = &post.data("una-first")["page"]["cells"][0]["blocks"][0];
    assert_eq!(block["error"]["status"], 404, "{block}");
    // The app's own pages carry who is signed in and no page.
    let home = send(&app, "/sign-in", &[("cookie", &cookie)]).await;
    assert!(home.data("una-first")["page"].is_null());
    // A session that isn't one any more: the plain shell.
    let stale = send(&app, "/settings", &[("cookie", "una_session=nope")]).await;
    assert!(stale.is_shell());
    // A guest's shell carries nothing.
    assert!(guest(&app, "/settings").await.is_shell());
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
            format!("/profiles/{}", ana.profile_id),
            "<h1>ana</h1>".to_owned(),
        ),
        (format!("/groups/{group}"), "<h1>Makers</h1>".to_owned()),
        ("/groups".to_owned(), format!("href=\"/groups/{group}\"")),
        (
            "/people".to_owned(),
            format!("href=\"/profiles/{}\"", ana.profile_id),
        ),
        ("/updates".to_owned(), "<p>Fed</p>".to_owned()),
        (format!("/feed-posts/{feed_post}"), "<p>Fed</p>".to_owned()),
        ("/".to_owned(), "class=\"splash\"".to_owned()),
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
        let theirs = send(&app, &path, &[("cookie", &cookie)]).await;
        assert_eq!(theirs.body, page.body, "{path}: a member's page differs");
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

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn changes_purge_their_tags_once(pool: PgPool) {
    let app = app(&pool).await;
    let cdn = Arc::new(FakeCdn::default());
    app.state()
        .ext::<Cdn>()
        .set_purger(Some(cdn.clone() as Arc<dyn Purger>));
    let ana = app.member("ana").await;
    let id = post(&app, &ana, "Before", "public").await;
    app.kernel.run_pending().await.unwrap();
    DrainPurges.run(app.state().clone()).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    cdn.calls.lock().unwrap().clear();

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
    // Each event once: the one the post's creation made, and this one.
    let sent: i64 = sqlx::query_scalar("SELECT count(*) FROM web_purges_sent")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(sent, 2);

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

    // Without a CDN the queue is drained and nothing is sent.
    app.state().ext::<Cdn>().set_purger(None);
    DrainPurges.run(app.state().clone()).await.unwrap();
    app.kernel.run_pending().await.unwrap();
    assert!(queued(&pool).await.is_empty());
    assert!(cdn.calls.lock().unwrap().is_empty());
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

    let index = guest(&app, "/sitemap.xml").await;
    assert_eq!(index.status, StatusCode::OK);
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
        let page = guest(&app, sitemap).await;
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
        profiles.contains(&format!("/profiles/{}", ana.profile_id)),
        "{profiles:?}"
    );
    assert!(!profiles.contains(&format!("/profiles/{}", bo.profile_id)));
    assert!(!profiles.iter().any(|p| p.contains(&secret)));
    assert_eq!(
        locs(&app, &guest(&app, "/sitemaps/pages.xml").await.body),
        ["/"]
    );
    // A sitemap the index doesn't name isn't one.
    let other = format!("/sitemaps/content/{}.xml", shown[1].get() + 1);
    assert_eq!(guest(&app, &other).await.status, StatusCode::NOT_FOUND);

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
            format!("/profiles/{}", ana.profile_id),
        ),
        ("/page/view-group-profile?id=7", format!("/groups/{group}")),
        (
            "/view-persons-profile/ana",
            format!("/profiles/{}", ana.profile_id),
        ),
        (
            "/view-persons-profile/ANA",
            format!("/profiles/{}", ana.profile_id),
        ),
        ("/posts-home", "/posts".to_owned()),
        ("/page.php?i=persons-home", "/people".to_owned()),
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
        assert_eq!(answer.status, StatusCode::OK, "{old}");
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
