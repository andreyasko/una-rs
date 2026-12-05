use std::sync::Arc;

use una_kernel::Module;

/// The modules every site runs and the others build on, in registration
/// order: the API's system routes, accounts, permissions, content, profile
/// fields, media, members' data exports, realtime, notifications, search,
/// administration, layout and the web app's pages.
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

/// The platform's modules and then every feature module, in registration
/// order: what the `una` binary runs. A site adds its own after these and
/// turns off the optional ones it doesn't want at runtime; the platform's
/// migrations reach into the feature modules' tables, so none of them can
/// be left out of the build.
pub fn standard_modules() -> Vec<Arc<dyn Module>> {
    let mut modules = platform_modules();
    modules.extend([
        Arc::new(una_groups::GroupsModule) as Arc<dyn Module>,
        Arc::new(una_posts::PostsModule),
        Arc::new(una_discussions::DiscussionsModule),
        Arc::new(una_timeline::TimelineModule),
        Arc::new(una_invites::InvitesModule),
        Arc::new(una_files::PhotosModule),
        Arc::new(una_files::VideosModule),
        Arc::new(una_files::FilesModule),
        Arc::new(una_albums::AlbumsModule),
        Arc::new(una_events::EventsModule),
        Arc::new(una_agents::AgentsModule),
        Arc::new(una_messages::MessagesModule),
        Arc::new(una_payments::PaymentsModule),
    ]);
    modules
}
