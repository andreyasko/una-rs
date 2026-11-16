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
//! - A profile's information (`GET /profiles/{id}/info`, the
//!   `fields.profile_info` block) shows each value to the audience it has,
//!   worked out from the viewer's relation to the owner. A value's audience
//!   is the one stored with it only while its owner may choose; otherwise
//!   it is the field's default as the definition says now
//!   ([`FieldDef::audience_of`]). Values a search may match are marked
//!   `searchable` when written, which goes stale when a definition changes:
//!   search by field (F6) must go by [`FieldDef::searchable_with`], and
//!   must match only public values for guests, never members-only ones.
//! - Admins add, change, order and delete fields and lists (`admin`):
//!   types change only within UNA's related types, values are never
//!   converted (a change they wouldn't fit is refused), standard fields
//!   may be hidden but not deleted, and a deleted field is a tombstone
//!   whose values a job removes in batches before the definition goes.
//! - The profile forms (`identity.register`, `identity.new_profile`,
//!   `identity.profile`) gain the fields when they are served, with the
//!   profile's values and audiences in the edit form: all of them for its
//!   owner, and for staff who may edit it only those they may see.

mod admin;
mod api;
mod defs;
mod forms;
mod read;
mod values;

use std::sync::Arc;

use una_kernel::{
    AppState, BlockSpec, ItemParams, Manifest, Module, PermissionSpec, Registrar, roles,
};

pub use admin::{MAX_LIST_VALUES, MAX_LISTS};
pub use api::{FieldChoice, ProfileField};
pub use defs::{
    Definitions, FieldDef, FieldDisplay, FieldForm, FieldRules, FieldType, ListValues, MAX_CHOICES,
    MAX_FIELDS_PER_FORM, MAX_PATTERN_CHARS, MAX_TEXT_CHARS, Snapshot,
};
pub use read::{InfoField, ProfileInfo};

pub mod permissions {
    /// Choosing who sees one's own field values, UNA's "set form fields privacy".
    pub const SET_PRIVACY: &str = "fields.set_privacy";
    /// Seeing every field value of every profile, whatever its audience.
    pub const VIEW_HIDDEN: &str = "fields.view_hidden";
}

pub struct FieldsModule;

impl Module for FieldsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "fields",
            version: env!("CARGO_PKG_VERSION"),
            // Every profile write passes its fields here.
            core: true,
            // Relations to a profile's owner decide who sees its values.
            depends_on: &["identity", "acl", "graph"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.extension(|state: AppState| async move { Definitions::load(state.db()).await });
        r.on_change(defs::CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<Definitions>().reload(state.db()).await
        });
        r.extension(|state: AppState| async move { Ok(read::ProfileValues::new(&state)) });
        r.on_change_detail(
            read::VALUES_CHANGED,
            |state: AppState, profile: Option<String>| async move {
                if let Some(values) = state.try_ext::<read::ProfileValues>() {
                    values.changed(profile.as_deref());
                }
                Ok(())
            },
        );
        for (name, form) in forms::ProfileForm::ALL {
            r.extend_form(name, form);
        }
        r.block(BlockSpec::new::<ItemParams>(
            "fields.profile_info",
            "A profile's information: the values of its fields the viewer may see.",
            "/profiles/{id}/info",
            false,
        ));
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
        r.permission(PermissionSpec {
            key: permissions::VIEW_HIDDEN,
            description: "See every value of every profile's fields, whoever its owner lets see it.",
            // UNA lets only administrators past field privacy; moderators
            // see what their relation to the owner reaches.
            granted_to: &[roles::ADMIN],
            quota: None,
        });
        r.routes(api::routes());
        r.routes(admin::routes());
        r.job::<admin::PurgeField>();
        r.job::<admin::PurgeDeleted>();
        // Fields whose purge gave up, daily.
        r.cron("fields.purge_deleted", "0 50 3 * * *", admin::PurgeDeleted);
        r.translations("en", include_str!("../i18n/en.json"));
    }
}
