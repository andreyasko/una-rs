use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::bail;
use una_kernel::Module;

/// The parts of a member's export that the standard modules make, and the
/// names the archive keeps: a site's module can't have one of these.
pub const PLATFORM_EXPORTS: &[&str] = &[
    "account",
    "agents",
    "albums",
    "audit",
    "contact",
    "content",
    "discussions",
    "events",
    "file_items",
    "files",
    "graph",
    "groups",
    "manifest",
    "media",
    "messages",
    "notifications",
    "payments",
    "people",
    "posts",
    "studio",
    "threads",
    "type_items",
    "views",
];

/// The modules every site runs and the others build on, in registration
/// order: the API's system routes, accounts, permissions, content, profile
/// fields, media, members' data exports, realtime, notifications, search,
/// administration, runtime types, layout and the web app's pages.
pub fn platform_modules() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(una_api::SystemModule),
        Arc::new(una_acl::AclModule),
        Arc::new(una_mail::MailModule),
        Arc::new(una_identity::IdentityModule),
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_fields::FieldsModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_export::ExportModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_search::SearchModule),
        Arc::new(una_admin::AdminModule),
        Arc::new(una_types::TypesModule),
        Arc::new(una_layout::LayoutModule),
        Arc::new(una_web::WebModule),
    ]
}

/// The platform's modules and then every compiled-in feature module, in
/// registration order: what the `una` binary runs.
///
/// A custom site binary can compile out unused feature modules by setting
/// `default-features = false` on `una-server` and enabling only the features
/// it wants, or filter them declaratively with [`ModuleSet`].
pub fn standard_modules() -> Vec<Arc<dyn Module>> {
    #[allow(unused_mut, reason = "without any feature nothing is added")]
    let mut modules = platform_modules();
    #[cfg(feature = "groups")]
    modules.push(Arc::new(una_groups::GroupsModule));
    #[cfg(feature = "posts")]
    modules.push(Arc::new(una_posts::PostsModule));
    #[cfg(feature = "discussions")]
    modules.push(Arc::new(una_discussions::DiscussionsModule));
    #[cfg(feature = "timeline")]
    modules.push(Arc::new(una_timeline::TimelineModule));
    #[cfg(feature = "invites")]
    modules.push(Arc::new(una_invites::InvitesModule));
    #[cfg(feature = "contact")]
    modules.push(Arc::new(una_contact::ContactModule));
    #[cfg(feature = "files")]
    modules.extend([
        Arc::new(una_files::PhotosModule) as Arc<dyn Module>,
        Arc::new(una_files::VideosModule),
        Arc::new(una_files::FilesModule),
    ]);
    #[cfg(feature = "albums")]
    modules.push(Arc::new(una_albums::AlbumsModule));
    #[cfg(feature = "events")]
    modules.push(Arc::new(una_events::EventsModule));
    #[cfg(feature = "agents")]
    modules.push(Arc::new(una_agents::AgentsModule));
    #[cfg(feature = "messages")]
    modules.push(Arc::new(una_messages::MessagesModule));
    #[cfg(feature = "payments")]
    modules.push(Arc::new(una_payments::PaymentsModule));
    #[cfg(feature = "threads")]
    modules.push(Arc::new(una_threads::ThreadsModule));
    #[cfg(feature = "workspaces")]
    modules.push(Arc::new(una_workspaces::WorkspacesModule));
    modules
}

/// Composable builder for a site's module list.
///
/// Lets a site start from [`ModuleSet::standard`] or [`ModuleSet::platform`],
/// drop unused optional feature modules with [`ModuleSet::without`], append
/// custom site modules with [`ModuleSet::with`], and validate dependency
/// closure before passing the result to [`crate::Site::new`].
pub struct ModuleSet {
    modules: Vec<Arc<dyn Module>>,
    excluded: BTreeSet<String>,
}

impl ModuleSet {
    /// Starts with [`standard_modules`].
    pub fn standard() -> Self {
        Self {
            modules: standard_modules(),
            excluded: BTreeSet::new(),
        }
    }

    /// Starts with [`platform_modules`] only (no optional feature modules).
    pub fn platform() -> Self {
        Self {
            modules: platform_modules(),
            excluded: BTreeSet::new(),
        }
    }

    /// Drops an optional (non-core) module by manifest name (e.g. `"events"`).
    pub fn without(mut self, name: impl Into<String>) -> Self {
        self.excluded.insert(name.into());
        self
    }

    /// Appends a custom site module after the platform/standard modules.
    pub fn with(mut self, module: Arc<dyn Module>) -> Self {
        self.modules.push(module);
        self
    }

    /// Validates exclusions and module dependencies and returns the module list.
    pub fn build(self) -> anyhow::Result<Vec<Arc<dyn Module>>> {
        let mut kept = Vec::with_capacity(self.modules.len());
        let mut seen = BTreeSet::new();
        for module in self.modules {
            let m = module.manifest();
            seen.insert(m.name.to_owned());
            if self.excluded.contains(m.name) {
                if m.core {
                    bail!("core platform module `{}` cannot be excluded", m.name);
                }
                continue;
            }
            kept.push(module);
        }
        for dropped in &self.excluded {
            if !seen.contains(dropped) {
                bail!("cannot exclude unknown module `{dropped}`");
            }
        }
        let active: BTreeSet<&str> = kept.iter().map(|m| m.manifest().name).collect();
        for module in &kept {
            let m = module.manifest();
            for dep in m.depends_on {
                if !active.contains(dep) {
                    bail!(
                        "module `{}` requires `{dep}`, which is not included in this ModuleSet",
                        m.name
                    );
                }
            }
        }
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_set_drops_unused_optional_modules_and_enforces_deps() {
        let minimal = ModuleSet::platform().build().expect("platform builds");
        assert_eq!(minimal.len(), 17);
        assert!(una_kernel::Registry::build(&minimal).is_ok());

        // Core modules cannot be dropped.
        let err = ModuleSet::standard()
            .without("identity")
            .build()
            .err()
            .expect("core module refused");
        assert!(err.to_string().contains("core platform module"));

        // Unknown module name is refused.
        let err = ModuleSet::standard()
            .without("no_such_module")
            .build()
            .err()
            .expect("unknown refused");
        assert!(err.to_string().contains("unknown module"));

        #[cfg(all(feature = "events", feature = "albums", feature = "files"))]
        {
            // Dropping leaf optional modules works cleanly.
            let lean = ModuleSet::standard()
                .without("events")
                .without("albums")
                .build()
                .expect("leaf modules drop cleanly");
            assert!(lean.iter().all(|m| m.manifest().name != "events"));
            assert!(lean.iter().all(|m| m.manifest().name != "albums"));
            assert!(una_kernel::Registry::build(&lean).is_ok());

            // Dropping `photos` while keeping `albums` (which depends on `photos`) fails.
            let dep_err = ModuleSet::standard()
                .without("photos")
                .build()
                .err()
                .expect("dependency violation caught");
            assert!(dep_err.to_string().contains("requires `photos`"));
        }
    }
}
