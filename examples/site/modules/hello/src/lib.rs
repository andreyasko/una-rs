//! A guestbook: members leave a short greeting and anyone reads them,
//! newest first. It is the smallest module a site adds to una-rs, with one
//! of each piece a module outside the tree brings: routes, a table in its
//! own migrations, a section of `una.toml`, a permission, a problem code
//! and a part of a member's export of their data.

mod api;
mod export;

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::migrate::Migrator;
use una_identity::export::ExportSources;
use una_kernel::{AppState, Manifest, Module, PermissionSpec, Registrar, roles};

pub use api::{Greeting, NewGreeting};

/// The module's tables, applied by `migrate` with the platform's in one
/// version order.
static MIGRATIONS: Migrator = sqlx::migrate!();

pub mod permissions {
    pub const GREET: &str = "hello.greet";
}

/// Answered when a profile already has as many greetings as
/// `[hello] max_greetings` allows.
pub const LIMIT_REACHED: &str = "hello_limit_reached";

/// The `[hello]` section of `una.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct HelloConfig {
    /// Greetings one profile may keep at a time.
    pub max_greetings: u32,
}

impl Default for HelloConfig {
    fn default() -> Self {
        Self { max_greetings: 3 }
    }
}

/// The section as it was read at startup, so a request doesn't parse it.
struct Limits(HelloConfig);

pub struct HelloModule;

impl Module for HelloModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "hello",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["acl", "identity"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<ExportSources>();
        r.config::<HelloConfig>("hello");
        r.problem_code(LIMIT_REACHED);
        r.permission(PermissionSpec {
            key: permissions::GREET,
            description: "Leave greetings in the guestbook.",
            granted_to: roles::MEMBERS,
            quota: None,
            sensitive: false,
        });
        r.extension(|state: AppState| async move {
            Ok(Limits(state.config().section::<HelloConfig>("hello")?))
        });
        r.install(|state: AppState| async move {
            state
                .ext::<ExportSources>()
                .install(Arc::new(export::HelloExport))
        });
        r.routes(api::routes());
    }

    fn migrations(&self) -> Option<&'static Migrator> {
        Some(&MIGRATIONS)
    }
}
