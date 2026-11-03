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
    ]
}
