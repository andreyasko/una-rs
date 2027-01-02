//! The site's main navigation: which menu fills the rail, the phone bar
//! and the account menu, and how the frame lays them out, as a settings
//! group Studio changes (`navigation`), and `GET /layout/navigation`, which
//! answers its menus for the viewer in one request.
//!
//! UNA picks the menus its frame shows by settings too: Designer's page
//! types put the site menu (`sys_site`) in the header of Standard pages and
//! the application menu (`sys_application`) in the sidebar of Application
//! ones (`BxDolTemplate::getHeaderLayout`), the member toolbar
//! (`sys_toolbar_member`) holds the account menu, and `sys_api_menu_top`
//! names the menu NEO shows on top (`BxBasePage::getPageAPI`). Designer
//! sets a page type each for visitors and members (`sys_pt_default_visitor`,
//! `sys_pt_default_member`) and the Standard header's menu per audience
//! (`sys_header_menu_*`: the site menu or the visitors' `sys_site_visitor`).
//! Here the slots are the web app's, each names a menu Studio's Navigation
//! edits, and members and guests each have a main menu and a layout per
//! screen size.

use axum::extract::State;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use una_core::{Error, FieldError, Result};
use una_identity::MaybeViewer;
use una_kernel::http::{ApiResult, Json, Query};
use una_kernel::{AppState, SettingsGroup};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::model::{Action, Screen, Target};
use crate::resolve::{Menu, MenuItem, MenuQuery, load_menu};

/// How the frame lays out the main navigation on a viewer's wide screen,
/// as clients before the per-screen choice read it: the viewer's desktop
/// orientation (`NavArrangement::desktop`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NavigationLayout {
    /// A sidebar at the inline start, as UNA's Application page type has.
    #[default]
    Rail,
    /// The sections in the top bar, as UNA's Standard page type has the
    /// site menu in its header.
    Top,
}

/// Which way the main navigation runs on one screen size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NavOrientation {
    /// A sidebar holding the logo, the menu, search, notifications and the
    /// account; on phones, the same sidebar as a drawer a button in the top
    /// bar opens. UNA's Application page type.
    Vertical,
    /// The menu in the top bar beside the logo; below desktops, a row of
    /// its own under it. UNA's Standard page type.
    Horizontal,
}

/// How the frame lays out the navigation for one audience, per screen
/// size: desktops (1024 px and wider), tablets (641 to 1023 px, where a
/// sidebar shows its icons alone) and phones. UNA sets one page type each
/// for visitors and members (`sys_pt_default_visitor`,
/// `sys_pt_default_member`); here each screen size has its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct NavArrangement {
    pub desktop: NavOrientation,
    pub tablet: NavOrientation,
    pub phone: NavOrientation,
    /// The bar at the bottom of phones, for switching between a few
    /// sections quickly, whichever way the navigation runs.
    pub phone_bar: bool,
}

impl NavArrangement {
    /// Members: a sidebar everywhere (a drawer on phones) and the phone bar.
    pub const MEMBER: Self = Self {
        desktop: NavOrientation::Vertical,
        tablet: NavOrientation::Vertical,
        phone: NavOrientation::Vertical,
        phone_bar: true,
    };
    /// Guests: the visitors' menu in the top bar, as UNA's Standard header
    /// shows them its site menu, and no phone bar.
    pub const GUEST: Self = Self {
        desktop: NavOrientation::Horizontal,
        tablet: NavOrientation::Horizontal,
        phone: NavOrientation::Horizontal,
        phone_bar: false,
    };
}

/// How much of the site's footer a viewer sees under each page, as UNA's
/// `sys_footer` is drawn: the footer menu's links, the copyright line and
/// its tools (the language, the UNA logo). A page that loads more as it
/// is scrolled leaves it out until its list ends, whatever this says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FooterStyle {
    /// The site's mark and name over the links, the copyright line and
    /// the tools, as a visitor meets the site.
    Full,
    /// One quiet line: the links, the copyright line and the tools, for
    /// those who come every day (the account menu repeats the links).
    Compact,
    /// No footer: the account menu and the pages still carry the links.
    None,
}

/// How far the top bar's content spreads across the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeaderWidth {
    /// The window's whole width, as an app's bar.
    Full,
    /// A column of at most 1280 px in the middle, as a website's header.
    Contained,
}

/// Which menus fill the frame's navigation, and how it is laid out for
/// members and for guests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct NavigationSettings {
    /// The members' menu, in the sidebar or the top bar (UNA's site menu,
    /// `sys_site`).
    pub rail_menu: String,
    /// The guests' menu, in the sidebar or the top bar (UNA's visitors'
    /// site menu, `sys_site_visitor`).
    pub guest_menu: String,
    /// The menu of the bar at the bottom of phones (UNA's application
    /// menu, `sys_application`). Missing or empty, the bar shows the
    /// viewer's main menu's first items.
    pub bar_menu: String,
    /// The menu under the account's avatar (UNA's member toolbar,
    /// `sys_toolbar_member`, and its account popup).
    pub account_menu: String,
    /// The menu of things a member can make, behind the sidebar's Create
    /// button (UNA's Plus menu, `sys_add_content`).
    pub add_menu: String,
    /// Items the phone bar shows before More, which holds the rest.
    pub bar_items: u8,
    /// How members' screens lay out the navigation.
    pub member: NavArrangement,
    /// How guests' screens lay out the navigation.
    pub guest: NavArrangement,
    /// The menu under every page (UNA's `sys_footer`): About, Terms,
    /// Privacy, the copyright line, the language and the UNA logo.
    pub footer_menu: String,
    /// How much of the footer members see.
    pub member_footer: FooterStyle,
    /// How much of the footer guests see.
    pub guest_footer: FooterStyle,
    /// How far the top bar's content spreads for members.
    pub member_header: HeaderWidth,
    /// How far the top bar's content spreads for guests.
    pub guest_header: HeaderWidth,
    /// The page `/` shows members, by its address (`/dashboard`, `/feed`,
    /// `/home`). Opened at its own address it is the same page.
    pub member_home: String,
    /// The page `/` shows guests: the landing (`/home`) by default.
    pub guest_home: String,
}

impl Default for NavigationSettings {
    fn default() -> Self {
        Self {
            rail_menu: "main".to_owned(),
            guest_menu: "visitor".to_owned(),
            bar_menu: "application".to_owned(),
            account_menu: "account".to_owned(),
            add_menu: "add".to_owned(),
            bar_items: 4,
            member: NavArrangement::MEMBER,
            guest: NavArrangement::GUEST,
            footer_menu: "footer".to_owned(),
            member_footer: FooterStyle::Compact,
            guest_footer: FooterStyle::Full,
            member_header: HeaderWidth::Full,
            guest_header: HeaderWidth::Contained,
            member_home: "/dashboard".to_owned(),
            guest_home: "/home".to_owned(),
        }
    }
}

/// Most items a phone bar holds besides More: five tabs and More is as
/// many as fit 320 px with their labels.
pub const MAX_BAR_ITEMS: u8 = 5;

/// A page's own address that `/` can show: not `/` itself, and no
/// placeholders, which only a path could fill.
pub(crate) fn valid_home(path: &str) -> bool {
    path.len() <= 200
        && path.len() > 1
        && path.starts_with('/')
        && !path.ends_with('/')
        && path[1..].split('/').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

pub(crate) fn valid_menu_name(name: &str) -> bool {
    (1..=48).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl SettingsGroup for NavigationSettings {
    const KEY: &'static str = "navigation";
    // The part of Studio that edits the menus these name.
    const STUDIO: Option<&'static str> = Some(una_admin::permissions::STRUCTURE);

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        for (field, name) in [
            ("rail_menu", &self.rail_menu),
            ("guest_menu", &self.guest_menu),
            ("bar_menu", &self.bar_menu),
            ("account_menu", &self.account_menu),
            ("add_menu", &self.add_menu),
            ("footer_menu", &self.footer_menu),
        ] {
            if !valid_menu_name(name) {
                errors.push(FieldError::new(
                    field,
                    "invalid_name",
                    "Use a menu's name: lowercase letters, digits and underscores.",
                ));
            }
        }
        for (field, path) in [
            ("member_home", &self.member_home),
            ("guest_home", &self.guest_home),
        ] {
            if !valid_home(path) {
                errors.push(FieldError::new(
                    field,
                    "invalid_path",
                    "Use a page's address, such as /home or /dashboard.",
                ));
            }
        }
        if !(1..=MAX_BAR_ITEMS).contains(&self.bar_items) {
            errors.push(FieldError::new(
                "bar_items",
                "out_of_range",
                "Must be 1 to 5.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// `PUT /admin/settings/navigation`'s check of what `validate` can't see:
/// each page it names anew for `/` must exist (`unknown_page`), and each
/// menu it names anew too (`unknown_menu`), as UNA's
/// `sys_api_menu_top` is a choice of the menus there are, so a typo
/// doesn't empty the rail for everyone. A name kept from before is left
/// alone: a menu deleted since leaves its slot empty (or the bar showing
/// the rail's items), and the rest of the group can still change.
pub(crate) fn check_menus(state: AppState, value: Value) -> BoxFuture<'static, Result<()>> {
    Box::pin(async move {
        // A malformed or invalid value is the group's own to refuse.
        let Ok(given) = serde_json::from_value::<NavigationSettings>(value) else {
            return Ok(());
        };
        let stored = state.settings().get::<NavigationSettings>();
        // The page `/` shows each audience must be one there is, by its own
        // address; a page deleted since leaves `/` not found until it's set.
        let pages = state.ext::<crate::cache::LayoutCache>().pages();
        let mut errors: Vec<FieldError> = [
            ("member_home", &given.member_home, &stored.member_home),
            ("guest_home", &given.guest_home, &stored.guest_home),
        ]
        .into_iter()
        .filter(|(_, path, before)| path != before && valid_home(path))
        .filter(|(_, path, _)| !pages.iter().any(|p| &p.uri == *path))
        .map(|(field, _, _)| FieldError::new(field, "unknown_page", "No page has this address."))
        .collect();
        let named: Vec<(&str, &String)> = [
            ("rail_menu", &given.rail_menu, &stored.rail_menu),
            ("guest_menu", &given.guest_menu, &stored.guest_menu),
            ("bar_menu", &given.bar_menu, &stored.bar_menu),
            ("account_menu", &given.account_menu, &stored.account_menu),
            ("add_menu", &given.add_menu, &stored.add_menu),
            ("footer_menu", &given.footer_menu, &stored.footer_menu),
        ]
        .into_iter()
        .filter(|(_, name, before)| name != before && valid_menu_name(name))
        .map(|(field, name, _)| (field, name))
        .collect();
        if !named.is_empty() {
            let names: Vec<String> = named.iter().map(|(_, n)| (*n).clone()).collect();
            let found = sqlx::query_scalar!(
                "SELECT name FROM menus WHERE name = ANY($1) AND kind = 'links'",
                &names
            )
            .fetch_all(state.db().rw())
            .await?;
            errors.extend(
                named
                    .into_iter()
                    .filter(|(_, name)| !found.contains(name))
                    .map(|(field, _)| {
                        FieldError::new(field, "unknown_menu", "No menu of links has this name.")
                    }),
            );
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    })
}

/// Where a client reads the count it shows on a menu item. No count needs
/// a request of its own per item: each is part of an answer the client
/// asks for anyway.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "source", rename_all = "snake_case")]
pub enum ItemCount {
    /// `badges[badge]` of the sync stream: `POST /sync`'s answer and the
    /// realtime socket's `sync` frames, for a session acting as a profile.
    Badge { badge: String },
    /// The sum of these fields of `GET /admin/studio/notices`, for those
    /// who may open Studio.
    StudioNotices { fields: Vec<String> },
}

/// The targets that carry a count, with the module that answers it.
/// Clients read nothing else: an item leading elsewhere has none.
pub(crate) fn count_of(state: &AppState, target: &Target) -> Option<ItemCount> {
    let badge = |module: &str, badge: &str| {
        state
            .modules()
            .is_enabled(module)
            .then(|| ItemCount::Badge {
                badge: badge.to_owned(),
            })
    };
    match target {
        // The notifications page: the unread ones (`una-notify`'s sync source).
        Target::Route { path } if path == "/notifications" => badge("notify", "notifications"),
        // The messenger, the web app's (`/messages`) or NEO's (`/messenger`):
        // unread conversations (`messages`' sync source).
        Target::Route { path }
            if ["/messages", "/messenger"]
                .iter()
                .any(|m| path == m || path.strip_prefix(m).is_some_and(|r| r.starts_with('/'))) =>
        {
            badge("messages", "messages")
        }
        // The list of one's threads: the unread ones (`threads`' sync source).
        Target::Route { path } if path == "/threads" => badge("threads", "threads"),
        // Studio: what waits for its staff, invitation requests among it.
        Target::Action {
            action: Action::Studio,
        } => Some(ItemCount::StudioNotices {
            fields: vec![
                "moderation".to_owned(),
                "invite_requests".to_owned(),
                "failed_jobs".to_owned(),
            ],
        }),
        _ => None,
    }
}

/// The frame's navigation for this viewer: the settings and the three
/// menus they name, the members' or the guests' as the viewer is.
#[derive(Debug, Serialize, ToSchema)]
pub struct Navigation {
    /// The viewer's desktop layout, for clients that have one choice for
    /// every screen; `arrangement` has each screen size's.
    pub layout: NavigationLayout,
    /// How the viewer's screens lay out the navigation: the members' or the
    /// guests' arrangement.
    pub arrangement: NavArrangement,
    /// Items the phone bar shows before More.
    pub bar_items: u8,
    /// The viewer's main menu, in the sidebar or the top bar: the members'
    /// (`rail_menu`) or the guests' (`guest_menu`); empty when the menu it
    /// names is gone.
    pub rail: Menu,
    /// The phone bar's menu: the main menu when the one it names is
    /// missing or has no item a phone shows this viewer, one not hidden on
    /// phones that leads somewhere (`name` says which it is).
    pub bar: Menu,
    /// The account menu; empty when the menu it names is gone.
    pub account: Menu,
    /// What the viewer can make (`add_menu`), behind the Create button:
    /// empty for guests, and when the menu it names is gone.
    pub add: Menu,
    /// The footer's menu (`footer_menu`); empty when it is gone.
    pub footer: Menu,
    /// How much of the footer this viewer sees: the members' or the
    /// guests' choice.
    pub footer_style: FooterStyle,
    /// How far the top bar's content spreads for this viewer: the
    /// members' or the guests' choice.
    pub header_width: HeaderWidth,
}

/// Whether a phone's bar can show the item: not hidden on phones, and
/// leading to a page, another site or an action that opens one, not an
/// action run in place (sign-out, the language) or words.
fn opens_on_a_phone(item: &MenuItem, viewer: &MaybeViewer) -> bool {
    if item.link.hidden_on.contains(&Screen::Phone) {
        return false;
    }
    match &item.link.target {
        Target::Route { .. } | Target::Url { .. } => true,
        Target::Action { action } => match action {
            Action::SignIn | Action::SignUp | Action::Compose | Action::Studio => true,
            // The viewer's own profile: only someone signed in has one.
            Action::Profile => viewer.0.is_some(),
            Action::SignOut | Action::SwitchProfile | Action::SwitchLanguage => false,
        },
        Target::Text | Target::Copyright | Target::PoweredBy | Target::RowAction { .. } => false,
    }
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(navigation))
}

/// The frame's navigation for the viewer on this platform: how each screen
/// size lays it out, and the main menu's, the phone bar's, the account's, the Create button's
/// and the footer's menus (the members' or the guests' main menu, as the viewer is) with the
/// viewer's roles, the platform and the switches applied, as `GET
/// /layout/menus/{name}` answers each. Read from memory: no query.
#[utoipa::path(
    get, path = "/layout/navigation", tag = "layout", operation_id = "getNavigation", security((), ("session" = []), ("bearer" = [])), params(MenuQuery),
    responses((status = 200, body = Navigation)),
)]
async fn navigation(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Query(query): Query<MenuQuery>,
) -> ApiResult<Json<Navigation>> {
    let settings = state.settings().get::<NavigationSettings>();
    let menu = |name: &str| Menu {
        name: name.to_owned(),
        // A menu Studio deleted leaves its slot empty rather than the frame broken.
        items: load_menu(&state, &viewer, name, query.platform).unwrap_or_default(),
    };
    let (main_menu, arrangement, footer_style, header_width) = match viewer.0 {
        Some(_) => (
            &settings.rail_menu,
            settings.member,
            settings.member_footer,
            settings.member_header,
        ),
        None => (
            &settings.guest_menu,
            settings.guest,
            settings.guest_footer,
            settings.guest_header,
        ),
    };
    let rail = menu(main_menu);
    let mut bar = menu(&settings.bar_menu);
    if !bar.items.iter().any(|i| opens_on_a_phone(i, &viewer)) {
        bar = Menu {
            name: rail.name.clone(),
            items: rail.items.clone(),
        };
    }
    Ok(Json(Navigation {
        layout: match arrangement.desktop {
            NavOrientation::Vertical => NavigationLayout::Rail,
            NavOrientation::Horizontal => NavigationLayout::Top,
        },
        arrangement,
        bar_items: settings.bar_items,
        rail,
        bar,
        account: menu(&settings.account_menu),
        add: menu(&settings.add_menu),
        footer: menu(&settings.footer_menu),
        footer_style,
        header_width,
    }))
}
