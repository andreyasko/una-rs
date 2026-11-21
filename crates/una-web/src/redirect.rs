//! Old UNA addresses, answered with a `301` to the page that took their
//! place (docs/web-public.md, "Redirects"), so links and search results
//! from before an import keep working.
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
use una_kernel::AppState;
use una_kernel::cache::CacheMetrics;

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
        return Ok(None);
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
            .map(|row| item_href(&row.kind, &row.id.to_string()))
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
        .map(|row| profile_path(&row.kind, row.id)),
        Asked::Handle(handle) => {
            let found = sqlx::query!(
                r#"SELECT id AS "id: Id", kind::text AS "kind!" FROM profiles
                   WHERE handle = $1::text::citext AND status = 'active'"#,
                handle,
            )
            .fetch_optional(state.db().ro())
            .await?
            .map(|row| profile_path(&row.kind, row.id));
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

fn profile_path(kind: &str, id: Id) -> String {
    if kind == "group" {
        format!("/groups/{id}")
    } else {
        format!("/profiles/{id}")
    }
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
        assert_eq!(
            asked("/page.php", Some("i=persons-home")),
            Some(Asked::Page("/people"))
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
