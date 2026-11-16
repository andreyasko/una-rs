//! A kind of notification can't be registered without the English words
//! its settings page, emails and pushes are made of.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use una_kernel::{Manifest, Module, NoData, NotificationSpec, Registrar, Registry};

struct Bells {
    strings: &'static str,
    email: bool,
}

impl Module for Bells {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "bells",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        let spec = NotificationSpec::new::<NoData>("bells.rang", "A bell rang.");
        r.notification(if self.email { spec.email(true) } else { spec });
        r.translations("en", self.strings);
    }
}

fn build(strings: &'static str, email: bool) -> Result<Registry, String> {
    Registry::build(&[Arc::new(Bells { strings, email }) as Arc<dyn Module>])
        .map_err(|e| e.to_string())
}

#[test]
fn a_kind_needs_its_label() {
    let error = build("{}", false).err().unwrap();
    assert!(
        error.contains("`bells.rang` lacks its English strings: bells.notification.rang.label"),
        "{error}"
    );
    build(
        r#"{"bells.notification.rang.label": "A bell rings"}"#,
        false,
    )
    .unwrap();
}

#[test]
fn a_kind_with_email_needs_its_wording() {
    let error = build(r#"{"bells.notification.rang.label": "A bell rings"}"#, true)
        .err()
        .unwrap();
    assert!(
        error.contains("bells.notification.rang.email.subject, bells.notification.rang.email.body"),
        "{error}"
    );
    let registry = build(
        r#"{
            "bells.notification.rang.label": "A bell rings",
            "bells.notification.rang.email.subject": "{actor} rang",
            "bells.notification.rang.email.body": "{actor} rang a bell on {site}: {link}"
        }"#,
        true,
    )
    .unwrap();
    assert_eq!(registry.notifications()[0].kind, "bells.rang");
}
