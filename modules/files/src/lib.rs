//! Photos, videos and files: UNA's three file modules, which follow one
//! pattern, as three modules over one table. Sites enable each on its own.
//!
//! - One item per uploaded file, as in UNA: uploading five photos makes
//!   five photos, each with its own comments, reactions and views.
//! - A video waits in `processing` until una-media has transcoded it, and
//!   is announced only then. A video can also be a link to another site,
//!   shown through the link preview its URL gets; no third-party player is
//!   embedded.
//! - Photos and videos added to an album (the albums module) are listed in
//!   the album only, follow its audience, and have no activity of their own.
//!
//! Deliberate differences from UNA:
//! - EXIF isn't kept or shown: copies are re-encoded without metadata, so
//!   a photo never carries its GPS position.
//! - No categories, star ratings, file folders, bookmarks, text extraction
//!   or zip downloads; tags in descriptions and favorites cover finding
//!   things again.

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
use una_identity::row_actions::{MEDIA_ROW, RowMenuSpec, lists, subjects};
use una_kernel::{
    AppState, BlockSpec, Envelope, FieldHint, FormMethod, FormSpec, ItemParams, Manifest, Module,
    PermissionSpec, Quota, Registrar, SettingsGroup, Widget, roles,
};
use una_media::MediaKind;
use una_media::events::VideoProcessed;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use api::{AlbumPlacement, add_to_album};
pub use browse::ListBlock;
pub use view::{FileItem, FileStats, items};

/// The three kinds of item, each its own module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Photo,
    Video,
    File,
}

/// Permission keys of one family.
#[derive(Debug, Clone, Copy)]
pub struct Permissions {
    pub create: &'static str,
    pub edit_any: &'static str,
    pub delete_any: &'static str,
}

pub mod permissions {
    use super::Permissions;

    pub const PHOTOS: Permissions = Permissions {
        create: "photos.create",
        edit_any: "photos.edit_any",
        delete_any: "photos.delete_any",
    };
    pub const VIDEOS: Permissions = Permissions {
        create: "videos.create",
        edit_any: "videos.edit_any",
        delete_any: "videos.delete_any",
    };
    pub const FILES: Permissions = Permissions {
        create: "files.create",
        edit_any: "files.edit_any",
        delete_any: "files.delete_any",
    };
}

impl Family {
    pub const ALL: [Self; 3] = [Self::Photo, Self::Video, Self::File];

    /// The `content.kind` of its items.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
            Self::File => "file",
        }
    }

    pub fn of_kind(kind: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.kind() == kind)
    }

    /// Where an item has its page in the web app.
    pub fn path(self) -> &'static str {
        match self {
            Self::Photo => "/photos/{id}",
            Self::Video => "/videos/{id}",
            Self::File => "/files/{id}",
        }
    }

    /// Its list, as row actions name it (`row_actions::lists`).
    pub fn list(self) -> &'static str {
        match self {
            Self::Photo => lists::PHOTOS,
            Self::Video => lists::VIDEOS,
            Self::File => lists::FILES,
        }
    }

    pub fn module(self) -> &'static str {
        match self {
            Self::Photo => "photos",
            Self::Video => "videos",
            Self::File => "files",
        }
    }

    /// The family as the rules every kind shares see it.
    pub(crate) fn spec(self) -> una_social::kind::KindSpec {
        let permissions = self.permissions();
        una_social::kind::KindSpec {
            kind: self.kind(),
            noun: self.kind(),
            plural: self.module(),
            create: permissions.create,
            edit_any: permissions.edit_any,
            delete_any: permissions.delete_any,
            spam_kind: self.spam_kind(),
            review_exempt: una_social::permissions::MODERATE,
            path: self.path(),
        }
    }

    pub fn permissions(self) -> Permissions {
        match self {
            Self::Photo => permissions::PHOTOS,
            Self::Video => permissions::VIDEOS,
            Self::File => permissions::FILES,
        }
    }

    /// The family an upload of `kind` makes in an album, which takes
    /// photos and videos.
    pub fn for_album(kind: MediaKind) -> Option<Self> {
        match kind {
            MediaKind::Image => Some(Self::Photo),
            MediaKind::Video => Some(Self::Video),
            _ => None,
        }
    }

    fn accepts(self, kind: MediaKind) -> bool {
        match self {
            Self::Photo => kind == MediaKind::Image,
            Self::Video => kind == MediaKind::Video,
            Self::File => true,
        }
    }

    /// Whether new items wait for a moderator, and how many one upload
    /// may make.
    fn limits(self, state: &AppState) -> (bool, u32) {
        let settings = state.settings();
        match self {
            Self::Photo => {
                let s = settings.get::<PhotosSettings>();
                (s.moderate_new_photos, s.max_per_upload)
            }
            Self::Video => (settings.get::<VideosSettings>().moderate_new_videos, 1),
            Self::File => {
                let s = settings.get::<FilesSettings>();
                (s.moderate_new_files, s.max_per_upload)
            }
        }
    }

    /// Akismet's name for its items.
    fn spam_kind(self) -> &'static str {
        "message"
    }
}

/// Installs the family's card source and moderation hooks.
fn install(state: &AppState, family: Family) {
    una_social::kind::install_path(state, &family.spec());
    // One menu for the three, whichever of them is on: an album's items mix them.
    state
        .ext::<una_identity::RowActions>()
        .declare_menu(RowMenuSpec {
            name: MEDIA_ROW,
            subject: subjects::CONTENT,
            lists: &[
                lists::PHOTOS,
                lists::VIDEOS,
                lists::FILES,
                lists::ALBUM_ITEMS,
            ],
        });
    state
        .ext::<Cards>()
        .install(family.kind(), Arc::new(ItemCards));
    state
        .ext::<una_social::ModerationRegistry>()
        .install(family.kind(), Arc::new(ItemModeration));
}

/// An album's photo or video has the album's audience, and an edit of its own
/// is refused (`follows_album`).
fn album_decides(item: &serde_json::Value) -> &'static [&'static str] {
    if item["album_id"].is_null() {
        &[]
    } else {
        &["audience"]
    }
}

/// What the three modules register alike.
fn register(family: Family, r: &mut Registrar<'_>, description: [&'static str; 6]) {
    r.requires::<una_acl::Acl>();
    r.requires::<una_content::Cards>();
    r.requires::<una_identity::RowActions>();
    r.requires::<una_social::ModerationRegistry>();
    let [create, edit_any, delete_any, list, view, new] = description;
    let p = family.permissions();
    r.permission(PermissionSpec {
        key: p.create,
        description: create,
        granted_to: roles::PARTICIPANTS,
        quota: Some(Quota {
            count: 200,
            period_secs: 3_600,
        }),
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: p.edit_any,
        description: edit_any,
        granted_to: roles::STAFF,
        quota: None,
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: p.delete_any,
        description: delete_any,
        granted_to: roles::STAFF,
        quota: None,
        sensitive: false,
    });
    let (list_kind, view_kind, new_form, edit_form, list_path, view_path) = match family {
        Family::Photo => (
            "photos.list",
            "photos.view",
            "photos.new",
            "photos.edit",
            "/photos",
            "/photos/{id}",
        ),
        Family::Video => (
            "videos.list",
            "videos.view",
            "videos.new",
            "videos.edit",
            "/videos",
            "/videos/{id}",
        ),
        Family::File => (
            "files.list",
            "files.view",
            "files.new",
            "files.edit",
            "/files",
            "/files/{id}",
        ),
    };
    r.block(
        BlockSpec::new::<ListBlock>(list_kind, list, list_path, true)
            .address_params(&["sort", "featured", "period"])
            .searchable(),
    );
    r.block(BlockSpec::new::<ItemParams>(view_kind, view, view_path, false).item_of(list_kind));
    match family {
        Family::Photo => r.form(FormSpec::new::<api::NewPhotos>(
            new_form,
            new,
            FormMethod::Post,
            list_path,
            Some(p.create),
            const {
                &[
                    FieldHint::new("media_ids", Widget::Media).accept("image"),
                    FieldHint::new("title", Widget::Text),
                    FieldHint::new("text_html", Widget::RichText),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                    FieldHint::new("comments_enabled", Widget::Toggle),
                ]
            },
        )),
        Family::Video => r.form(FormSpec::new::<api::NewVideo>(
            new_form,
            new,
            FormMethod::Post,
            list_path,
            Some(p.create),
            const {
                &[
                    FieldHint::new("media_id", Widget::Media).accept("video"),
                    FieldHint::new("embed_url", Widget::Text),
                    FieldHint::new("title", Widget::Text),
                    FieldHint::new("text_html", Widget::RichText),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                    FieldHint::new("comments_enabled", Widget::Toggle),
                ]
            },
        )),
        Family::File => r.form(FormSpec::new::<api::NewFiles>(
            new_form,
            new,
            FormMethod::Post,
            list_path,
            Some(p.create),
            const {
                &[
                    FieldHint::new("media_ids", Widget::Media).accept("any"),
                    FieldHint::new("title", Widget::Text),
                    FieldHint::new("text_html", Widget::RichText),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                    FieldHint::new("comments_enabled", Widget::Toggle),
                ]
            },
        )),
    }
    r.form(
        FormSpec::new::<api::FileItemChanges>(
            edit_form,
            "Edit the title, description and audience.",
            FormMethod::Patch,
            view_path,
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
        .source(view_path)
        .without(album_decides),
    );
    r.routes(
        OpenApiRouter::new()
            .merge(api::routes(family))
            .merge(browse::routes(family)),
    );
}

pub struct PhotosModule;

impl Module for PhotosModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "photos",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<PhotosSettings>();
        r.install(|state: AppState| async move {
            install(&state, Family::Photo);
            Ok(())
        });
        register(
            Family::Photo,
            r,
            [
                "Add photos.",
                "Edit anyone's photos.",
                "Delete anyone's photos.",
                "Photos, by author or group, in an order.",
                "One photo with its description.",
                "Add photos: one for each picture uploaded.",
            ],
        );
        r.translations("en", include_str!("../i18n/photos.en.json"));
        r.translations("ru", include_str!("../i18n/photos.ru.json"));
    }
}

pub struct VideosModule;

impl Module for VideosModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "videos",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.settings::<VideosSettings>();
        r.install(|state: AppState| async move {
            install(&state, Family::Video);
            Ok(())
        });
        register(
            Family::Video,
            r,
            [
                "Add videos.",
                "Edit anyone's videos.",
                "Delete anyone's videos.",
                "Videos, by author or group, in an order.",
                "One video with its description.",
                "Add a video: an upload or a link.",
            ],
        );
        // Album videos are video items too, so this module publishes them.
        r.on(
            "video_processed",
            |state: AppState, e: Envelope<VideoProcessed>| async move {
                api::video_processed(&state, &e.event).await
            },
        );
        r.translations("en", include_str!("../i18n/videos.en.json"));
        r.translations("ru", include_str!("../i18n/videos.ru.json"));
    }
}

pub struct FilesModule;

impl Module for FilesModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "files",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_identity::export::ExportSources>();
        r.settings::<FilesSettings>();
        r.install(|state: AppState| async move {
            install(&state, Family::File);
            // Photos, videos and files share one table: one part for them.
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(export::FileItemsExport))?;
            Ok(())
        });
        register(
            Family::File,
            r,
            [
                "Add files.",
                "Edit anyone's files.",
                "Delete anyone's files.",
                "Files, by author or group, in an order.",
                "One file with its description and a download.",
                "Add files: one for each file uploaded.",
            ],
        );
        r.translations("en", include_str!("../i18n/files.en.json"));
        r.translations("ru", include_str!("../i18n/files.ru.json"));
    }
}

/// A held item approved in the shared queue is announced unless it is album
/// media, which its album speaks for.
struct ItemModeration;

impl una_social::ModerationHooks for ItemModeration {
    fn hold<'a>(
        &'a self,
        conn: &'a mut sqlx::PgConnection,
        item: Id,
    ) -> BoxFuture<'a, una_core::Result<()>> {
        Box::pin(api::hold_album(conn, item))
    }

    fn approved<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, una_core::Result<bool>> {
        Box::pin(async move {
            let in_album = sqlx::query_scalar!(
                r#"SELECT album_id IS NOT NULL AS "in_album!" FROM file_items WHERE id = $1"#,
                item.id.get()
            )
            .fetch_optional(&mut *conn)
            .await?
            .unwrap_or(true);
            Ok(!in_album)
        })
    }
}

/// Feeds show an item's title and the start of its description; its media
/// comes with every feed item.
struct ItemCards;

impl CardSource for ItemCards {
    fn table(&self) -> &'static str {
        "file_items"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", title, text FROM file_items WHERE id = ANY($1)"#,
                &raw
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        title: Some(r.title),
                        text: view::excerpt(&r.text),
                        ..Card::default()
                    };
                    (r.id, card)
                })
                .collect())
        })
    }
}

fn check_upload_limit(field: &'static str, value: u32) -> Result<(), Vec<FieldError>> {
    if (1..=100).contains(&value) {
        Ok(())
    } else {
        Err(vec![FieldError::new(
            field,
            "out_of_range",
            "Must be 1 to 100.",
        )])
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct PhotosSettings {
    /// New photos wait for a moderator before others can see them.
    pub moderate_new_photos: bool,
    /// Photos one upload may add.
    pub max_per_upload: u32,
}

impl Default for PhotosSettings {
    fn default() -> Self {
        Self {
            moderate_new_photos: false,
            max_per_upload: 20,
        }
    }
}

impl SettingsGroup for PhotosSettings {
    const KEY: &'static str = "photos";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        check_upload_limit("max_per_upload", self.max_per_upload)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct VideosSettings {
    /// New videos wait for a moderator before others can see them.
    pub moderate_new_videos: bool,
}

impl SettingsGroup for VideosSettings {
    const KEY: &'static str = "videos";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct FilesSettings {
    /// New files wait for a moderator before others can see them.
    pub moderate_new_files: bool,
    /// Files one upload may add.
    pub max_per_upload: u32,
}

impl Default for FilesSettings {
    fn default() -> Self {
        Self {
            moderate_new_files: false,
            max_per_upload: 20,
        }
    }
}

impl SettingsGroup for FilesSettings {
    const KEY: &'static str = "files";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        check_upload_limit("max_per_upload", self.max_per_upload)
    }
}
