//! Action menus on the rows of lists: the buttons beside each person of
//! People, a profile's followers, a group's members, each group of the
//! groups list (docs/web-frame.md, "Row actions").
//!
//! UNA puts them in a unit's snippet menu (`bx_persons_snippet_meta`): its
//! items `befriend`, `subscribe` and `ignore-*` each decide for themselves
//! whether they show, by the viewer's relation to the unit and the list the
//! unit is in (`recom_friends` and the like). Here the same three parts are
//! apart:
//!
//! - **Actions** are declared by modules: each [`RowActionSource`] names
//!   its actions ([`RowActionSpec`]: the subject they act on, a profile or a
//!   group, and the lists they show in), and reads what decides them for a
//!   page of rows in one query at most (`= ANY($1)`), which then decides
//!   each action for each row ([`RowFacts`]).
//! - **Menus** say which actions a list's rows offer, in which order and to
//!   whom: menus of the `actions` kind, which Studio's navigation builder
//!   edits like the site's other menus. The menus lists use are declared
//!   here too ([`RowMenuSpec`]: `profile_row`, `group_row`); the layout
//!   module, which keeps every menu, hands their items over
//!   ([`RowActions::configure`]).
//! - **Lists** ask [`RowActions::resolve`] for their page's rows: each row
//!   of the answer carries the actions it offers this viewer, in the menu's
//!   order, with their state and the catalog's words for it ([`RowAction`]).
//!   A client draws what it is given; nothing about who may do what is
//!   decided by it.
//!
//! A page costs one query for each source its menu's actions need, however
//! many rows it has: none for guests, who are offered nothing.
//!
//! Rows of content (a discussion in the discussions list, a post, a photo,
//! an album, an event, an item of a feed) are decided from what the list
//! read for them anyway (the viewer's marks and what they may do, the
//! item's flags), so they cost nothing more: their actions are
//! declared ([`RowActions::declare`]) rather than installed with a source,
//! and the list asks [`RowActions::offered`] which of them the menu offers
//! this viewer and decides each row with its own [`RowFacts`]
//! ([`RowActions::decide`]).

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::Serialize;
use una_acl::RoleSet;
use una_core::{Id, Result};
use una_kernel::AppState;
use utoipa::ToSchema;

use crate::viewer::MaybeViewer;

/// The menu on rows of profiles: People, a profile's followers, following
/// and friends, a group's members, and search results.
pub const PROFILE_ROW: &str = "profile_row";
/// The menu on rows of groups: the groups list.
pub const GROUP_ROW: &str = "group_row";
/// The menu on rows of discussions: the discussions list, its tabs and
/// blocks.
pub const DISCUSSION_ROW: &str = "discussion_row";
/// The menu on rows of posts: the posts list and a member's own posts.
pub const POST_ROW: &str = "post_row";
/// The menu on rows of photos, videos and files, and on an album's items.
pub const MEDIA_ROW: &str = "media_row";
/// The menu on rows of albums.
pub const ALBUM_ROW: &str = "album_row";
/// The menu on rows of events.
pub const EVENT_ROW: &str = "event_row";
/// The menu on the items of feeds: home, public, hot, for-you and a
/// profile's or group's timeline.
pub const FEED_ROW: &str = "feed_row";

/// What a row is about: what an action acts on.
pub mod subjects {
    pub const PROFILE: &str = "profile";
    pub const GROUP: &str = "group";
    /// An item of content: a discussion, a post. Actions every kind shares
    /// (edit, delete, favorite, report) show in every list of content, and
    /// a kind's own in its lists.
    pub const CONTENT: &str = "content";
}

/// The lists that carry row actions, as actions name them in
/// [`RowActionSpec::lists`].
pub mod lists {
    /// `GET /people`.
    pub const PEOPLE: &str = "people";
    /// `GET /search/profiles`.
    pub const SEARCH: &str = "search";
    /// `GET /profiles/{id}/followers`.
    pub const FOLLOWERS: &str = "followers";
    /// `GET /profiles/{id}/following`.
    pub const FOLLOWING: &str = "following";
    /// `GET /profiles/{id}/friends`.
    pub const FRIENDS: &str = "friends";
    /// `GET /groups/{id}/members`, its active members.
    pub const MEMBERS: &str = "members";
    /// `GET /groups`.
    pub const GROUPS: &str = "groups";
    /// `GET /discussions` and the blocks and tabs that list discussions.
    pub const DISCUSSIONS: &str = "discussions";
    /// `GET /posts`, `GET /me/posts` and the blocks that list posts.
    pub const POSTS: &str = "posts";
    /// `GET /photos` and the blocks that list photos.
    pub const PHOTOS: &str = "photos";
    /// `GET /videos` and the blocks that list videos.
    pub const VIDEOS: &str = "videos";
    /// `GET /files` and the blocks that list files.
    pub const FILES: &str = "files";
    /// `GET /albums` and the blocks that list albums.
    pub const ALBUMS: &str = "albums";
    /// `GET /albums/{id}/items`: an album's photos and videos.
    pub const ALBUM_ITEMS: &str = "album_items";
    /// `GET /events` and the blocks that list events.
    pub const EVENTS: &str = "events";
    /// The feeds: home, public, hot, for-you and timelines.
    pub const FEED: &str = "feed";
}

/// The action that hides a person from the viewer's People.
pub const DISMISS: &str = "identity.dismiss";

/// An action a module offers on rows. Its words are the catalog's:
/// `row_action.<name>` names it in Studio, `row_action.<name>.help` says
/// what it does there, and `row_action.<name>.<state>` (with `.named`,
/// taking `{name}`) is what a row shows in each state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowActionSpec {
    /// `<module>.<action>`, such as `graph.follow`.
    pub name: &'static str,
    /// What it acts on ([`subjects`]).
    pub subject: &'static str,
    /// The lists it shows in ([`lists`]); empty for every list of its subject.
    pub lists: &'static [&'static str],
    /// Its states, the first the one it starts in.
    pub states: &'static [&'static str],
}

impl RowActionSpec {
    fn shows_in(&self, list: &str) -> bool {
        self.lists.is_empty() || self.lists.contains(&list)
    }
}

/// A row as the decisions need it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowSubject {
    pub id: Id,
    /// One of the viewer's own account's profiles: nothing to follow or hide.
    pub own: bool,
}

/// How an action stands for the viewer and a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowState {
    /// One of the action's [`RowActionSpec::states`].
    pub state: &'static str,
    /// A Lucide icon for it.
    pub icon: &'static str,
    /// For a toggle, whether it is on.
    pub pressed: Option<bool>,
}

/// What a source read about a page of rows, which decides its actions for
/// each of them: `None` when the action isn't offered on that row.
pub trait RowFacts: Send + Sync {
    fn decide(&self, action: &str, row: &RowSubject) -> Option<RowState>;
}

/// A module's row actions, and what decides them.
pub trait RowActionSource: Send + Sync + 'static {
    /// Its actions show only while this module is enabled.
    fn module(&self) -> &'static str;
    fn actions(&self) -> &'static [RowActionSpec];
    /// Reads what decides its actions on these rows for the acting profile,
    /// whose `roles` say what its routes would refuse:
    /// one query at most, whatever the number of rows.
    fn load<'a>(
        &'a self,
        state: &'a AppState,
        acting: Id,
        roles: &'a RoleSet,
        rows: &'a [RowSubject],
    ) -> BoxFuture<'a, Result<Box<dyn RowFacts>>>;
}

/// A menu a list uses for its rows: Studio gives it the `actions` kind and
/// this subject, whatever it is sent. Its description is the catalog's
/// `row_menu.<name>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowMenuSpec {
    pub name: &'static str,
    pub subject: &'static str,
    /// The lists that show it ([`lists`]); empty for every list of its
    /// subject. It holds only actions that show in one of them.
    pub lists: &'static [&'static str],
}

impl RowMenuSpec {
    /// Whether `action` shows in a list that uses this menu.
    pub fn takes(&self, action: &RowActionSpec) -> bool {
        action.subject == self.subject
            && (self.lists.is_empty()
                || action.lists.is_empty()
                || self.lists.iter().any(|l| action.lists.contains(l)))
    }
}

/// An item of an action menu as Studio saved it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuAction {
    pub action: String,
    /// Roles it shows to; `None` for everyone it applies to.
    pub visible_to: Option<Vec<String>>,
}

/// An action a row offers the viewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct RowAction {
    /// The action, as its module declared it (`graph.follow`): what a
    /// press does is the action's own route, which clients know by this
    /// name. A client that doesn't know an action leaves it out.
    pub action: String,
    /// Where the viewer stands, which says what a press does now: one of
    /// the action's states (`follow` or `following`).
    pub state: String,
    /// The catalog's words for it in this state:
    /// `row_action.<action>.<state>`.
    pub label_key: String,
    /// The same words naming the row (`{name}`), for its accessible name:
    /// `label_key` and `.named`.
    pub named_key: String,
    /// A Lucide icon for the state.
    pub icon: String,
    /// For a toggle, whether it is on (following, a request sent): what
    /// `aria-pressed` says. Null for a plain button.
    pub pressed: Option<bool>,
}

impl RowAction {
    pub fn new(name: &str, state: RowState) -> Self {
        let label_key = format!("row_action.{name}.{}", state.state);
        Self {
            action: name.to_owned(),
            state: state.state.to_owned(),
            named_key: format!("{label_key}.named"),
            label_key,
            icon: state.icon.to_owned(),
            pressed: state.pressed,
        }
    }
}

/// The registered actions and row menus, and the row menus' items.
#[derive(Default)]
pub struct RowActions {
    sources: RwLock<Vec<Arc<dyn RowActionSource>>>,
    menus: RwLock<Vec<RowMenuSpec>>,
    configured: RwLock<Arc<HashMap<String, Vec<MenuAction>>>>,
}

/// The sources a menu's actions come from, and its actions in order, each
/// with the index of its source.
type Offer = (Vec<Arc<dyn RowActionSource>>, Vec<(usize, &'static str)>);

impl RowActions {
    /// Adds a module's actions (in `Registrar::install`).
    pub fn install(&self, source: Arc<dyn RowActionSource>) {
        self.sources
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(source);
    }

    /// Adds a module's actions on rows its lists decide themselves
    /// ([`RowActions::decide`]), such as content's (in
    /// `Registrar::install`).
    pub fn declare(&self, module: &'static str, actions: &'static [RowActionSpec]) {
        self.install(Arc::new(Declared { module, actions }));
    }

    /// Declares a menu a list uses for its rows (in `Registrar::install`).
    pub fn declare_menu(&self, menu: RowMenuSpec) {
        let mut menus = self.menus.write().unwrap_or_else(|e| e.into_inner());
        if !menus.iter().any(|m| m.name == menu.name) {
            menus.push(menu);
        }
    }

    /// The action menus' items, by menu, as stored: the layout module's
    /// every time it reads its menus.
    pub fn configure(&self, menus: HashMap<String, Vec<MenuAction>>) {
        *self.configured.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(menus);
    }

    fn sources(&self) -> Vec<Arc<dyn RowActionSource>> {
        self.sources
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Every registered action with the module it belongs to, in the order
    /// modules registered them, enabled or not.
    pub fn specs(&self) -> Vec<(&'static str, RowActionSpec)> {
        self.sources()
            .iter()
            .flat_map(|s| s.actions().iter().map(|a| (s.module(), *a)))
            .collect()
    }

    /// The registered action of this name.
    pub fn spec(&self, name: &str) -> Option<RowActionSpec> {
        self.specs()
            .into_iter()
            .map(|(_, a)| a)
            .find(|a| a.name == name)
    }

    /// The menus lists use, in the order they were declared.
    pub fn row_menus(&self) -> Vec<RowMenuSpec> {
        self.menus.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The declared row menu of this name.
    pub fn row_menu(&self, name: &str) -> Option<RowMenuSpec> {
        self.row_menus().into_iter().find(|m| m.name == name)
    }

    /// Whether the menu holds the action, for anyone.
    pub fn holds(&self, menu: &str, action: &str) -> bool {
        self.configured
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(menu)
            .is_some_and(|items| items.iter().any(|i| i.action == action))
    }

    /// The actions `menu` offers a viewer with `roles` in `list`, in its
    /// order, each with the index of the source that declared it: those of
    /// enabled modules, of the menu's subject, shown in this list, whose
    /// items name one of the roles or none. Reads nothing.
    fn offer(
        &self,
        state: &AppState,
        roles: &dyn Fn(&str) -> bool,
        menu: &str,
        list: &str,
    ) -> Offer {
        let Some(declared) = self.row_menu(menu) else {
            return (Vec::new(), Vec::new());
        };
        let configured = self
            .configured
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let Some(items) = configured.get(menu) else {
            return (Vec::new(), Vec::new());
        };
        let sources: Vec<Arc<dyn RowActionSource>> = self
            .sources()
            .into_iter()
            .filter(|s| state.modules().is_enabled(s.module()))
            .collect();
        let mut offered: Vec<(usize, &'static str)> = Vec::new();
        for item in items {
            let shown = item
                .visible_to
                .as_deref()
                .is_none_or(|allowed| allowed.iter().any(|r| roles(r)));
            if !shown || offered.iter().any(|(_, name)| *name == item.action) {
                continue;
            }
            let found = sources.iter().enumerate().find_map(|(i, s)| {
                s.actions()
                    .iter()
                    .find(|a| {
                        a.name == item.action && a.subject == declared.subject && a.shows_in(list)
                    })
                    .map(|a| (i, a.name))
            });
            offered.extend(found);
        }
        (sources, offered)
    }

    /// The actions `menu` offers a signed-in viewer with `roles` in `list`,
    /// in its order, for a list that decides its rows itself
    /// ([`RowActions::decide`]). Reads nothing.
    pub fn offered(
        &self,
        state: &AppState,
        roles: &[String],
        menu: &str,
        list: &str,
    ) -> Vec<&'static str> {
        let holds = |r: &str| roles.iter().any(|mine| mine == r);
        self.offer(state, &holds, menu, list)
            .1
            .into_iter()
            .map(|(_, name)| name)
            .collect()
    }

    /// What a row offers of `offered`, in its order, as `facts` decide.
    pub fn decide(
        offered: &[&'static str],
        facts: &dyn RowFacts,
        row: &RowSubject,
    ) -> Vec<RowAction> {
        offered
            .iter()
            .filter_map(|name| facts.decide(name, row).map(|s| RowAction::new(name, s)))
            .collect()
    }

    /// The actions each row offers the viewer in `list`, in `menu`'s order,
    /// one entry a row in `rows`' order. Guests and viewers acting as no
    /// profile are offered none, and nothing is read for them. Actions of
    /// disabled modules, of another subject or not shown in this list are
    /// left out, as are items whose roles the viewer has none of.
    pub async fn resolve(
        &self,
        state: &AppState,
        viewer: &MaybeViewer,
        menu: &str,
        list: &str,
        rows: &[RowSubject],
    ) -> Result<Vec<Vec<RowAction>>> {
        let none = || vec![Vec::new(); rows.len()];
        let Some(acting) = viewer.0.as_ref().and_then(|v| v.profile_id) else {
            return Ok(none());
        };
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let roles = viewer.roles();
        let (sources, offered) = self.offer(state, &|r| roles.contains(r), menu, list);
        if offered.is_empty() {
            return Ok(none());
        }
        // One read a source, for every row at once.
        let mut facts: HashMap<usize, Box<dyn RowFacts>> = HashMap::new();
        for (i, _) in &offered {
            if !facts.contains_key(i) {
                facts.insert(*i, sources[*i].load(state, acting, &roles, rows).await?);
            }
        }
        Ok(rows
            .iter()
            .map(|row| {
                offered
                    .iter()
                    .filter_map(|(i, name)| {
                        facts
                            .get(i)?
                            .decide(name, row)
                            .map(|s| RowAction::new(name, s))
                    })
                    .collect()
            })
            .collect())
    }
}

/// Actions on rows their lists decide ([`RowActions::declare`]): there is
/// nothing to read for them here.
struct Declared {
    module: &'static str,
    actions: &'static [RowActionSpec],
}

struct Undecided;

impl RowFacts for Undecided {
    fn decide(&self, _action: &str, _row: &RowSubject) -> Option<RowState> {
        None
    }
}

impl RowActionSource for Declared {
    fn module(&self) -> &'static str {
        self.module
    }

    fn actions(&self) -> &'static [RowActionSpec] {
        self.actions
    }

    fn load<'a>(
        &'a self,
        _state: &'a AppState,
        _acting: Id,
        _roles: &'a RoleSet,
        _rows: &'a [RowSubject],
    ) -> BoxFuture<'a, Result<Box<dyn RowFacts>>> {
        Box::pin(async { Ok(Box::new(Undecided) as Box<dyn RowFacts>) })
    }
}

/// A profile as a row of a list (`GET /people`, `GET /search/profiles`):
/// the profile and the actions its row offers the viewer.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProfileRow {
    #[serde(flatten)]
    pub profile: crate::Profile,
    /// The row menu's actions this row offers the viewer
    /// (`profile_row`), in its order; none for guests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
}

/// A connected profile and when the connection was made.
#[derive(Debug, Serialize, ToSchema)]
pub struct Connected {
    pub profile: crate::Profile,
    pub since: DateTime<Utc>,
    /// What the row offers the viewer (the `profile_row` menu), in its
    /// order: in a profile's followers, following and friends; none for
    /// guests and in the viewer's own blocks, mutes, dismissals and
    /// requests.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<RowAction>,
}

/// Profiles as rows of `list`, each with what `profile_row` offers the
/// viewer on it.
pub async fn profile_rows(
    state: &AppState,
    viewer: &MaybeViewer,
    list: &str,
    profiles: Vec<crate::Profile>,
) -> Result<Vec<ProfileRow>> {
    let account = viewer.account_id();
    let rows: Vec<RowSubject> = profiles
        .iter()
        .map(|p| RowSubject {
            id: p.id,
            own: Some(p.account_id) == account,
        })
        .collect();
    let actions = state
        .ext::<RowActions>()
        .resolve(state, viewer, PROFILE_ROW, list, &rows)
        .await?;
    Ok(profiles
        .into_iter()
        .zip(actions)
        .map(|(profile, actions)| ProfileRow { profile, actions })
        .collect())
}

/// Identity's own action: hiding a person from the viewer's People
/// (`POST /profiles/{id}/dismiss`), as UNA's `ignore-befriend` hides a
/// suggestion. It reads nothing: whoever People still shows isn't hidden.
pub(crate) struct IdentityActions;

const IDENTITY_ACTIONS: &[RowActionSpec] = &[RowActionSpec {
    name: DISMISS,
    subject: subjects::PROFILE,
    lists: &[lists::PEOPLE],
    states: &["dismiss"],
}];

struct Dismissable;

impl RowFacts for Dismissable {
    fn decide(&self, action: &str, row: &RowSubject) -> Option<RowState> {
        (action == DISMISS && !row.own).then_some(RowState {
            state: "dismiss",
            icon: "eye-off",
            pressed: None,
        })
    }
}

impl RowActionSource for IdentityActions {
    fn module(&self) -> &'static str {
        "identity"
    }

    fn actions(&self) -> &'static [RowActionSpec] {
        IDENTITY_ACTIONS
    }

    fn load<'a>(
        &'a self,
        _state: &'a AppState,
        _acting: Id,
        _roles: &'a RoleSet,
        _rows: &'a [RowSubject],
    ) -> BoxFuture<'a, Result<Box<dyn RowFacts>>> {
        Box::pin(async { Ok(Box::new(Dismissable) as Box<dyn RowFacts>) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_name_their_words_by_state() {
        let a = RowAction::new(
            "graph.follow",
            RowState {
                state: "following",
                icon: "user-check",
                pressed: Some(true),
            },
        );
        assert_eq!(a.label_key, "row_action.graph.follow.following");
        assert_eq!(a.named_key, "row_action.graph.follow.following.named");
        assert!(
            RowActionSpec {
                name: DISMISS,
                subject: subjects::PROFILE,
                lists: &[lists::PEOPLE],
                states: &["dismiss"],
            }
            .shows_in(lists::PEOPLE)
        );
        assert!(!IDENTITY_ACTIONS[0].shows_in(lists::FOLLOWERS));
        let own = RowSubject {
            id: Id::from_raw(1),
            own: true,
        };
        assert_eq!(Dismissable.decide(DISMISS, &own), None);
        // A menu used in some lists takes the actions of its subject that show in one of them.
        let discussions = RowMenuSpec {
            name: DISCUSSION_ROW,
            subject: subjects::CONTENT,
            lists: &[lists::DISCUSSIONS],
        };
        let spec = |subject, lists| RowActionSpec {
            name: "x.y",
            subject,
            lists,
            states: &["y"],
        };
        assert!(discussions.takes(&spec(subjects::CONTENT, &[])));
        assert!(discussions.takes(&spec(subjects::CONTENT, &[lists::DISCUSSIONS])));
        assert!(!discussions.takes(&spec(subjects::CONTENT, &["posts"])));
        assert!(!discussions.takes(&spec(subjects::PROFILE, &[])));
        assert!(
            Dismissable
                .decide(DISMISS, &RowSubject { own: false, ..own })
                .is_some()
        );
    }
}
