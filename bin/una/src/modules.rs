use std::sync::Arc;

use una_kernel::Module;

/// Every module compiled into this binary, in registration order. Sites
/// enable or disable the optional ones at runtime.
pub fn all() -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(una_api::SystemModule),
        Arc::new(una_acl::AclModule),
        Arc::new(una_mail::MailModule),
        Arc::new(una_identity::IdentityModule),
        Arc::new(una_graph::GraphModule),
        Arc::new(una_content::ContentModule),
        Arc::new(una_social::SocialModule),
        Arc::new(una_media::MediaModule),
        Arc::new(una_realtime::RealtimeModule),
        Arc::new(una_notify::NotifyModule),
        Arc::new(una_search::SearchModule),
        Arc::new(una_admin::AdminModule),
        Arc::new(una_layout::LayoutModule),
        Arc::new(una_groups::GroupsModule),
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
    ]
}
