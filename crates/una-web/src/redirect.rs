//! Old UNA addresses, answered with a `301` to the page that took their
//! place (docs/web-public.md, "Redirects"), so links and search results
//! from before an import keep working.
//!
//! And una-rs's own old addresses of a profile: `/profiles/{id}` (and a
//! section under it) and a section as a query (`?section=followers`),
//! from before a profile's page was named by its type (`/people/{id}`,
//! `/people/{id}/followers`), and a profile's page under another type's
//! segment, which goes to its own type's. A profile's kind never changes,
//! so these are permanent too; it is read from `una_identity`'s cache of
//! profiles, so a page view asks the database nothing when it is warm.
//!
//! UNA's pages are `page.php?i=<page>&id=<id>`, the same as
//! `/page/<page>?id=<id>`, or, with friendly links, `/<page>` and
//! `/<page>/<name>`. Pages that show one thing name it by UNA's id, which
//! the importer kept beside una-rs's (`import_ids`): one indexed lookup,
//! kept in memory until an import or a profile's handle changes it
//! (`ext:web.redirects`). A profile's friendly link names its handle,
//! which the importer brought over as the handle.

use std::collections::HashMap;
use std::sync::Mutex;

use una_core::Id;
use una_identity::ProfileStatus;
use una_kernel::AppState;
use una_kernel::cache::CacheMetrics;
use una_kernel::profile_type::{OLD_SEGMENT, TABS};

use crate::public::render::item_href;

/// Entries kept before the cache starts again from empty.
const CAPACITY: usize = 10_000;

/// What one of UNA's pages showed.
#[derive(Debug, Clone, Copy)]
enum Shows {
    /// A list or a home: always the same page here.
    Page(&'static str),
    /// One item, by its id in these `import_ids` entities.
    Item(&'static [&'static str]),
    /// One profile, by the id of its row in its module's table.
    Profile(&'static str),
}

/// Friendly links to UNA's pages that are una-rs pages too, answered as
/// they are here: UNA's `/home` was its home page, which `/` shows here,
/// and una-rs's landing is at /home. `/login` is the layout's, sent on to the
/// app's sign-in with its query (`next`), which a redirect here would drop.
const OWN_PAGES: &[&str] = &[
    "/home", "/about", "/contact", "/terms", "/privacy", "/login",
];

/// UNA's page URIs and what each showed.
const PAGES: &[(&str, Shows)] = &[
    ("home", Shows::Page("/")),
    ("posts-home", Shows::Page("/posts")),
    ("discussions-home", Shows::Page("/discussions")),
    ("photos-home", Shows::Page("/photos")),
    ("videos-home", Shows::Page("/videos")),
    ("files-home", Shows::Page("/files")),
    ("albums-home", Shows::Page("/albums")),
    ("events-home", Shows::Page("/events")),
    ("groups-home", Shows::Page("/groups")),
    ("persons-home", Shows::Page("/people")),
    // Named alike in both, so only UNA's longer spellings of them lead on.
    ("about", Shows::Page("/about")),
    ("contact", Shows::Page("/contact")),
    ("terms", Shows::Page("/terms")),
    ("privacy", Shows::Page("/privacy")),
    ("login", Shows::Page("/sign-in")),
    ("create-account", Shows::Page("/sign-up")),
    ("view-post", Shows::Item(&["post"])),
    ("view-discussion", Shows::Item(&["discussion"])),
    ("view-photo", Shows::Item(&["photo"])),
    ("view-video", Shows::Item(&["video"])),
    ("view-file", Shows::Item(&["file"])),
    ("view-album", Shows::Item(&["album"])),
    ("view-event-profile", Shows::Item(&["event"])),
    // The timeline's page of one event: a feed post, or another module's
    // item as an activity.
    (
        "item",
        Shows::Item(&[
            "feed_post",
            "post_activity",
            "discussion_activity",
            "photo_activity",
            "video_activity",
            "file_activity",
            "album_activity",
            "event_activity",
            "repost",
        ]),
    ),
    ("view-persons-profile", Shows::Profile("bx_persons")),
    (
        "view-organization-profile",
        Shows::Profile("bx_organizations"),
    ),
    ("view-group-profile", Shows::Profile("bx_groups")),
];

/// The `import_ids` entity under which the importer keeps the ids UNA's
/// profile pages are named by: a person's, an organization's or a group's
/// row in its module's table, which isn't its profile's id.
pub fn profile_url_entity(module: &str) -> String {
    format!("profile_url:{module}")
}

/// Where an old address leads, as una-rs knows it.
pub(crate) struct Redirects {
    known: Mutex<HashMap<String, Option<String>>>,
    metrics: CacheMetrics,
}

impl Redirects {
    pub(crate) fn new() -> Self {
        Self {
            known: Mutex::default(),
            metrics: CacheMetrics::new("web.redirects"),
        }
    }

    pub(crate) fn clear(&self) {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        let len = known.len();
        known.clear();
        self.metrics.evicted(len);
        self.metrics.holds(0);
    }

    fn get(&self, key: &str) -> Option<Option<String>> {
        let found = self
            .known
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned();
        match found {
            Some(_) => self.metrics.looked_up(1, 0),
            None => self.metrics.looked_up(0, 1),
        }
        found
    }

    fn keep(&self, key: String, target: Option<String>) {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        if known.len() >= CAPACITY {
            self.metrics.evicted(known.len());
            known.clear();
        }
        known.insert(key, target);
        self.metrics.holds(known.len());
    }
}

/// What an old address asks for, read from the path and query alone.
#[derive(Debug, PartialEq, Eq)]
enum Asked<'a> {
    Page(&'static str),
    Item(&'static [&'static str], i64),
    Profile(&'static str, i64),
    Handle(&'a str),
}

fn asked<'a>(path: &'a str, query: Option<&str>) -> Option<Asked<'a>> {
    let param = |name: &str| {
        query.and_then(|q| {
            form_urlencoded::parse(q.as_bytes())
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.into_owned())
        })
    };
    let (page, id, name) = if path == "/index.php" {
        return Some(Asked::Page("/"));
    } else if path == "/page.php" {
        (param("i")?, param("id"), None)
    } else if let Some(page) = path.strip_prefix("/page/") {
        (page.to_owned(), param("id"), None)
    } else {
        let rest = path.strip_prefix('/')?;
        let (page, name) = match rest.split_once('/') {
            Some((page, name)) if !name.is_empty() && !name.contains('/') => (page, Some(name)),
            Some(_) => return None,
            None => (rest, None),
        };
        // An address una-rs has a page of its own at (the landing at
        // /home) is that page, not UNA's friendly link to its own.
        if OWN_PAGES.contains(&path) {
            return None;
        }
        (page.to_owned(), None, name)
    };
    let (_, shows) = PAGES.iter().find(|(uri, _)| *uri == page)?;
    let id = id
        .and_then(|id| id.parse::<i64>().ok())
        .filter(|id| *id > 0);
    match (*shows, id, name) {
        // A friendly link to a list is the page's own URI alone.
        (Shows::Page(to), None, None) => Some(Asked::Page(to)),
        (Shows::Item(entities), Some(id), None) => Some(Asked::Item(entities, id)),
        (Shows::Profile(module), Some(id), None) => Some(Asked::Profile(module, id)),
        // `/view-persons-profile/<name>`: the profile's friendly link,
        // which became its handle.
        (Shows::Profile(_), None, Some(handle))
            if handle.len() <= 100 && !handle.contains(['?', '%', '#']) =>
        {
            Some(Asked::Handle(handle))
        }
        _ => None,
    }
}

/// The una-rs path an old UNA address leads to, if it is one and leads
/// anywhere.
pub(crate) async fn target(
    state: &AppState,
    path: &str,
    query: Option<&str>,
) -> anyhow::Result<Option<String>> {
    let Some(asked) = asked(path, query) else {
        return profile_target(state, path, query).await;
    };
    let key = match &asked {
        Asked::Page(to) => return Ok(Some((*to).to_owned())),
        Asked::Item(entities, id) => format!("item:{}:{id}", entities[0]),
        Asked::Profile(module, id) => format!("profile:{module}:{id}"),
        Asked::Handle(handle) => format!("handle:{}", handle.to_lowercase()),
    };
    let Some(redirects) = state.try_ext::<Redirects>() else {
        return Ok(None);
    };
    if let Some(known) = redirects.get(&key) {
        return Ok(known);
    }
    let found = match asked {
        Asked::Page(_) => None,
        Asked::Item(entities, id) => {
            let entities: Vec<String> = entities.iter().map(|e| (*e).to_owned()).collect();
            sqlx::query!(
                r#"SELECT c.id AS "id: Id", c.kind FROM import_ids i
                   JOIN content c ON c.id = COALESCE(
                       (SELECT a.object_id FROM activities a WHERE a.id = i.id), i.id)
                   WHERE i.entity = ANY($1) AND i.legacy_id = $2
                   ORDER BY array_position($1, i.entity) LIMIT 1"#,
                &entities,
                id,
            )
            .fetch_optional(state.db().ro())
            .await?
            .and_then(|row| item_href(&row.kind, &row.id.to_string()))
        }
        Asked::Profile(module, id) => sqlx::query!(
            r#"SELECT p.id AS "id: Id", p.kind::text AS "kind!" FROM import_ids i
               JOIN profiles p ON p.id = i.id
               WHERE i.entity = $1 AND i.legacy_id = $2"#,
            profile_url_entity(module),
            id,
        )
        .fetch_optional(state.db().ro())
        .await?
        .map(|row| state.profile_types().path(&row.kind, row.id)),
        Asked::Handle(handle) => {
            let found = sqlx::query!(
                r#"SELECT id AS "id: Id", kind::text AS "kind!" FROM profiles
                   WHERE handle = $1::text::citext AND workspace_id = $2 AND status = 'active'"#,
                handle,
                una_identity::HOME_WORKSPACE.get(),
            )
            .fetch_optional(state.db().ro())
            .await?
            .map(|row| state.profile_types().path(&row.kind, row.id));
            // A handle nobody has may be someone's tomorrow, and profiles
            // made then don't clear the cache: only what's found is kept.
            if found.is_none() {
                return Ok(None);
            }
            found
        }
    };
    redirects.keep(key, found.clone());
    Ok(found)
}

/// A profile's page by an address that isn't its own, read from the path
/// and query alone: the profile's id, the section asked for, the type
/// whose segment the path has (none for `/profiles/`), and the query the
/// new address keeps.
#[derive(Debug, PartialEq, Eq)]
struct OldProfile<'a> {
    id: i64,
    section: Option<String>,
    segment: Option<&'a str>,
    query: String,
}

fn old_profile<'a>(
    types: &'a una_kernel::ProfileTypes,
    path: &'a str,
    query: Option<&str>,
) -> Option<OldProfile<'a>> {
    let pairs: Vec<(String, String)> = query
        .map(|q| form_urlencoded::parse(q.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let asked_section = pairs
        .iter()
        .find(|(k, _)| k == "section")
        .map(|(_, v)| v.clone());
    let keep = |pairs: &[(String, String)]| {
        let kept: Vec<_> = pairs.iter().filter(|(k, _)| k != "section").collect();
        if kept.is_empty() {
            String::new()
        } else {
            let mut out = form_urlencoded::Serializer::new(String::new());
            for (k, v) in kept {
                out.append_pair(k, v);
            }
            out.finish()
        }
    };
    if let Some(rest) = path
        .strip_prefix('/')
        .and_then(|p| p.strip_prefix(OLD_SEGMENT))
        .and_then(|p| p.strip_prefix('/'))
    {
        let rest = rest.strip_suffix('/').unwrap_or(rest);
        let (id, section) = match rest.split_once('/') {
            Some((id, section)) if !section.contains('/') => (id, Some(section.to_owned())),
            Some(_) => return None,
            None => (rest, asked_section),
        };
        let id = parse_id(id)?;
        return Some(OldProfile {
            id,
            section,
            segment: None,
            query: keep(&pairs),
        });
    }
    let at = types.read(path)?;
    let id = parse_id(at.id)?;
    // A section as a query, on the page itself: `/people/12?section=about`.
    let from_query = at.section.is_none()
        && at.tab.is_none()
        && asked_section
            .as_deref()
            .is_some_and(|section| at.ty.has_section(section));
    Some(OldProfile {
        id,
        section: match (at.section, at.tab) {
            (Some(section), _) => Some(section.to_owned()),
            (None, Some(tab)) => Some(format!("{TABS}/{tab}")),
            (None, None) if from_query => asked_section,
            (None, None) => None,
        },
        segment: Some(at.ty.segment),
        query: if from_query {
            keep(&pairs)
        } else {
            query.unwrap_or_default().to_owned()
        },
    })
}

/// A profile's id as a path writes it: digits, and more than nothing.
fn parse_id(id: &str) -> Option<i64> {
    if id.is_empty() || id.len() > 19 || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    id.parse::<i64>().ok().filter(|id| *id > 0)
}

/// Whether `section` is a tab a profile added, `tabs/7`: a query's
/// `section` may say anything, and it is written into the address.
fn is_tab(section: &str) -> bool {
    section.split_once('/').is_some_and(|(part, id)| {
        part == TABS && !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Where a profile's address that isn't its own leads: its type's page,
/// or the section asked for there when the type has it. `None` for an
/// address that is already the profile's own, or names no profile.
async fn profile_target(
    state: &AppState,
    path: &str,
    query: Option<&str>,
) -> anyhow::Result<Option<String>> {
    let types = state.profile_types();
    let Some(old) = old_profile(types, path, query) else {
        return Ok(None);
    };
    let id = Id::from_raw(old.id);
    let Some(profile) = una_identity::load_profiles_by_ids(state, &[id])
        .await?
        .into_iter()
        .find(|p| {
            // A redirect says that it is there, so only one of the site's own.
            p.id == id
                && p.workspace_id == una_identity::HOME_WORKSPACE
                && p.status != ProfileStatus::Deleted
        })
    else {
        return Ok(None);
    };
    let Some(ty) = types.of_kind(profile.kind.as_str()) else {
        return Ok(None);
    };
    let section = old
        .section
        .as_deref()
        .filter(|s| ty.has_section(s) || is_tab(s));
    // `/profiles/12/edit` and the like are pages of their own; a section
    // the type hasn't, asked for as a query, is the profile's page.
    let in_path = path.trim_end_matches('/').matches('/').count() > 2;
    if old.segment.is_none() && in_path && section.is_none() {
        return Ok(None);
    }
    let mut to = ty.path(id);
    if let Some(section) = section {
        to.push('/');
        to.push_str(section);
    }
    let here = path
        .strip_suffix('/')
        .filter(|p| !p.is_empty())
        .unwrap_or(path);
    if old.segment.is_some() && to == here && query.unwrap_or_default() == old.query {
        return Ok(None);
    }
    if !old.query.is_empty() {
        to.push('?');
        to.push_str(&old.query);
    }
    Ok(Some(to))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shape_of_unas_addresses_is_read() {
        let post = Asked::Item(&["post"], 12);
        assert_eq!(asked("/page.php", Some("i=view-post&id=12")), Some(post));
        assert_eq!(
            asked("/page/view-post", Some("id=12")),
            Some(Asked::Item(&["post"], 12))
        );
        assert_eq!(asked("/index.php", None), Some(Asked::Page("/")));
        assert_eq!(asked("/posts-home", None), Some(Asked::Page("/posts")));
        assert_eq!(asked("/home", None), None);
        assert_eq!(asked("/page.php", Some("i=home")), Some(Asked::Page("/")));
        assert_eq!(
            asked("/page.php", Some("i=persons-home")),
            Some(Asked::Page("/people"))
        );
        assert_eq!(asked("/page/contact", None), Some(Asked::Page("/contact")));
        assert_eq!(asked("/contact", None), None);
        assert_eq!(asked("/login", Some("next=%2Fposts")), None);
        assert_eq!(
            asked("/page.php", Some("i=login")),
            Some(Asked::Page("/sign-in"))
        );
        assert_eq!(
            asked("/view-persons-profile/ana", None),
            Some(Asked::Handle("ana"))
        );
        assert_eq!(
            asked("/page.php", Some("i=view-group-profile&id=3")),
            Some(Asked::Profile("bx_groups", 3))
        );
        assert!(matches!(
            asked("/page.php", Some("i=item&id=5")),
            Some(Asked::Item(entities, 5)) if entities[0] == "feed_post"
        ));
    }

    fn types() -> una_kernel::ProfileTypes {
        una_kernel::ProfileTypes::new(vec![
            una_kernel::ProfileType::new("person", "people")
                .with_sections(una_identity::PROFILE_SECTIONS),
            una_kernel::ProfileType::new("group", "groups").with_sections(&["about"]),
        ])
    }

    #[test]
    fn a_profiles_old_addresses_are_read() {
        let types = types();
        let old = |path, query| old_profile(&types, path, query);
        let profile = |id, section: Option<&str>, segment, query: &str| {
            Some(OldProfile {
                id,
                section: section.map(str::to_owned),
                segment,
                query: query.to_owned(),
            })
        };
        assert_eq!(old("/profiles/12", None), profile(12, None, None, ""));
        assert_eq!(old("/profiles/12/", None), profile(12, None, None, ""));
        assert_eq!(
            old("/profiles/12", Some("section=friends&ref=x")),
            profile(12, Some("friends"), None, "ref=x")
        );
        assert_eq!(
            old("/profiles/12/edit", None),
            profile(12, Some("edit"), None, "")
        );
        assert_eq!(
            old("/people/12", Some("section=content&kind=photos")),
            profile(12, Some("content"), Some("people"), "kind=photos")
        );
        // Already its own address, as far as the path says: the profile's
        // kind decides.
        assert_eq!(
            old("/people/12/about", None),
            profile(12, Some("about"), Some("people"), "")
        );
        assert_eq!(
            old("/people/12", Some("section=nope")),
            profile(12, None, Some("people"), "section=nope")
        );
        // A tab the profile added, its query kept whole.
        assert_eq!(
            old("/people/12/tabs/7", Some("section=about&sort=top")),
            profile(12, Some("tabs/7"), Some("people"), "section=about&sort=top")
        );
        assert_eq!(
            old("/groups/12/tabs/7/", None),
            profile(12, Some("tabs/7"), Some("groups"), "")
        );
        for (path, query) in [
            ("/profiles/new", None),
            ("/profiles", None),
            ("/profiles/12/a/b", None),
            ("/profiles/-3", None),
            ("/profiles/0", None),
            ("/profilesx/12", None),
            ("/people", None),
            ("/people/ana", None),
            ("/people/12/photos", None),
            ("/people/12/tabs", None),
            ("/people/12/tabs/x", None),
            ("/people/12/tabs/7/x", None),
            // Tabs came after profiles had addresses by type.
            ("/profiles/12/tabs/7", None),
            ("/posts/12", Some("section=about")),
        ] {
            assert_eq!(old(path, query), None, "{path} {query:?}");
        }
    }

    #[test]
    fn what_isnt_one_of_unas_addresses_is_left_alone() {
        for (path, query) in [
            ("/posts/12", None),
            ("/page.php", Some("i=view-post")),
            ("/page.php", Some("i=view-post&id=x")),
            ("/page.php", Some("i=view-post&id=-1")),
            ("/page.php", Some("i=unknown&id=1")),
            ("/view-post/some-slug", None),
            ("/view-persons-profile/a/b", None),
            ("/about", None),
            ("/", None),
        ] {
            assert_eq!(asked(path, query), None, "{path} {query:?}");
        }
    }
}
