//! Which pages the Solid app answers for signed-in members, and where a
//! member on any other page goes (docs/web-member.md, "The gate").
//!
//! `[web] member_routes` is the list, in the layout's pattern syntax
//! (`/posts/{id}`), and `[web] neo_url` the other web client. The list has
//! one source, the configuration: every HTML answer carries it
//! (`<script type="application/json" id="una-web">`), so the app learns it
//! with the page and asks nothing; and the server reads the same list to
//! send a member's browser straight to the other client, when there is
//! one, without loading the app first.
//!
//! The same data says where each type of profile has its pages
//! (`profile_paths`, the first segment of their paths by kind:
//! `"person": "people"`), so the app writes a profile's address as the
//! server does (`una_kernel::ProfileTypes`) for types modules add too.
//!
//! Guests are never sent anywhere: their pages are the ones una-rs renders
//! (docs/web-public.md). Nor is anyone on the app's own pages (sign-in,
//! Studio), which the list doesn't name.
//!
//! The redirect is the operator's address with the request's path, and its
//! query, after it. Nothing in the request can name another host: a path
//! starts with `/`, and the address is refused at startup unless it is an
//! `http` or `https` origin, with a path at most.

use std::collections::BTreeMap;

use anyhow::{Context as _, bail};
use serde_json::json;
use una_kernel::ProfileTypes;
use una_kernel::outbound::Url;

use crate::WebConfig;
use crate::embed::json_script;

/// The element id of the gate's data in every HTML answer.
pub const WEB_DATA: &str = "una-web";

/// The app's own pages, which no list gates: the routes `web/src/main.tsx`
/// names besides the home, the catch-all and the members' pages with a
/// route of their own (which the list gates as it gates the catch-all's).
/// A path is one when it is one of these or under one.
pub(crate) const OWN: &[&str] = &[
    "/sign-in",
    "/auth/callback",
    "/recover-account",
    "/sign-up",
    "/forgot-password",
    "/reset-password",
    "/verify-email",
    "/studio",
    "/ui",
];

/// Those of [`OWN`] with pages of their own under them: the entry's routes
/// `/studio/*area`.
const OWN_UNDER: &[&str] = &["/auth/callback", "/studio", "/ui"];

/// The most patterns a list holds: every request with a session walks it.
const MAX_ROUTES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Any,
}

/// `[web] member_routes` and `neo_url`, checked.
#[derive(Debug, Clone)]
pub(crate) struct Gate {
    patterns: Vec<String>,
    routes: Vec<Vec<Segment>>,
    /// The pages the app is built with ([`crate::MEMBER_ROUTES`]).
    built: Vec<Vec<Segment>>,
    /// The other client's address, without a trailing `/`; empty for none.
    neo_url: String,
    /// The first segment of each type of profile's pages, by kind.
    profile_paths: BTreeMap<&'static str, &'static str>,
}

impl Gate {
    pub(crate) fn new(config: &WebConfig, profiles: &ProfileTypes) -> anyhow::Result<Self> {
        if config.member_routes.len() > MAX_ROUTES {
            bail!("[web] member_routes holds at most {MAX_ROUTES} patterns");
        }
        let routes = config
            .member_routes
            .iter()
            .map(|p| parse(p).with_context(|| format!("[web] member_routes: {p:?}")))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let built = crate::MEMBER_ROUTES
            .iter()
            .map(|p| parse(p))
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok(Self {
            built,
            patterns: config.member_routes.clone(),
            routes,
            neo_url: neo_url(&config.neo_url).context("[web] neo_url")?,
            profile_paths: profiles.all().iter().map(|t| (t.kind, t.segment)).collect(),
        })
    }

    /// Whether the app answers `path` for a member: it matches a pattern,
    /// or is one of the app's own pages.
    pub(crate) fn answers(&self, path: &str) -> bool {
        if OWN.iter().any(|own| {
            path.strip_prefix(own)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        }) {
            return true;
        }
        let asked = segments(path);
        self.routes.iter().any(|route| {
            route.len() == asked.len()
                && route.iter().zip(&asked).all(|(want, got)| match want {
                    Segment::Literal(text) => text == got,
                    Segment::Any => !got.is_empty(),
                })
        })
    }

    /// Whether the app may have a page of its own at `path`, one the layout
    /// has none for: one of its own pages, or a member's (the messenger, a
    /// group's invite link). An address the layout has no page for is a
    /// `404` anywhere else. `{id}` is a number here, as it is in every
    /// address the app draws without the layout (`web/scripts/test-member.mjs`),
    /// so `/people/nobody/about` isn't one.
    pub(crate) fn may_draw(&self, path: &str) -> bool {
        let page = path.strip_suffix('/').unwrap_or(path);
        if OWN.contains(&page)
            || OWN_UNDER.iter().any(|own| {
                path.strip_prefix(own)
                    .is_some_and(|rest| rest.starts_with('/'))
            })
        {
            return true;
        }
        let asked = segments(path);
        // The default list too: a site that lists fewer pages still has the
        // app that draws the others.
        self.routes.iter().chain(&self.built).any(|route| {
            route.len() == asked.len()
                && route.iter().zip(&asked).all(|(want, got)| match want {
                    Segment::Literal(text) => text == got,
                    Segment::Any => !got.is_empty() && got.bytes().all(|b| b.is_ascii_digit()),
                })
        })
    }

    /// Where a member asking for `path` is sent instead: the other client,
    /// at the same path and query. `None` when the app answers the path,
    /// or there is no other client.
    pub(crate) fn elsewhere(&self, path: &str, query: Option<&str>) -> Option<String> {
        if self.neo_url.is_empty() || !path.starts_with('/') || self.answers(path) {
            return None;
        }
        Some(match query.filter(|q| !q.is_empty()) {
            Some(query) => format!("{}{path}?{query}", self.neo_url),
            None => format!("{}{path}", self.neo_url),
        })
    }

    /// The list as every HTML answer carries it.
    pub(crate) fn script(&self) -> anyhow::Result<String> {
        json_script(
            WEB_DATA,
            &json!({
                "member_routes": self.patterns,
                "neo_url": self.neo_url,
                "profile_paths": self.profile_paths,
            }),
        )
    }
}

/// A path's segments, a trailing `/` aside: `/` has none.
fn segments(path: &str) -> Vec<&str> {
    let path = path.strip_prefix('/').unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').collect()
    }
}

fn parse(pattern: &str) -> anyhow::Result<Vec<Segment>> {
    if !pattern.starts_with('/') {
        bail!("a pattern starts with /");
    }
    if pattern
        .chars()
        .any(|c| c == '?' || c == '#' || c.is_whitespace() || c.is_control())
    {
        bail!("a pattern is a path: no query, fragment or spaces");
    }
    segments(pattern)
        .into_iter()
        .map(|segment| {
            let named = segment
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'));
            match named {
                Some(name)
                    if !name.is_empty()
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
                {
                    Ok(Segment::Any)
                }
                None if !segment.is_empty() && !segment.contains(['{', '}']) => {
                    Ok(Segment::Literal(segment.to_owned()))
                }
                _ => bail!("a segment is text or {{name}}"),
            }
        })
        .collect()
}

/// The other client's address as redirects use it: an `http` or `https`
/// address with a host, no sign-in, query or fragment, and no trailing `/`.
fn neo_url(configured: &str) -> anyhow::Result<String> {
    let configured = configured.trim();
    if configured.is_empty() {
        return Ok(String::new());
    }
    let url = Url::parse(configured).context("not an address")?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none_or(str::is_empty) {
        bail!("must be an http or https address");
    }
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        bail!("takes no sign-in, query or fragment");
    }
    // As the parser wrote it: a host in another spelling, or a `\`, is
    // what a browser would make of it, not what was typed.
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    fn gate(routes: &[&str], neo: &str) -> anyhow::Result<Gate> {
        Gate::new(
            &WebConfig {
                member_routes: routes.iter().map(|r| (*r).to_owned()).collect(),
                neo_url: neo.to_owned(),
                ..WebConfig::default()
            },
            &ProfileTypes::default(),
        )
    }

    #[derive(Deserialize)]
    struct Case {
        routes: Vec<String>,
        path: String,
        answers: bool,
    }

    /// The cases the app's own matcher is held to (`web/scripts/test-member.mjs`).
    #[test]
    fn the_server_and_the_app_match_paths_alike() {
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../web/scripts/fixtures/member-routes.json"
        ))
        .unwrap();
        assert!(cases.len() > 20);
        for case in cases {
            let routes: Vec<&str> = case.routes.iter().map(String::as_str).collect();
            assert_eq!(
                gate(&routes, "").unwrap().answers(&case.path),
                case.answers,
                "{:?} {}",
                case.routes,
                case.path
            );
        }
    }

    #[test]
    fn the_apps_own_pages_are_the_routes_its_entry_names() {
        let entry = include_str!("../../../web/src/main.tsx");
        for own in OWN {
            assert!(
                entry.contains(&format!("path: '{own}'"))
                    || entry.contains(&format!("path: '{own}/*")),
                "{own} isn't a route of web/src/main.tsx"
            );
            assert_eq!(
                entry.contains(&format!("path: '{own}/*")),
                OWN_UNDER.contains(own),
                "{own}: OWN_UNDER has the routes with pages under them"
            );
        }
        // Every other route is the home, the catch-all, or a member's page,
        // which the default list names: a page the app answers for members
        // and the list leaves out would send them away from it.
        let mut members = 0;
        for route in entry.split("{ path: '").skip(1) {
            let path = route.split('\'').next().unwrap();
            let own = OWN.iter().any(|own| {
                path.strip_prefix(own)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            });
            if own || path == "/" || path == "*path" {
                continue;
            }
            assert!(
                crate::MEMBER_ROUTES.contains(&path),
                "{path} is a route of web/src/main.tsx that MEMBER_ROUTES doesn't name"
            );
            members += 1;
        }
        assert_eq!(
            members, 1,
            "notifications (settings go through the catch-all)"
        );
        let routes = entry.matches("{ path: '").count();
        // The home, the catch-all, the own pages (Studio and /ui each twice) and the members'.
        assert_eq!(
            routes,
            OWN.len() + 4 + members,
            "a route the gate doesn't know"
        );
    }

    #[test]
    fn the_default_list_is_what_the_app_builds() {
        let gate = Gate::new(
            &WebConfig::default(),
            &crate::public::render::builtin_types(),
        )
        .unwrap();
        for path in [
            "/",
            "/home",
            "/feed",
            "/dashboard",
            "/updates",
            "/people",
            "/people/12",
            "/people/12/about",
            "/people/12/friends/",
            "/organizations/12",
            "/organizations/12/content",
            "/groups/12/",
            "/groups",
            "/groups/new",
            "/groups/12/members",
            "/groups/12/edit",
            "/groups/12/join",
            "/groups/12/threads",
            "/groups/12/threads/34",
            "/groups/12/threads/34/56",
            "/threads",
            "/threads/new",
            "/threads/56",
            "/feed-posts/7",
            "/posts",
            "/posts/7",
            "/posts/popular",
            "/discussions/popular",
            "/photos",
            "/videos",
            "/files",
            "/albums",
            "/events",
            "/events/past",
            "/events/7",
            "/notifications",
            "/settings",
            "/settings/",
            "/settings/account",
            "/settings/security",
            "/settings/profiles",
            "/settings/profiles/new",
            "/settings/data",
            "/settings/privacy",
            "/settings/notifications",
            "/settings/blocked",
            "/settings/payments",
            "/payments/roles",
            "/payments/orders/7",
            "/confirm",
            "/messages",
            "/messages/new",
            "/messages/saved",
            "/messages/search",
            "/messages/12",
            "/messages/12/details",
            "/search",
            "/search/",
            // Each kind's layout forms: a new one and an edit.
            "/posts/new",
            "/posts/7/edit",
            "/events/7/edit",
            "/albums/new",
            // Inviting people, asking for an invitation, writing to the site, and an email's unsubscribe link.
            "/invite",
            "/request-invite",
            "/contact",
            "/unsubscribe",
            // What the site says about itself, which the menus and the footer link to.
            "/about",
            "/terms",
            "/privacy",
        ] {
            assert!(gate.answers(path), "{path}");
        }
        for path in [
            "/profiles/12",
            "/people/12/photos",
            "/people/12/about/x",
            "/organizations",
            // NEO's settings addresses, which redirect, and what isn't a section.
            "/settings/profiles/12",
            "/settings/whatever",
            "/confirm/x",
            "/payments",
            "/payments/orders",
            "/settings/password",
            "/settings/sessions",
            "/settings/delete",
            "/posts/7/edit/x",
            "/groups/12/files",
            "/groups/12/threads/34/56/78",
            "/threads/56/78",
            "/messages/12/files",
            "/messenger",
            "/search/people",
        ] {
            assert!(!gate.answers(path), "{path}");
        }
        // No other client by default: nobody is sent anywhere.
        assert_eq!(gate.elsewhere("/organizations", None), None);
        // Every section of a person's and an organization's page is listed.
        let types = crate::public::render::builtin_types();
        for ty in types.all().iter().filter(|t| t.kind != "group") {
            assert!(gate.answers(&ty.path(12)), "{}", ty.kind);
            for section in ty.sections {
                assert!(gate.answers(&format!("/{}/12/{section}", ty.segment)));
            }
        }
    }

    #[test]
    fn the_data_says_where_each_type_has_its_pages() {
        let gate = Gate::new(
            &WebConfig::default(),
            &crate::public::render::builtin_types(),
        )
        .unwrap();
        let html = gate.script().unwrap();
        assert!(
            html.contains(
                r#""profile_paths":{"group":"groups","organization":"organizations","person":"people"}"#
            ),
            "{html}"
        );
    }

    #[test]
    fn a_member_elsewhere_keeps_the_path_and_query() {
        let under = gate(&["/"], "https://example.org/neo/").unwrap();
        let gate = gate(&["/"], "https://neo.example/").unwrap();
        assert_eq!(
            gate.elsewhere("/people", Some("q=a%20b&x=1")).as_deref(),
            Some("https://neo.example/people?q=a%20b&x=1")
        );
        assert_eq!(
            gate.elsewhere("/people", Some("")).as_deref(),
            Some("https://neo.example/people")
        );
        assert_eq!(gate.elsewhere("/", None), None);
        assert_eq!(gate.elsewhere("/studio/roles", None), None);
        assert_eq!(gate.elsewhere("/sign-in", None), None);
        // Under a path of the other client's.
        assert_eq!(
            under.elsewhere("/people", None).as_deref(),
            Some("https://example.org/neo/people")
        );
    }

    #[test]
    fn nothing_in_a_path_names_another_host() {
        let gate = gate(&["/"], "https://neo.example").unwrap();
        for path in [
            "//evil.example/x",
            "/\\evil.example",
            "/@evil.example",
            "/.evil.example",
            "/https://evil.example",
            "/%2F%2Fevil.example",
        ] {
            let to = gate.elsewhere(path, None).unwrap();
            let url = Url::parse(&to).unwrap();
            assert_eq!(url.host_str(), Some("neo.example"), "{path} → {to}");
            assert_eq!(url.scheme(), "https");
        }
        // Not a path at all: nowhere.
        assert_eq!(gate.elsewhere("evil.example", None), None);
        assert_eq!(gate.elsewhere("", None), None);
    }

    #[test]
    fn an_address_that_isnt_a_plain_origin_is_refused() {
        for bad in [
            "neo.example",
            "javascript:alert(1)",
            "ftp://neo.example",
            "//neo.example",
            "https://",
            "https://user:pw@neo.example",
            "https://user@neo.example",
            "https://neo.example/?next=1",
            "https://neo.example/#x",
            "data:text/html,x",
        ] {
            assert!(gate(&["/"], bad).is_err(), "{bad}");
        }
        for good in [
            "",
            "  ",
            "https://neo.example",
            "http://localhost:3000/",
            "https://example.org/neo",
        ] {
            assert!(gate(&["/"], good).is_ok(), "{good}");
        }
    }

    #[test]
    fn a_pattern_that_isnt_a_path_is_refused() {
        for bad in [
            "posts",
            "",
            "/posts?x=1",
            "/posts#x",
            "/po sts",
            "/posts/{}",
            "/posts/{id",
            "/posts/x{id}",
            "/posts//x",
            "/posts/{a-b}",
            "https://x/",
        ] {
            assert!(gate(&[bad], "").is_err(), "{bad}");
        }
        let many: Vec<String> = (0..=MAX_ROUTES).map(|n| format!("/p{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(gate(&many, "").is_err());
    }

    #[test]
    fn the_list_is_written_so_nothing_in_it_ends_its_element() {
        let gate = gate(&["/x/</script>"], "").unwrap();
        let html = gate.script().unwrap();
        assert_eq!(html.matches("</script").count(), 1, "{html}");
        assert!(html.starts_with("<script type=\"application/json\" id=\"una-web\">"));
    }
}
