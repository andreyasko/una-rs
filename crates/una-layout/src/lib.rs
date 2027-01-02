//! Server-driven pages, menus and forms.
//!
//! A page is a URI pattern, a layout and blocks placed in its cells. Each
//! block is a type a module registered (or one of two built-in types: text
//! and menu) with parameters checked against that type when the page is
//! saved. `GET /layout/resolve` returns the page with every block's first
//! page of data, fetched through the API routes in this process as the
//! same viewer, so each block shows exactly what its endpoint would show
//! and a failing block doesn't break the page.
//!
//! UNA kept pages, blocks and menus in tables of service-call strings and
//! serialized PHP, called services by name at render time, and rendered
//! HTML on the server. Here the database never names code to run.

mod admin;
mod cache;
mod forms;
pub mod model;

pub mod permissions {
    /// Save views of the sections' lists of one's own (`POST /me/saved-views`).
    pub const SAVE_VIEWS: &str = "layout.save_views";
}
mod navigation;
mod profile_tabs;
mod resolve;
mod saved;
mod splash;
mod tabs;
mod views;

use serde::{Deserialize, Serialize};
use una_kernel::{AppState, BlockSpec, Manifest, Module, Registrar, SettingsGroup};

pub use forms::{FormBlock, FormsSettings, LabelStyle};
pub use navigation::{
    FooterStyle, HeaderWidth, ItemCount, MAX_BAR_ITEMS, NavArrangement, NavOrientation, Navigation,
    NavigationLayout, NavigationSettings,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use resolve::{Menu, ResolvedPage};

/// What the importer writes pages and menu items with: the checks and the
/// writes Studio's saves make, so an imported page is stored exactly as
/// one saved in Studio would be.
pub mod import {
    pub use crate::admin::{
        BlockDefinition, BlockInput, LinkInput, MAX_BLOCKS, MAX_ITEMS, PageDefinition, PageInput,
        check_block, check_menu_item, insert_menu_item, page_definition, save_page, validate_page,
    };
    pub use crate::model::{RESERVED_PATHS, reserved_path};
}
pub use splash::{Splash, SplashSettings, SplashText};

pub const TEXT: &str = "layout.text";
/// A landing's words and picture: the title, the line under it and the illustration beside them.
pub const INTRO: &str = "layout.intro";
pub const MENU: &str = "layout.menu";

pub struct LayoutModule;

impl Module for LayoutModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "layout",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity", "admin"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_admin::SettingsChecks>();
        r.requires::<una_identity::RowActions>();
        r.requires::<una_social::kind::Paths>();
        r.requires::<una_identity::export::ExportSources>();
        // Titles and labels of the starting site's pages, blocks and menus.
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        r.settings::<LayoutSettings>();
        r.settings::<SplashSettings>();
        r.settings::<FormsSettings>();
        r.settings::<NavigationSettings>();
        // A page a client keeps, in the change stream (views.rs).
        r.sync_type(una_kernel::PayloadSpec::of::<resolve::ResolvedPage>(
            views::PAGE,
            "An item's, a profile's or a group's page, as `resolvePage` answers it for the web, named by what it is about.",
        ));
        // A member's own views of the lists (saved.rs).
        r.permission(una_kernel::PermissionSpec {
            key: permissions::SAVE_VIEWS,
            description: "Save views of the sections' lists of one's own, shown as tabs.",
            granted_to: una_kernel::roles::MEMBERS,
            quota: None,
            sensitive: false,
        });
        r.sync_type(una_kernel::PayloadSpec::of::<saved::SavedViews>(
            saved::SAVED_VIEWS,
            "The acting profile's saved views of the sections' lists, as `listSavedViews` answers them, named by the profile.",
        ));
        r.install(|state: AppState| async move {
            views::install(&state);
            state
                .ext::<una_identity::export::ExportSources>()
                .install(std::sync::Arc::new(profile_tabs::ViewsExport))
        });
        r.install(|state: AppState| async move {
            state.ext::<una_admin::SettingsChecks>().install(
                <NavigationSettings as una_kernel::SettingsGroup>::KEY,
                std::sync::Arc::new(navigation::check_menus),
            );
            Ok(())
        });
        r.extension(|state: AppState| async move {
            let cache = cache::LayoutCache::default();
            cache.reload(state.db()).await?;
            Ok(cache)
        });
        r.extension(|_: AppState| async {
            Ok(una_kernel::layout::GuestPages(resolve::may_have_for_guests))
        });
        r.extension(|_: AppState| async { Ok(una_media::PageCovers(resolve::shows_cover)) });
        r.on(
            "forget_saved_views",
            |state: AppState,
             e: una_kernel::Envelope<una_identity::events::ProfileDeleted>| async move {
                saved::forget(&state, e.event.profile_id).await
            },
        );
        // Once every module has declared its row actions and menus: the
        // action menus' items, for the lists.
        r.install(|state: AppState| async move { cache::reload(&state).await });
        r.on_change("layout", |state: AppState| async move {
            cache::reload(&state).await
        });
        r.on("forget_profile", profile_tabs::forget);
        // A profile's `visible_to` changed (a trigger on `profiles` says so):
        // a page kept for guests may show what the profile no longer lets
        // them see.
        r.on_change(cache::GUEST_PAGES_STALE, |state: AppState| async move {
            state.ext::<cache::LayoutCache>().clear_guests();
            Ok(())
        });
        r.block(BlockSpec::new::<FormBlock>(
            "layout.form",
            "A form, filled with the item's values on edit pages.",
            "/forms/{name}",
            false,
        ));
        r.routes(
            OpenApiRouter::new()
                .merge(resolve::routes())
                .merge(forms::routes())
                .merge(navigation::routes())
                .merge(saved::routes())
                .merge(profile_tabs::routes())
                .merge(tabs::routes())
                .merge(admin::routes()),
        );
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct LayoutSettings {
    /// Seconds a page resolved for guests is answered from memory; guests
    /// all see the same page. 0 resolves every request.
    pub guest_cache_seconds: u32,
}

impl Default for LayoutSettings {
    fn default() -> Self {
        Self {
            guest_cache_seconds: 5,
        }
    }
}

impl SettingsGroup for LayoutSettings {
    const KEY: &'static str = "layout";

    fn validate(&self) -> std::result::Result<(), Vec<una_core::FieldError>> {
        if self.guest_cache_seconds > 300 {
            return Err(vec![una_core::FieldError::new(
                "guest_cache_seconds",
                "out_of_range",
                "Must be 0 to 300.",
            )]);
        }
        Ok(())
    }
}

/// Parameters of a text block.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TextParams {
    /// Rich text; sanitized when the page is saved. `{site_title}` is
    /// replaced by the site's name when the page is resolved.
    pub body_html: String,
    /// The body in other languages, by locale (`ru`, `pt-BR`). Clients show
    /// the viewer's language and fall back to `body_html`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub translations: std::collections::BTreeMap<String, String>,
}

/// Locales a text block can hold besides its default body.
pub(crate) const MAX_TRANSLATIONS: usize = 40;

/// A locale tag such as `en`, `pt-BR` or `zh-Hant`.
pub(crate) fn valid_locale(tag: &str) -> bool {
    let mut parts = tag.split('-');
    let first = parts.next().unwrap_or_default();
    (2..=3).contains(&first.len())
        && first.bytes().all(|b| b.is_ascii_lowercase())
        && parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// An intro's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IntroText {
    pub title: String,
    #[serde(default)]
    pub slogan: String,
    /// The button's label, when it differs from the default's.
    #[serde(default)]
    pub action: Option<String>,
}

/// The picture a landing's intro shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum IntroPicture {
    /// Basic shapes above the words.
    #[default]
    Shapes,
    /// A phone with a sample feed, beside the words on a wide screen.
    Phone,
}

/// The button under an intro's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IntroAction {
    pub label: String,
    /// A path on this site (`/contact`), or an http or https address.
    pub href: String,
}

/// Parameters of an intro block, the words a landing opens with (UNA's
/// splash's, set in its Designer). Plain text: `{site_title}` is replaced
/// by the site's name when the page is resolved. Members see a way to
/// their dashboard under it, guests the page's sign-in form beside it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IntroParams {
    pub title: String,
    #[serde(default)]
    pub slogan: String,
    /// Whether the words come with a picture.
    #[serde(default = "yes")]
    pub illustration: bool,
    /// Which picture.
    #[serde(default)]
    pub picture: IntroPicture,
    /// A button under the words, such as "Get in touch". None without it.
    #[serde(default)]
    pub action: Option<IntroAction>,
    /// The words in other languages, by locale (`ru`, `pt-BR`).
    /// Clients show the viewer's language and fall back to the defaults.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub translations: std::collections::BTreeMap<String, IntroText>,
}

fn yes() -> bool {
    true
}

/// Parameters of a menu block.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MenuParams {
    pub menu: String,
}

pub(crate) enum Kind<'a> {
    Text,
    Intro,
    Menu,
    Data(&'a BlockSpec),
}

pub(crate) fn kind<'a>(state: &'a AppState, name: &str) -> Option<Kind<'a>> {
    match name {
        TEXT => Some(Kind::Text),
        INTRO => Some(Kind::Intro),
        MENU => Some(Kind::Menu),
        _ => state
            .blocks()
            .iter()
            .find(|b| b.kind == name)
            .map(Kind::Data),
    }
}
