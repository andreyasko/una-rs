//! Profile fields: what a person's or an organization's profile says
//! beyond its name, handle and description, as UNA's profile forms do.
//!
//! - Definitions and their lists are rows (`field_defs`, `field_lists`,
//!   `field_list_values`), never columns, so adding a field changes no
//!   table. UNA's standard fields are seeded; they may be hidden but not
//!   deleted. Every server keeps them in memory ([`Definitions`]) and reads
//!   them again when the database says they changed.
//! - Values are typed rows, one per value (`profile_field_values`), each
//!   with the audience that may see it. They are checked here and saved by
//!   identity's profile writes in the same transaction, through the
//!   [`una_identity::ProfileFieldsHook`] this module installs.
//! - Labels are catalog keys: `form.fields.<name>` for a field and
//!   `list.<list>.<value>` for a choice.

mod api;
mod defs;
mod values;

use std::sync::Arc;

use una_kernel::{AppState, Manifest, Module, PermissionSpec, Registrar, roles};

pub use api::{FieldChoice, ProfileField};
pub use defs::{
    Definitions, FieldDef, FieldDisplay, FieldForm, FieldRules, FieldType, ListValues, MAX_CHOICES,
    MAX_FIELDS_PER_FORM, MAX_PATTERN_CHARS, MAX_TEXT_CHARS, Snapshot,
};

pub mod permissions {
    /// Choosing who sees one's own field values, UNA's "set form fields privacy".
    pub const SET_PRIVACY: &str = "fields.set_privacy";
}

pub struct FieldsModule;

impl Module for FieldsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "fields",
            version: env!("CARGO_PKG_VERSION"),
            // Every profile write passes its fields here.
            core: true,
            depends_on: &["identity", "acl"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|state: AppState| async move { Definitions::load(state.db()).await });
        r.on_change(defs::CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<Definitions>().reload(state.db()).await
        });
        r.install(|state: AppState| async move {
            state
                .ext::<una_identity::ProfileFields>()
                .install(Arc::new(values::Hook));
            Ok(())
        });
        r.permission(PermissionSpec {
            key: permissions::SET_PRIVACY,
            description: "Choose who sees each of one's profile fields, where a field lets its owner choose.",
            // UNA grants it to every signed-in level, unconfirmed and pending ones too.
            granted_to: &[
                roles::UNCONFIRMED,
                roles::PENDING,
                roles::MEMBER,
                roles::PREMIUM,
                roles::MODERATOR,
                roles::ADMIN,
            ],
            quota: None,
        });
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
    }
}
