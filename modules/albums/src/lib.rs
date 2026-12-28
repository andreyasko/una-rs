//! Albums: a titled, ordered list of photos and videos.
//!
//! - The media of an album are photo and video items of the photos and
//!   videos modules, so each keeps its own page, comments, reactions and
//!   views, as album media did in UNA. They're listed in their album only,
//!   share its audience (changing the album's changes theirs) and have no
//!   activity of their own: the album is posted once.
//! - The cover is the first item, as in UNA, which never let anyone pick one.
//! - Deleting an album deletes its media, as UNA did.
//!
//! Not ported: moving media between albums, reordering, and the
//! "added media" timeline entries UNA made for later additions.

mod api;
mod browse;
mod export;
mod view;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_content::{Card, CardSource, Cards};
use una_core::{FieldError, Id};
use una_identity::row_actions::{ALBUM_ROW, RowMenuSpec, lists, subjects};
use una_kernel::{
    AppState, BlockSpec, FieldHint, FormMethod, FormSpec, ItemListParams, ItemParams, Manifest,
    Module, PermissionSpec, Quota, Registrar, SettingsGroup, Widget, roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use view::Album;

pub const KIND: &str = "album";

/// Feeds show this many of an album's photos and videos.
const FEED_PREVIEW: i64 = 4;

pub mod permissions {
    pub const CREATE: &str = "albums.create";
    pub const EDIT_ANY: &str = "albums.edit_any";
    pub const DELETE_ANY: &str = "albums.delete_any";
}

/// Albums as the rules every kind shares see them.
pub(crate) const SPEC: una_social::kind::KindSpec = una_social::kind::KindSpec {
    kind: KIND,
    noun: "album",
    plural: "albums",
    create: permissions::CREATE,
    edit_any: permissions::EDIT_ANY,
    delete_any: permissions::DELETE_ANY,
    spam_kind: "message",
    review_exempt: una_social::permissions::MODERATE,
    path: "/albums/{id}",
};

pub struct AlbumsModule;

impl Module for AlbumsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "albums",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media", "photos", "videos"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Cards>();
        r.requires::<una_identity::RowActions>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_social::ModerationRegistry>();
        r.settings::<AlbumsSettings>();
        install_kind(r);
        declare_permissions(r);
        blocks(r);
        forms(r);
        r.routes(
            OpenApiRouter::new()
                .merge(api::routes())
                .merge(browse::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

fn install_kind(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        state.ext::<Cards>().install(KIND, Arc::new(AlbumCards));
        state
            .ext::<una_identity::RowActions>()
            .declare_menu(RowMenuSpec {
                name: ALBUM_ROW,
                subject: subjects::CONTENT,
                lists: &[lists::ALBUMS],
            });
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::AlbumsExport))?;
        una_social::kind::install_path(&state, &SPEC);
        state
            .ext::<una_social::ModerationRegistry>()
            .install(KIND, Arc::new(AlbumModeration));
        if let Some(holds) = state.try_ext::<una_social::erase::ErasureHolds>() {
            holds.install(Arc::new(AlbumParts));
        }
        Ok(())
    });
}

fn declare_permissions(r: &mut Registrar<'_>) {
    let permission = |key, description, granted_to, quota| PermissionSpec {
        key,
        description,
        granted_to,
        quota,
        sensitive: false,
    };
    r.permission(permission(
        permissions::CREATE,
        "Create albums.",
        roles::MEMBERS,
        Some(Quota {
            count: 30,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::EDIT_ANY,
        "Edit anyone's albums.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::DELETE_ANY,
        "Delete anyone's albums.",
        roles::STAFF,
        None,
    ));
}

fn blocks(r: &mut Registrar<'_>) {
    r.block(
        BlockSpec::new::<browse::ListBlock>(
            "albums.list",
            "Albums, by author or group, in an order.",
            "/albums",
            true,
        )
        .address_params(&["sort", "featured", "period"])
        .searchable(),
    );
    r.block(
        BlockSpec::new::<ItemParams>(
            "albums.view",
            "One album with its description.",
            "/albums/{id}",
            false,
        )
        .item_of("albums.list"),
    );
    r.block(BlockSpec::new::<ItemListParams>(
        "albums.items",
        "An album's photos and videos, in order.",
        "/albums/{id}/items",
        true,
    ));
}

fn forms(r: &mut Registrar<'_>) {
    r.form(FormSpec::new::<api::NewAlbum>(
        "albums.new",
        "Create an album.",
        FormMethod::Post,
        "/albums",
        Some(permissions::CREATE),
        const {
            &[
                FieldHint::new("title", Widget::Text),
                FieldHint::new("text_html", Widget::RichText),
                FieldHint::new("media_ids", Widget::Media).accept("image,video"),
                FieldHint::new("audience", Widget::Select),
                FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                FieldHint::new("comments_enabled", Widget::Toggle),
            ]
        },
    ));
    r.form(
        FormSpec::new::<api::AlbumChanges>(
            "albums.edit",
            "Edit an album.",
            FormMethod::Patch,
            "/albums/{id}",
            None,
            const {
                &[
                    FieldHint::new("title", Widget::Text).required(),
                    FieldHint::new("text_html", Widget::RichText),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("comments_enabled", Widget::Toggle),
                ]
            },
        )
        .source("/albums/{id}"),
    );
    r.form(FormSpec::new::<api::AddToAlbum>(
        "albums.add",
        "Add photos and videos to an album.",
        FormMethod::Post,
        "/albums/{id}/items",
        Some(permissions::CREATE),
        const { &[FieldHint::new("media_ids", Widget::Media).accept("image,video")] },
    ));
}

/// Holds an album's photos and videos before a change to all of them: they
/// are found in the album's order, and something else that changes many of
/// them (the erasure of their author) takes them by id.
async fn hold_items(conn: &mut sqlx::PgConnection, album: Id) -> una_core::Result<()> {
    let items = sqlx::query_scalar!("SELECT id FROM file_items WHERE album_id = $1", album.get())
        .fetch_all(&mut *conn)
        .await?;
    una_content::hold_all(conn, &items).await
}

/// Marks an album's photos and videos deleted, as they go with it.
pub(crate) async fn delete_items(conn: &mut sqlx::PgConnection, album: Id) -> una_core::Result<()> {
    hold_items(&mut *conn, album).await?;
    sqlx::query!(
        "UPDATE content SET state = 'deleted', updated_at = now()
         WHERE id IN (SELECT id FROM file_items WHERE album_id = $1) AND state <> 'deleted'",
        album.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// An album deleted long ago takes the rows of its photos and videos along
/// when it is erased, so it stays while one of them does: one with an open
/// report, or one that isn't deleted.
struct AlbumParts;

impl una_social::erase::ErasureHold for AlbumParts {
    fn held<'a>(
        &'a self,
        _state: &'a AppState,
        _items: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<Vec<Id>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn stays_for_parts<'a>(
        &'a self,
        state: &'a AppState,
        items: &'a [Id],
        reported: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<Vec<Id>>> {
        Box::pin(async move {
            let items: Vec<i64> = items.iter().map(|id| id.get()).collect();
            let reported: Vec<i64> = reported.iter().map(|id| id.get()).collect();
            Ok(sqlx::query_scalar!(
                r#"SELECT DISTINCT f.album_id AS "album!: Id"
                   FROM file_items f JOIN content c ON c.id = f.id
                   WHERE f.album_id = ANY($1) AND (c.state <> 'deleted' OR c.id = ANY($2))"#,
                &items,
                &reported,
            )
            .fetch_all(state.db().rw())
            .await?)
        })
    }
}

/// An album approved in the shared queue is announced, and its media,
/// held with it, are approved too. One rejected or deleted through a report
/// takes them along: each has a page of its own, which reads its own state
/// and not the album's.
struct AlbumModeration;

impl una_social::ModerationHooks for AlbumModeration {
    fn approved<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, una_core::Result<bool>> {
        Box::pin(async move {
            hold_items(&mut *conn, item.id).await?;
            sqlx::query!(
                "UPDATE content SET moderation = 'approved', updated_at = now()
                 WHERE id IN (SELECT id FROM file_items WHERE album_id = $1) AND moderation = 'pending'",
                item.id.get()
            )
            .execute(&mut *conn)
            .await?;
            Ok(true)
        })
    }

    fn deleted<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, una_core::Result<()>> {
        Box::pin(delete_items(conn, item.id))
    }

    fn rejected<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, una_core::Result<()>> {
        Box::pin(async move {
            hold_items(&mut *conn, item.id).await?;
            sqlx::query!(
                "UPDATE content SET moderation = 'rejected', updated_at = now()
                 WHERE id IN (SELECT id FROM file_items WHERE album_id = $1)
                   AND state <> 'deleted' AND moderation <> 'rejected'",
                item.id.get()
            )
            .execute(conn)
            .await?;
            Ok(())
        })
    }
}

/// Feeds show an album's title, the start of its description and its
/// first photos and videos. Those share the album's author, audience and
/// group, so whoever sees the album in a feed may see them; only published,
/// approved ones are lent.
///
/// Cards are kept in memory and in prebuilt documents. Besides the album's
/// row, triggers watch what its preview depends on: which items it holds
/// and in what order (`file_items`), their shared rows (`content`: state,
/// moderation, audience, group, roles) and their media.
struct AlbumCards;

impl CardSource for AlbumCards {
    fn table(&self) -> &'static str {
        "albums"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", title, text FROM albums WHERE id = ANY($1)"#,
                &raw
            )
            .fetch_all(state.db().rw())
            .await?;
            let mut preview = view::preview_items(state.db().rw(), ids, FEED_PREVIEW).await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        title: Some(r.title),
                        text: view::excerpt(&r.text),
                        media_of: preview.remove(&r.id).unwrap_or_default(),
                        ..Card::default()
                    };
                    (r.id, card)
                })
                .collect())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct AlbumsSettings {
    /// New albums, with their media, wait for a moderator before others
    /// can see them.
    pub moderate_new_albums: bool,
    /// Photos and videos one album may hold.
    pub max_items: u32,
    /// Photos and videos one request may add.
    pub max_per_upload: u32,
}

impl Default for AlbumsSettings {
    fn default() -> Self {
        Self {
            moderate_new_albums: false,
            max_items: 1_000,
            max_per_upload: 50,
        }
    }
}

impl SettingsGroup for AlbumsSettings {
    const KEY: &'static str = "albums";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=10_000).contains(&self.max_items) {
            errors.push(FieldError::new(
                "max_items",
                "out_of_range",
                "Must be 1 to 10000.",
            ));
        }
        if !(1..=200).contains(&self.max_per_upload) {
            errors.push(FieldError::new(
                "max_per_upload",
                "out_of_range",
                "Must be 1 to 200.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}
