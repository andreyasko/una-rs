//! Zero-DDL Runtime Type Kernel (`una-types`):
//!
//! Declarative, versioned `TypeManifest` definitions stored as rows over one
//! shared `type_items` table with fixed, pre-indexed typed slot columns
//! (`text_slot_1..3`, `num_slot_1..2`, `time_slot_1`, `ref_slot_1`) plus
//! validated `jsonb` data. Publishing a manifest exposes keyset CRUD routes,
//! feed cards (`CardSource` / `content_docs`), moderation, comments, reactions,
//! and live `config.changed` client updates with zero runtime DDL.

mod admin;
mod export;
mod items;
mod packs;
pub mod schema;
mod signals;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use una_content::{Card, CardSource, Cards};
use una_core::Id;
use una_kernel::{AppState, Manifest, Module, PermissionSpec, Quota, Registrar, roles};
use utoipa_axum::router::OpenApiRouter;

pub use schema::{
    PublicTypeInfo, TypeFieldKind, TypeFieldSpec, TypeManifestInfo, TypeManifestStatus,
    TypeRegistry, TypeSlot,
};

pub const KIND: &str = "type_item";

pub mod permissions {
    pub const CREATE: &str = "types.create";
    pub const EDIT_ANY: &str = "types.edit_any";
    pub const DELETE_ANY: &str = "types.delete_any";
    pub const MODERATE: &str = "types.moderate";
}

pub(crate) const SPEC: una_social::kind::KindSpec = una_social::kind::KindSpec {
    kind: KIND,
    noun: "type item",
    plural: "type items",
    create: permissions::CREATE,
    edit_any: permissions::EDIT_ANY,
    delete_any: permissions::DELETE_ANY,
    spam_kind: "comment",
    review_exempt: permissions::MODERATE,
    path: "/types/{id}",
};

pub struct TypesModule;

impl Module for TypesModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "types",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity", "acl", "content", "social", "realtime", "admin"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Cards>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_social::ModerationRegistry>();
        r.extension(|state: AppState| async move {
            let registry = TypeRegistry::default();
            registry.reload(&state).await?;
            Ok(registry)
        });
        r.extension(|_state: AppState| async move {
            Ok(una_kernel::ClientTypesInfo::new(|s: &AppState| {
                s.ext::<TypeRegistry>()
                    .list_enabled()
                    .into_iter()
                    .map(|t| una_kernel::ClientTypeInfo {
                        type_key: t.type_key,
                        version: t.version,
                        label_en: t.label_en,
                        label_ru: t.label_ru,
                        plural_en: t.plural_en,
                        plural_ru: t.plural_ru,
                        icon: t.icon,
                        field_count: t.fields.len() as u32,
                    })
                    .collect()
            }))
        });
        r.on_change(schema::CHANGE_TOPIC, |state: AppState| async move {
            state.ext::<TypeRegistry>().reload(&state).await
        });
        r.install(|state: AppState| async move {
            state.ext::<Cards>().install(KIND, Arc::new(TypeItemCards));
            una_social::kind::install_path(&state, &SPEC);
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(export::TypeItemsExport))?;
            state
                .ext::<una_social::ModerationRegistry>()
                .install(KIND, Arc::new(una_social::Announced));
            Ok(())
        });
        r.permission(PermissionSpec {
            key: permissions::CREATE,
            description: "Create items of published custom types.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 60,
                period_secs: 3600,
            }),
            sensitive: false,
        });
        r.permission(PermissionSpec {
            key: permissions::EDIT_ANY,
            description: "Edit anyone's custom type items.",
            granted_to: roles::STAFF,
            quota: None,
            sensitive: false,
        });
        r.permission(PermissionSpec {
            key: permissions::DELETE_ANY,
            description: "Delete anyone's custom type items.",
            granted_to: roles::STAFF,
            quota: None,
            sensitive: false,
        });
        r.permission(PermissionSpec {
            key: permissions::MODERATE,
            description: "Approve or reject custom type items without review.",
            granted_to: roles::STAFF,
            quota: None,
            sensitive: false,
        });
        r.routes(
            OpenApiRouter::new()
                .merge(admin::routes())
                .merge(packs::routes())
                .merge(signals::routes())
                .merge(items::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

struct TypeItemCards;

impl CardSource for TypeItemCards {
    fn table(&self) -> &'static str {
        "type_items"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            if ids.is_empty() {
                return Ok(HashMap::new());
            }
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                "SELECT id, title, summary FROM type_items WHERE id = ANY($1)",
                &raw,
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    (
                        Id::from_raw(r.id),
                        Card {
                            title: Some(r.title),
                            text: r.summary,
                            body_html: None,
                            media_of: Vec::new(),
                        },
                    )
                })
                .collect())
        })
    }
}
