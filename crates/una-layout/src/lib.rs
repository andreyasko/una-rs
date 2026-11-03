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
mod forms;
pub mod model;
mod resolve;

use serde::{Deserialize, Serialize};
use una_kernel::{AppState, BlockSpec, Manifest, Module, Registrar};

pub use forms::FormBlock;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use resolve::{Menu, ResolvedPage};

pub const TEXT: &str = "layout.text";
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
        // Titles and labels of the starting site's pages, blocks and menus.
        r.translations("en", include_str!("../i18n/en.json"));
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
                .merge(admin::routes()),
        );
    }
}

/// Parameters of a text block.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TextParams {
    /// Rich text; sanitized when the page is saved.
    pub body_html: String,
}

/// Parameters of a menu block.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MenuParams {
    pub menu: String,
}

pub(crate) enum Kind<'a> {
    Text,
    Menu,
    Data(&'a BlockSpec),
}

pub(crate) fn kind<'a>(state: &'a AppState, name: &str) -> Option<Kind<'a>> {
    match name {
        TEXT => Some(Kind::Text),
        MENU => Some(Kind::Menu),
        _ => state
            .blocks()
            .iter()
            .find(|b| b.kind == name)
            .map(Kind::Data),
    }
}
