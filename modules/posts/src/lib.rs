//! Posts: titled, rich-text content with a cover, attachments, a category,
//! drafts, scheduled publishing, moderation, anonymous authorship and a
//! full revision history.
//!
//! Deliberate differences from UNA:
//! - UNA used one `awaiting` status for both "scheduled" and "video still
//!   transcoding", so a scheduled post could publish before its video was
//!   ready. Here state (draft, scheduled, published, hidden) and moderation
//!   are separate.
//! - Anonymous posts never reveal their author to anyone but the author and
//!   staff, in any response.
//! - Bodies are sanitized against an allowlist on write.

mod api;
mod browse;
pub mod events;
mod export;
mod view;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_content::{Card, CardSource, Cards, ItemPublished};
use una_core::{FieldError, Id};
use una_identity::row_actions::{POST_ROW, RowMenuSpec, lists, subjects};
use una_kernel::{
    AppState, BlockSpec, FieldHint, FormMethod, FormSpec, ItemParams, Job, Manifest, Module,
    NoParams, PermissionSpec, Quota, Registrar, SettingsGroup, Widget, publish, roles,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub const KIND: &str = "post";

pub mod permissions {
    pub const CREATE: &str = "posts.create";
    pub const EDIT_ANY: &str = "posts.edit_any";
    pub const DELETE_ANY: &str = "posts.delete_any";
    pub const MODERATE: &str = "posts.moderate";
    pub const MANAGE_CATEGORIES: &str = "posts.manage_categories";
}

/// Posts as the rules every kind shares see them.
pub(crate) const SPEC: una_social::kind::KindSpec = una_social::kind::KindSpec {
    kind: KIND,
    noun: "post",
    plural: "posts",
    edit_any: permissions::EDIT_ANY,
    delete_any: permissions::DELETE_ANY,
    spam_kind: "blog-post",
    review_exempt: permissions::MODERATE,
    path: "/posts/{id}",
};

pub struct PostsModule;

impl Module for PostsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "posts",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "media"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Cards>();
        r.requires::<una_identity::RowActions>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_social::ModerationRegistry>();
        r.settings::<PostsSettings>();
        install_kind(r);
        declare_permissions(r);
        blocks_and_forms(r);
        r.job::<PublishDue>();
        r.cron("posts.publish_due", "0 * * * * *", PublishDue);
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
        state.ext::<Cards>().install(KIND, Arc::new(PostCards));
        state
            .ext::<una_identity::RowActions>()
            .declare_menu(RowMenuSpec {
                name: POST_ROW,
                subject: subjects::CONTENT,
                lists: &[lists::POSTS],
            });
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::PostsExport))?;
        una_social::kind::install_path(&state, &SPEC);
        state
            .ext::<una_social::ModerationRegistry>()
            .install(KIND, Arc::new(una_social::Announced));
        una_social::kind::install_authored_tile(
            &state,
            una_social::kind::AuthoredTile {
                module: "posts",
                kind: KIND,
                key: "bx_posts",
                title_key: "dashboard.posts",
                icon: "file-text",
                path: "/posts",
            },
        );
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
        "Write posts.",
        roles::MEMBERS,
        Some(Quota {
            count: 30,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::EDIT_ANY,
        "Edit anyone's posts.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::DELETE_ANY,
        "Delete anyone's posts.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::MODERATE,
        "Approve or reject posts awaiting review.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::MANAGE_CATEGORIES,
        "Manage post categories.",
        roles::ADMIN_ONLY,
        None,
    ));
}

fn blocks_and_forms(r: &mut Registrar<'_>) {
    r.block(
        BlockSpec::new::<browse::ListBlock>(
            "posts.list",
            "Published posts, by author, category or group, in an order.",
            "/posts",
            true,
        )
        .address_params(&["sort", "category", "featured", "period"])
        .searchable(),
    );
    r.block(
        BlockSpec::new::<ItemParams>(
            "posts.view",
            "One post with its body.",
            "/posts/{id}",
            false,
        )
        .item_of("posts.list"),
    );
    r.block(
        BlockSpec::new::<NoParams>(
            "posts.categories",
            "The post categories, as a filter of the posts list.",
            "/posts/categories",
            false,
        )
        .facet_of("posts.list", "/posts"),
    );
    r.form(FormSpec::new::<api::NewPost>(
        "posts.new",
        "Write a post.",
        FormMethod::Post,
        "/posts",
        Some(permissions::CREATE),
        const {
            &[
                FieldHint::new("title", Widget::Text),
                FieldHint::new("summary", Widget::Textarea),
                FieldHint::new("body_html", Widget::RichText),
                FieldHint::new("cover_media_id", Widget::Media),
                FieldHint::new("media_ids", Widget::Media),
                FieldHint::select("category_id", "/posts/categories"),
                FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                FieldHint::new("audience", Widget::Select),
                FieldHint::new("status", Widget::Select),
                FieldHint::new("publish_at", Widget::DateTime),
                FieldHint::new("anonymous", Widget::Toggle),
                FieldHint::new("comments_enabled", Widget::Toggle),
                FieldHint::new("poll", Widget::Poll),
            ]
        },
    ));
    r.form(
        FormSpec::new::<api::PostChanges>(
            "posts.edit",
            "Edit a post.",
            FormMethod::Patch,
            "/posts/{id}",
            None,
            const {
                &[
                    FieldHint::new("title", Widget::Text),
                    FieldHint::new("summary", Widget::Textarea),
                    FieldHint::new("body_html", Widget::RichText),
                    FieldHint::new("cover_media_id", Widget::Media),
                    FieldHint::new("media_ids", Widget::Media),
                    FieldHint::select("category_id", "/posts/categories"),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("status", Widget::Select).from("state"),
                    FieldHint::new("publish_at", Widget::DateTime),
                    FieldHint::new("comments_enabled", Widget::Toggle),
                ]
            },
        )
        .source("/posts/{id}"),
    );
}

/// Feeds show a post's title and summary.
struct PostCards;

impl CardSource for PostCards {
    fn table(&self) -> &'static str {
        "posts"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, una_core::Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", title, summary FROM posts WHERE id = ANY($1)"#,
                &raw
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        title: Some(r.title),
                        text: r.summary,
                        body_html: None,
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
pub struct PostsSettings {
    /// Let authors hide their name on a post.
    pub allow_anonymous: bool,
    /// New posts wait for a moderator before others can see them.
    pub moderate_new_posts: bool,
    pub max_attachments: u32,
}

impl Default for PostsSettings {
    fn default() -> Self {
        Self {
            allow_anonymous: true,
            moderate_new_posts: false,
            max_attachments: 20,
        }
    }
}

impl SettingsGroup for PostsSettings {
    const KEY: &'static str = "posts";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        if (1..=100).contains(&self.max_attachments) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "max_attachments",
                "out_of_range",
                "Must be 1 to 100.",
            )])
        }
    }
}

/// Publishes scheduled posts whose time has come.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct PublishDue;

impl Job for PublishDue {
    const KIND: &'static str = "posts.publish_due";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let mut tx = state.db().rw().begin().await?;
        let due = sqlx::query!(
            r#"UPDATE content SET state = 'published', published_at = publish_at, updated_at = now()
               WHERE id IN (
                   SELECT id FROM content
                   WHERE kind = 'post' AND state = 'scheduled' AND publish_at <= now()
                   ORDER BY publish_at LIMIT 500 FOR UPDATE SKIP LOCKED
               )
               RETURNING id, author_id, anonymous, context_id, moderation::text AS "moderation!""#
        )
        .fetch_all(&mut *tx)
        .await?;
        for post in due.iter().filter(|p| p.moderation == "approved") {
            let event = ItemPublished::new(
                KIND,
                Id::from_raw(post.id),
                Id::from_raw(post.author_id),
                post.anonymous,
                post.context_id.map(Id::from_raw),
            );
            publish(&mut tx, state.ids(), &event).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
