//! What an account's standing comes to across the modules.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;

use sqlx::PgPool;
use una_testkit::TestApp;

/// The contact form is all a suspended account may use, whatever a site
/// grants it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn someone_suspended_holds_the_contact_form_alone(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let acl = app.state().ext::<una_acl::Acl>();
    let suspended = una_acl::RoleSet::from_names(["suspended".to_owned()]);
    let given = una_acl::Grant {
        allowed: true,
        quota: None,
    };
    acl.set_grant(app.state().db(), "suspended", "posts.create", Some(given))
        .await
        .unwrap();
    let held: Vec<&str> = acl
        .specs()
        .iter()
        .map(|s| s.key)
        .filter(|p| acl.grant(&suspended, p).is_some())
        .collect();
    assert_eq!(held, ["contact.send"]);
}
