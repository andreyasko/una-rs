//! Page layouts, URI patterns, menu targets and the checks every saved
//! page and menu passes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use una_acl::RoleSet;
use una_core::FieldError;
use utoipa::ToSchema;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "page_layout", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Single,
    SidebarRight,
    SidebarLeft,
    ThreeColumns,
}

impl Layout {
    /// Cells in reading order.
    pub fn cells(self) -> &'static [&'static str] {
        match self {
            Self::Single => &["main"],
            Self::SidebarRight => &["main", "side"],
            Self::SidebarLeft => &["side", "main"],
            Self::ThreeColumns => &["left", "main", "right"],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    #[default]
    Web,
    Native,
}

impl Platform {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::Native => "native",
        }
    }
}

/// A screen a block, or a part of its frame, can be hidden on: the web's
/// three widths (phone below `sm`, tablet, desktop from `lg`), and the
/// mobile app on any screen. UNA's names.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema,
)]
pub enum Screen {
    #[serde(rename = "phone")]
    Phone,
    #[serde(rename = "tablet")]
    Tablet,
    #[serde(rename = "desktop")]
    Desktop,
    #[serde(rename = "mobile-app")]
    MobileApp,
}

/// The parts of a block's frame, as UNA's design boxes have them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub title: bool,
    /// The block's surface (a card).
    pub bg: bool,
    pub padding: bool,
}

/// Who sees a page header part (title or cover band): nobody, everyone,
/// guests only, or signed-in members only. Matches UNA's page cover/title
/// audience setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeaderAudience {
    Off,
    All,
    Guests,
    Members,
}

impl HeaderAudience {
    pub(crate) fn matches(self, signed_in: bool) -> bool {
        match self {
            Self::Off => false,
            Self::All => true,
            Self::Guests => !signed_in,
            Self::Members => signed_in,
        }
    }
}

/// Visual style for a page header's submenu tab bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TabVariant {
    /// Words over a full-width rule, the current one over a line.
    Underline,
    /// Pills, the current one under an accent fill (the default).
    #[default]
    Capsule,
}

/// Visual size for a page header's submenu tab bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TabSize {
    #[default]
    Md,
    Sm,
}

/// How an item in a page action menu presents itself and participates in
/// overflow collapsing into the More menu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MenuItemEmphasis {
    /// Standard secondary button; stays visible until the visible cap fills.
    #[default]
    Default,
    /// Primary CTA button; prioritized to stay outside the More menu.
    Primary,
    /// Compact icon-only action button (e.g. export, stats, scoped search).
    Icon,
    /// Always placed inside the More overflow menu.
    Overflow,
}

impl MenuItemEmphasis {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Primary => "primary",
            Self::Icon => "icon",
            Self::Overflow => "overflow",
        }
    }

    pub(crate) fn from_stored(value: &str) -> Self {
        match value {
            "primary" => Self::Primary,
            "icon" => Self::Icon,
            "overflow" => Self::Overflow,
            _ => Self::Default,
        }
    }
}

/// Maximum actions allowed outside the More overflow menu.
pub const MAX_VISIBLE_ACTIONS: u8 = 6;
/// Default number of actions shown outside the More overflow menu.
pub const DEFAULT_VISIBLE_ACTIONS: u8 = 3;

/// Header and cover settings stored on a section (`page_sections.design`) or
/// overridden per page (`pages.design.header`). `None` fields inherit from
/// the page's section (or built-in defaults when there is no section).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct HeaderDesign {
    /// Cover band visibility by audience; `None` inherits from section (`off` if none).
    pub cover: Option<HeaderAudience>,
    /// Screens the cover band is hidden on; `None` inherits from section.
    pub cover_hidden_on: Option<Vec<Screen>>,
    /// Title row visibility by audience; `None` inherits from section.
    pub title_show: Option<HeaderAudience>,
    /// Screens the title row is hidden on; `None` inherits from section.
    pub title_hidden_on: Option<Vec<Screen>>,
    /// Literal title override for the visible page header.
    pub cover_title: Option<String>,
    /// Catalog key overriding the visible page header title.
    pub cover_title_key: Option<String>,
    /// Whether to show the section/page icon before the title (`None` inherits, default true).
    pub icon_show: Option<bool>,
    /// Hide an inherited section submenu on this page.
    pub submenu_disabled: bool,
    /// Hide an inherited section actions menu on this page.
    pub actions_disabled: bool,
    /// Submenu tab style (`underline` or `capsule`); `None` inherits from section.
    pub tabs_variant: Option<TabVariant>,
    /// Submenu tab size (`md` or `sm`); `None` inherits from section.
    pub tabs_size: Option<TabSize>,
    /// Maximum actions kept visible outside the More menu (`0..=6`); `None` inherits.
    pub actions_max_visible: Option<u8>,
    /// Scoped search kind for a header search trigger (e.g. `discussions`); `None` inherits.
    pub search_scope: Option<String>,
    /// Render a section/page breadcrumb on line 1 instead of a bare title.
    pub breadcrumbs: bool,
}

impl HeaderDesign {
    pub(crate) fn normalized(mut self) -> Self {
        for list in self
            .cover_hidden_on
            .as_mut()
            .into_iter()
            .chain(self.title_hidden_on.as_mut())
        {
            list.sort();
            list.dedup();
        }
        self.cover_title = self
            .cover_title
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        self.cover_title_key = self
            .cover_title_key
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        self.search_scope = self
            .search_scope
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        self
    }

    pub(crate) fn from_stored(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Container max-width for a page (`auto` picks by column count: 768px for
/// single, 1280px for two or three columns).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PageWidth {
    #[default]
    Auto,
    Narrow,
    Standard,
    Wide,
    Full,
}

/// What happens to blocks placed in `side` / `left` / `right` when the
/// resolved layout for this viewer is `single` (for example, a guest override).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SideFallback {
    #[default]
    Above,
    Below,
    Hide,
}

fn default_true() -> bool {
    true
}

/// Optional layout override applied specifically to signed-out guests
/// (resolved server-side for both SSR and client takeover).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct GuestLayoutOverride {
    pub layout: Layout,
    pub width: PageWidth,
    #[serde(default = "default_true")]
    pub sticky_columns: bool,
    pub side_fallback: SideFallback,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub padding_hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gap_hidden_on: Vec<Screen>,
}

impl Default for GuestLayoutOverride {
    fn default() -> Self {
        Self {
            layout: Layout::Single,
            width: PageWidth::Auto,
            sticky_columns: true,
            side_fallback: SideFallback::Above,
            padding_hidden_on: Vec::new(),
            gap_hidden_on: Vec::new(),
        }
    }
}

impl GuestLayoutOverride {
    pub(crate) fn normalized(mut self) -> Self {
        for list in [&mut self.padding_hidden_on, &mut self.gap_hidden_on] {
            list.sort();
            list.dedup();
        }
        self
    }
}

/// Shared default page layout stored on a section (`page_sections`). Every
/// page assigned to the section inherits these layout settings (including
/// its optional guest layout override) unless `inherit_section_layout` is
/// switched off on that page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SectionLayout {
    pub layout: Layout,
    pub width: PageWidth,
    #[serde(default = "default_true")]
    pub sticky_columns: bool,
    pub side_fallback: SideFallback,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub padding_hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gap_hidden_on: Vec<Screen>,
    /// Optional layout override for signed-out guests inherited by pages in this section.
    pub guest_layout: Option<GuestLayoutOverride>,
}

impl Default for SectionLayout {
    fn default() -> Self {
        Self {
            layout: Layout::SidebarLeft,
            width: PageWidth::Auto,
            sticky_columns: true,
            side_fallback: SideFallback::Above,
            padding_hidden_on: Vec::new(),
            gap_hidden_on: Vec::new(),
            guest_layout: None,
        }
    }
}

impl SectionLayout {
    pub(crate) fn normalized(mut self) -> Self {
        for list in [&mut self.padding_hidden_on, &mut self.gap_hidden_on] {
            list.sort();
            list.dedup();
        }
        self.guest_layout = self.guest_layout.map(GuestLayoutOverride::normalized);
        self
    }
}

/// Unpacks a `page_sections.design` JSONB blob into its header defaults and
/// optional shared page layout defaults.
pub(crate) fn unpack_section_design(
    value: serde_json::Value,
) -> (HeaderDesign, Option<SectionLayout>) {
    let layout = value
        .get("layout")
        .filter(|v| !v.is_null())
        .and_then(|v| serde_json::from_value::<SectionLayout>(v.clone()).ok())
        .map(SectionLayout::normalized);
    let header = HeaderDesign::from_stored(value);
    (header, layout)
}

/// Packs a section's header defaults and optional shared page layout defaults
/// into `page_sections.design` JSONB.
pub(crate) fn pack_section_design(
    header: &HeaderDesign,
    layout: Option<&SectionLayout>,
) -> serde_json::Value {
    let mut obj = match serde_json::to_value(header) {
        Ok(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    if let Some(sl) = layout
        && let Ok(val) = serde_json::to_value(sl)
    {
        obj.insert("layout".to_owned(), val);
    }
    serde_json::Value::Object(obj)
}

/// How a page sits on each screen, as UNA's page App config (`padding`,
/// `gap`), plus explicit page width, sticky sidebars, unmatched side-block
/// handling, optional guest layout override, section layout inheritance, and
/// page header/cover overrides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct PageDesign {
    /// When `true` (default) and the page's section defines a shared layout,
    /// inherit columns, width, sticky sidebars, side fallback, screen masks,
    /// and guest override from the section. Set `false` to override on this page.
    #[serde(default = "default_true")]
    pub inherit_section_layout: bool,
    pub width: PageWidth,
    #[serde(default = "default_true")]
    pub sticky_columns: bool,
    pub side_fallback: SideFallback,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub padding_hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gap_hidden_on: Vec<Screen>,
    /// Optional layout override for signed-out guests; `null` inherits the page's default layout.
    pub guest_layout: Option<GuestLayoutOverride>,
    #[serde(default, skip_serializing_if = "HeaderDesign::is_default")]
    pub header: HeaderDesign,
}

impl Default for PageDesign {
    fn default() -> Self {
        Self {
            inherit_section_layout: true,
            width: PageWidth::Auto,
            sticky_columns: true,
            side_fallback: SideFallback::Above,
            padding_hidden_on: Vec::new(),
            gap_hidden_on: Vec::new(),
            guest_layout: None,
            header: HeaderDesign::default(),
        }
    }
}

impl PageDesign {
    /// Each screen once, in order.
    pub(crate) fn normalized(mut self) -> Self {
        for list in [&mut self.padding_hidden_on, &mut self.gap_hidden_on] {
            list.sort();
            list.dedup();
        }
        self.guest_layout = self.guest_layout.map(GuestLayoutOverride::normalized);
        self.header = self.header.normalized();
        self
    }

    pub(crate) fn from_stored(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// How a block is drawn, per screen (Studio's Pages builder: "Hidden on",
/// "Title, background and padding hidden on"). Clients that don't draw a
/// part ignore its setting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct BlockDesign {
    /// The parts of its frame. Absent: chosen by its kind (lists draw their
    /// own cards; other blocks a card, titled when they have a title).
    pub frame: Option<Frame>,
    /// Screens the whole block is hidden on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub title_hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bg_hidden_on: Vec<Screen>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub padding_hidden_on: Vec<Screen>,
    /// Screens its card has rounded corners on (UNA's App config `rounded`);
    /// square on the others. Absent: rounded where the page's padding keeps
    /// the block off the screen's edge, square where it meets it.
    pub rounded_on: Option<Vec<Screen>>,
    /// How a list shows its items (UNA's App config `view`). Absent: one
    /// below another, paged as people scroll.
    pub view: Option<ListView>,
    /// A page of this site its header links to, such as the module's home
    /// (UNA's App config `header_more_url`).
    pub more_path: Option<String>,
}

/// A block's header beyond its title, as UNA's blocks have it: a line
/// under the title and two icons. Kept by the cache and the preview.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BlockHeader {
    pub(crate) description: String,
    pub(crate) description_key: Option<String>,
    pub(crate) icon: Option<String>,
    pub(crate) header_icon: Option<String>,
}

impl BlockHeader {
    /// As stored: the description trimmed.
    pub(crate) fn trimmed(mut self) -> Self {
        self.description = self.description.trim().to_owned();
        self
    }
}

/// How a list block shows its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ListView {
    /// Its first items in one row people scroll sideways, as UNA's showcases.
    Row,
}

impl BlockDesign {
    /// Each screen once, in order.
    pub(crate) fn normalized(mut self) -> Self {
        for list in [
            &mut self.hidden_on,
            &mut self.title_hidden_on,
            &mut self.bg_hidden_on,
            &mut self.padding_hidden_on,
        ]
        .into_iter()
        .chain(self.rounded_on.as_mut())
        {
            list.sort();
            list.dedup();
        }
        self
    }

    /// Read from storage; a value that doesn't fit is the default.
    pub(crate) fn from_stored(value: serde_json::Value) -> Self {
        serde_json::from_value(value).unwrap_or_default()
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Something a client does when a menu item is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    SignIn,
    SignUp,
    SignOut,
    SwitchProfile,
    Compose,
    /// Open Studio, the site's admin app, wherever the client knows it runs.
    Studio,
    /// Open the profile the viewer acts as (UNA's `{own_profile_url}`).
    Profile,
    /// Choose the language: the item comes with the locales the site
    /// serves, and only while it serves two or more (UNA's
    /// `switch_language`).
    SwitchLanguage,
}

/// Where a menu item leads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Target {
    /// A page of this site, resolved with `/layout/resolve`.
    Route {
        path: String,
    },
    /// Another site; `http` or `https` only.
    Url {
        href: String,
    },
    Action {
        action: Action,
    },
    /// No link: the label, as plain words.
    Text,
    /// No link: the site's copyright line. The item comes with its
    /// `owner`, the site's name; clients fill the year and the owner into
    /// the label (`menu.copyright`: "© {year} {owner}. All rights
    /// reserved.", `menu.copyright_short` on narrow screens).
    Copyright,
    /// The UNA logo, linking to UNA's site; the label names it for screen
    /// readers ("Powered by UNA"). Clients draw the logo themselves.
    PoweredBy,
    /// An action on a row of a list (`graph.follow`), the only kind of item
    /// an `actions` menu holds and one a `links` menu never does. Lists
    /// answer what it offers on each row (`actions`); a menu of links
    /// leaves it out.
    RowAction {
        action: String,
    },
}

impl Target {
    pub(crate) fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::Route { path } => {
                if path.starts_with('/') && !path.starts_with("//") && path.len() <= 200 {
                    Ok(())
                } else {
                    Err("Use a path on this site, starting with /.")
                }
            }
            Self::Url { href } => {
                let lower = href.to_ascii_lowercase();
                if (lower.starts_with("https://") || lower.starts_with("http://"))
                    && href.len() <= 500
                    && !href.chars().any(char::is_whitespace)
                {
                    Ok(())
                } else {
                    Err("Use an http or https address.")
                }
            }
            Self::RowAction { action } => {
                if valid_action_name(action) {
                    Ok(())
                } else {
                    Err("Use an action's name, such as graph.follow.")
                }
            }
            Self::Action { .. } | Self::Text | Self::Copyright | Self::PoweredBy => Ok(()),
        }
    }
}

/// A row action's name as modules declare them: `<module>.<action>`.
fn valid_action_name(name: &str) -> bool {
    (3..=64).contains(&name.len())
        && name.split_once('.').is_some_and(|(module, action)| {
            !module.is_empty()
                && !action.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
        })
}

/// What a menu holds: links (the site's navigation) or actions on the
/// rows of lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MenuKind {
    #[default]
    Links,
    /// Row actions (`row_action` items) on rows of its `subject`.
    Actions,
}

impl MenuKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Links => "links",
            Self::Actions => "actions",
        }
    }

    pub(crate) fn from_stored(kind: &str) -> Self {
        if kind == "actions" {
            Self::Actions
        } else {
            Self::Links
        }
    }
}

/// Screens as stored (`phone`, `tablet` …), leaving out names it doesn't know.
pub(crate) fn screens_from(names: &[String]) -> Vec<Screen> {
    names
        .iter()
        .filter_map(|n| serde_json::from_value(serde_json::Value::String(n.clone())).ok())
        .collect()
}

/// A role filter allows `roles` when it's absent or shares a role.
pub(crate) fn allows(filter: Option<&[String]>, roles: &RoleSet) -> bool {
    filter.is_none_or(|allowed| allowed.iter().any(|r| roles.contains(r)))
}

pub(crate) fn on_platform(filter: Option<&[String]>, platform: Platform) -> bool {
    filter.is_none_or(|allowed| allowed.iter().any(|p| p == platform.as_str()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Capture(String),
}

/// A page URI such as `/posts/{id}`.
#[derive(Debug, Clone)]
pub(crate) struct Pattern(Vec<Segment>);

impl Pattern {
    pub(crate) fn parse(uri: &str) -> Result<Self, &'static str> {
        if uri == "/" {
            return Ok(Self(Vec::new()));
        }
        let Some(rest) = uri.strip_prefix('/') else {
            return Err("Start with /.");
        };
        if uri.len() > 200 {
            return Err("Use at most 200 characters.");
        }
        let mut segments = Vec::new();
        for part in rest.split('/') {
            let literal = !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
            let capture = part
                .strip_prefix('{')
                .and_then(|p| p.strip_suffix('}'))
                .filter(|name| {
                    !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                });
            segments.push(match (literal, capture) {
                (true, _) => Segment::Literal(part.to_owned()),
                (_, Some(name)) => {
                    if segments.contains(&Segment::Capture(name.to_owned())) {
                        return Err("Use each {name} once.");
                    }
                    Segment::Capture(name.to_owned())
                }
                _ => return Err("Use lowercase letters, digits, dashes and {name} segments."),
            });
        }
        if segments.len() > 10 {
            return Err("Use at most 10 segments.");
        }
        Ok(Self(segments))
    }

    pub(crate) fn captures(&self) -> impl Iterator<Item = &str> {
        self.0.iter().filter_map(|s| match s {
            Segment::Capture(name) => Some(name.as_str()),
            Segment::Literal(_) => None,
        })
    }

    /// The captured values if `path` (split into segments) fits.
    pub(crate) fn matches(&self, path: &[&str]) -> Option<BTreeMap<String, String>> {
        if path.len() != self.0.len() {
            return None;
        }
        let mut captured = BTreeMap::new();
        for (segment, part) in self.0.iter().zip(path) {
            match segment {
                Segment::Literal(literal) if literal == part => {}
                Segment::Literal(_) => return None,
                Segment::Capture(name) => {
                    captured.insert(name.clone(), (*part).to_owned());
                }
            }
        }
        Some(captured)
    }

    /// More literal segments win over captures.
    pub(crate) fn specificity(&self) -> usize {
        self.0
            .iter()
            .filter(|s| matches!(s, Segment::Literal(_)))
            .count()
    }
}

/// Fills `{name}` segments of `endpoint` from `params`; the remaining
/// scalar parameters become the query string, and a list of scalars the
/// same name once for each (`where=a&where=b`).
pub(crate) fn endpoint_url(endpoint: &str, params: &Map<String, Value>) -> Result<String, String> {
    let scalar = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    let mut path = String::new();
    let mut used = Vec::new();
    for part in endpoint.split('/').filter(|p| !p.is_empty()) {
        path.push('/');
        match part.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
            Some(name) => {
                let value = params
                    .get(name)
                    .and_then(scalar)
                    .filter(|v| !v.is_empty() && v != "." && v != "..")
                    .ok_or_else(|| format!("missing `{name}`"))?;
                path.extend(form_urlencoded::byte_serialize(value.as_bytes()));
                used.push(name);
            }
            None => path.push_str(part),
        }
    }
    let mut query = form_urlencoded::Serializer::new(String::new());
    let mut any = false;
    for (key, value) in params {
        if used.contains(&key.as_str()) || value.is_null() {
            continue;
        }
        let values = match value {
            Value::Array(values) => values.iter().map(scalar).collect::<Option<Vec<_>>>(),
            value => scalar(value).map(|v| vec![v]),
        }
        .ok_or_else(|| format!("`{key}` isn't a value or a list of them"))?;
        for value in values {
            query.append_pair(key, &value);
            any = true;
        }
    }
    if any {
        path.push('?');
        path.push_str(&query.finish());
    }
    Ok(path)
}

/// First segments a page's path may not have: the routes clients and the
/// server answer themselves, which a page there would hide or be hidden
/// by. From the server: `/api` (every route, realtime, media and images
/// under `/api/v1`), the health and metrics paths (`una_api`), and
/// `/admin`, `/media`, `/images` and `/realtime` kept for them. From NEO:
/// the Next.js app's own routes (`neo/apps/next/app`: `api`, `pg`,
/// `play`, `studio-preview`, `wiki`) and the pages it builds itself
/// (`builtInPage` in `neo/packages/app/lib/una-rs/page.ts`: `messenger`,
/// `oauth`, `logout`). `/login` and `/register` are pages of the site,
/// which NEO draws as UNA's. From the web app: `messages`, its messenger
/// (docs/web-member-messenger.md), and `threads`, its list of threads
/// (docs/web-member-threads.md), which no page of the layout's draws.
pub const RESERVED_PATHS: &[&str] = &[
    "api",
    "admin",
    "media",
    "images",
    "realtime",
    "healthz",
    "readyz",
    "metrics",
    "pg",
    "play",
    "studio-preview",
    "wiki",
    "messenger",
    "messages",
    "threads",
    "oauth",
    "logout",
];

/// Whether a page's path starts with a segment clients or the server
/// answer themselves ([`RESERVED_PATHS`]).
pub fn reserved_path(uri: &str) -> bool {
    let first = uri
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    RESERVED_PATHS.contains(&first)
}

/// Role names and message keys as the database accepts them.
pub(crate) fn check_roles(field: String, roles: Option<&[String]>, errors: &mut Vec<FieldError>) {
    let ok = |r: &String| {
        (1..=32).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
    };
    if let Some(roles) = roles
        && (roles.len() > 16 || !roles.iter().all(ok))
    {
        errors.push(FieldError::new(
            field,
            "invalid_roles",
            "Use up to 16 role names.",
        ));
    }
}

pub(crate) fn check_key(field: String, key: Option<&str>, errors: &mut Vec<FieldError>) {
    let ok = |k: &str| {
        (1..=100).contains(&k.len())
            && k.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
    };
    if key.is_some_and(|k| !ok(k)) {
        errors.push(FieldError::new(
            field,
            "invalid_key",
            "Use lowercase letters, digits, dots and underscores.",
        ));
    }
}

/// An icon's name as the database accepts it: Lucide's, such as `user-round-key`.
pub(crate) fn check_icon(field: String, icon: Option<&str>, errors: &mut Vec<FieldError>) {
    if icon.is_some_and(|i| {
        !(1..=40).contains(&i.len())
            || !i
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }) {
        errors.push(FieldError::new(field, "invalid_icon", "Use an icon name."));
    }
}

/// Longest line under a block's title.
pub(crate) const MAX_DESCRIPTION: usize = 300;

pub(crate) fn check_description(field: String, text: &str, errors: &mut Vec<FieldError>) {
    if text.trim().chars().count() > MAX_DESCRIPTION {
        errors.push(FieldError::new(
            field,
            "too_long",
            format!("Use at most {MAX_DESCRIPTION} characters."),
        ));
    }
}

pub(crate) fn check_title(field: String, title: &str, errors: &mut Vec<FieldError>) {
    if title.chars().count() > 200 {
        errors.push(FieldError::new(
            field,
            "too_long",
            "Use at most 200 characters.",
        ));
    }
}

pub(crate) fn check_header_design(
    prefix: &str,
    header: &HeaderDesign,
    errors: &mut Vec<FieldError>,
) {
    let field = |name: &str| {
        if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}.{name}")
        }
    };
    if let Some(title) = &header.cover_title {
        check_title(field("cover_title"), title, errors);
    }
    check_key(
        field("cover_title_key"),
        header.cover_title_key.as_deref(),
        errors,
    );
    if header
        .actions_max_visible
        .is_some_and(|n| n > MAX_VISIBLE_ACTIONS)
    {
        errors.push(FieldError::new(
            field("actions_max_visible"),
            "invalid_range",
            format!("Use 0 to {MAX_VISIBLE_ACTIONS}."),
        ));
    }
    if header.search_scope.as_deref().is_some_and(|s| {
        !(1..=32).contains(&s.len())
            || !s
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    }) {
        errors.push(FieldError::new(
            field("search_scope"),
            "invalid_name",
            "Use lowercase letters, digits and dashes.",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patterns_match_and_rank() {
        let post = Pattern::parse("/posts/{id}").unwrap();
        let fixed = Pattern::parse("/posts/new").unwrap();
        assert_eq!(
            post.matches(&["posts", "42"])
                .unwrap()
                .get("id")
                .map(String::as_str),
            Some("42")
        );
        assert!(post.matches(&["posts"]).is_none());
        assert!(fixed.specificity() > post.specificity());
        assert!(Pattern::parse("/").unwrap().matches(&[]).is_some());
        assert!(reserved_path("/api/v1/x") && reserved_path("/messenger"));
        assert!(reserved_path("/messages") && reserved_path("/messages/12/details"));
        assert!(reserved_path("/threads") && reserved_path("/threads/12"));
        assert!(!reserved_path("/") && !reserved_path("/apiary") && !reserved_path("/login"));
        for bad in [
            "posts",
            "/Posts",
            "/a//b",
            "/{id}/{id}",
            "/x/{ID}",
            "/a/b?c",
        ] {
            assert!(Pattern::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn endpoints_fill_paths_and_queries() {
        let params = json!({ "id": "7", "limit": 5, "sort": "top", "none": null });
        assert_eq!(
            endpoint_url("/profiles/{id}/timeline", params.as_object().unwrap()).unwrap(),
            "/profiles/7/timeline?limit=5&sort=top"
        );
        let hostile = json!({ "id": "../admin?x=1" });
        assert_eq!(
            endpoint_url("/posts/{id}", hostile.as_object().unwrap()).unwrap(),
            "/posts/..%2Fadmin%3Fx%3D1"
        );
        assert!(endpoint_url("/posts/{id}", &Map::new()).is_err());
        let dots = json!({ "id": ".." });
        assert!(endpoint_url("/posts/{id}", dots.as_object().unwrap()).is_err());
        // A list repeats its name, as the API reads a list from a query.
        let lists = json!({ "where": ["gender:eq:2", "birthday:age:20..30"], "limit": 3 });
        assert_eq!(
            endpoint_url("/people", lists.as_object().unwrap()).unwrap(),
            "/people?where=gender%3Aeq%3A2&where=birthday%3Aage%3A20..30&limit=3"
        );
        let nested = json!({ "where": [["a"]] });
        assert!(endpoint_url("/people", nested.as_object().unwrap()).is_err());
    }

    #[test]
    fn targets_stay_safe() {
        let route = |p: &str| Target::Route { path: p.into() }.check().is_ok();
        let url = |h: &str| Target::Url { href: h.into() }.check().is_ok();
        assert!(route("/explore") && !route("//evil.example") && !route("explore"));
        assert!(
            url("https://unacms.com") && !url("javascript:alert(1)") && !url("data:text/html,x")
        );
        let act = |a: &str| Target::RowAction { action: a.into() }.check().is_ok();
        assert!(act("graph.follow") && act("identity.dismiss"));
        assert!(!act("follow") && !act("Graph.follow") && !act(".x") && !act("graph."));
    }
}
