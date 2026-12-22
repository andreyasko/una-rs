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
//!   ([`FieldDef::audience_of`]). A field limited to some roles
//!   (`visible_to`) is read, offered in forms and written only by holders
//!   of one of them, its owner included, as UNA's level masks bind every
//!   viewer ([`FieldDef::open_to`]); staff with `fields.view_hidden` pass.
//! - People and profiles are found by their fields (`where` on
//!   `GET /people` and `GET /search/profiles`, `filter`): the conditions
//!   are resolved against the definitions in memory into arrays identity's
//!   and search's queries bind, one query a page whatever their number.
//!   Only fields that are searchable and shown on profiles (in their
//!   information or on their card) may be named, and a value matches only
//!   where [`FieldDef::searchable_with`] says it may, as the definition is
//!   now: public values for everyone, members-only ones once signed in,
//!   and none for followers, friends or the owner alone, for anyone. Text
//!   `eq` is exact, case included. Conditions on one single-valued field
//!   that contradict each other match no one without a query. A page reads
//!   the values of a condition few profiles meet, or else walks a bounded
//!   number of profiles and may end short of `limit`, cursor set. The
//!   profiles search block takes no `where`; search by words with `where`
//!   is led by the words. The
//!   column `profile_field_values.searchable`, which recorded this when a
//!   value was written and went stale when a field changed, is no longer
//!   written or read.
//! - Admins add, change, order and delete fields and lists (`admin`):
//!   types change only within UNA's related types, values are never
//!   converted (a change they wouldn't fit is refused), standard fields
//!   may be hidden but not deleted, and a deleted field is a tombstone
//!   whose values a job removes in batches before the definition goes.
//! - `una import` brings UNA's fields (`una-importer`'s `fields`): its
//!   standard inputs onto the seeded definitions, the site's own as custom
//!   ones, their pre-lists, captions and values, each value checked by
//!   [`check_value`] as a profile write checks it. Definitions an admin made
//!   or changed here are left as they are. Not imported: location, file and
//!   nested-form inputs, UNA's search forms and checkers other than lengths
//!   and ages.
//! - The profile forms (`identity.register`, `identity.new_profile`,
//!   `identity.profile`) gain the fields when they are served, with the
//!   profile's values and audiences in the edit form: all of them for its
//!   owner, and for staff who may edit it only those they may see.

mod admin;
mod api;
mod defs;
mod filter;
mod forms;
mod read;
mod values;

use std::sync::Arc;

use una_kernel::{
    AppState, BlockSpec, ItemParams, Manifest, Module, PermissionSpec, Registrar, roles,
};

pub use admin::{
    MAX_HELP_CHARS, MAX_LABEL_CHARS, MAX_LIST_VALUES, MAX_LISTS, tombstone, valid_list_key,
    valid_name as valid_field_name, valid_value as valid_list_value,
};
pub use api::{FieldChoice, ProfileField};
pub use defs::{
    Definitions, FieldDef, FieldDisplay, FieldForm, FieldRules, FieldType, ListValues, MAX_CHOICES,
    MAX_FIELDS_PER_FORM, MAX_PATTERN_CHARS, MAX_TEXT_CHARS, Snapshot,
};
pub use filter::{MAX_ANY_VALUES, MAX_EQ_TEXT_BYTES};
pub use read::{InfoField, ProfileInfo};
pub use values::{Cell as StoredCell, Stored as StoredValue, check_value};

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
        r.requires::<una_acl::Acl>();
        r.requires::<una_identity::ProfileFields>();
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
            granted_to: roles::SIGNED_IN,
            quota: None, sensitive: false,
        });
        // UNA lets only administrators past field privacy. Sensitive here:
        // nobody holds it until a site grants it, and reading a profile's
        // hidden values takes an elevation, each read audited.
        r.permission(PermissionSpec {
            key: permissions::VIEW_HIDDEN,
            description: "See every value of every profile's fields, whoever its owner lets see it, opened with a stated reason, each read recorded.",
            granted_to: &[],
            quota: None,
            sensitive: true,
        });
        r.routes(api::routes());
        r.routes(admin::routes());
        r.job::<admin::PurgeField>();
        r.job::<admin::PurgeDeleted>();
        // Fields whose purge gave up, daily.
        r.cron("fields.purge_deleted", "0 50 3 * * *", admin::PurgeDeleted);
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        // The labels of custom fields, lists and their values are stored
        // as the site's wording by this module's admin API.
        r.labels("form.fields.");
        r.labels("list.");
    }
}
