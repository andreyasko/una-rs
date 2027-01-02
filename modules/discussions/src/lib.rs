//! Discussions: forum threads in a tree of categories, with pinning,
//! locking, resolving, subscriptions and unread tracking. Replies are
//! comments on the discussion.
//!
//! Deliberate differences from UNA:
//! - Subscribers are notified of new replies, coalesced per discussion.
//!   UNA kept a subscribers list but only ever emailed the author.
//! - A category limited to some roles hides its discussions through the
//!   shared visibility rule, so search, comments and notifications respect
//!   it too. UNA checked the limit only on two pages.
//! - Each profile has a read position per discussion, so lists show
//!   unread replies. UNA had no unread tracking.
//! - The last reply and activity time change in the transaction that
//!   writes or deletes the reply. UNA also re-wrote every comment's text
//!   into the discussion row on each reply, which grew quadratically; here
//!   replies are indexed for search on their own.

mod api;
mod browse;
mod categories;
pub mod events;
mod export;
mod forget;
mod rows;
mod view;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use una_content::{Card, CardSource, Cards};
use una_core::{Error, FieldError, Id, Result};
use una_identity::events::ProfileDeleted;
use una_kernel::{
    AppState, BlockSpec, Enqueue, Envelope, FieldHint, FormMethod, FormSpec, ItemParams, Job,
    Manifest, Module, NoParams, PermissionSpec, Quota, Registrar, SettingsGroup, Widget, roles,
};
use una_notify::Note;
use una_social::events::CommentCreated;
use una_social::{CommentChange, CommentHooks, CommentRegistry};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub const KIND: &str = "discussion";

/// The most files a discussion holds. Discussions started here take none
/// yet; `una import` brings up to this many of a UNA discussion's.
pub const MAX_ATTACHMENTS: usize = 20;

/// Subscribers one job tells of a reply ([`TellSubscribers`]).
const FAN_OUT_BATCH: i64 = 500;

pub mod permissions {
    pub const CREATE: &str = "discussions.create";
    /// Pin, lock, resolve, edit and delete any discussion.
    pub const MODERATE: &str = "discussions.moderate";
    pub const MANAGE_CATEGORIES: &str = "discussions.manage_categories";
}

/// Discussions as the rules every kind shares see them. Moderators edit
/// and delete other people's; there is no separate permission for each.
pub(crate) const SPEC: una_social::kind::KindSpec = una_social::kind::KindSpec {
    kind: KIND,
    noun: "discussion",
    plural: "discussions",
    create: permissions::CREATE,
    edit_any: permissions::MODERATE,
    delete_any: permissions::MODERATE,
    spam_kind: "forum-post",
    review_exempt: una_social::permissions::MODERATE,
    path: "/discussions/{id}",
};

pub struct DiscussionsModule;

impl Module for DiscussionsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "discussions",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "social", "notify"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Cards>();
        r.requires::<una_content::Contexts>();
        r.requires::<una_identity::RowActions>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_social::CommentRegistry>();
        r.requires::<una_social::ModerationRegistry>();
        r.settings::<DiscussionsSettings>();
        install_kind(r);
        rows::install(r);
        declare_permissions(r);
        blocks(r);
        forms(r);
        r.on(
            "reply_subscribers",
            |state: AppState, e: Envelope<CommentCreated>| async move {
                queue_subscribers(&state, e).await
            },
        );
        r.job::<TellSubscribers>();
        r.on(
            "forget_profile",
            |state: AppState, e: Envelope<ProfileDeleted>| async move {
                forget::forget_profile(&state, e.event.profile_id).await
            },
        );
        r.notification(
            una_kernel::NotificationSpec::new::<DiscussionReplyNote>(
                "discussions.reply",
                "Someone replied in a discussion the recipient follows.",
            )
            .group(una_kernel::NotificationGroup::Following)
            .email(true)
            .push(true),
        );
        r.routes(
            OpenApiRouter::new()
                .merge(api::routes())
                .merge(browse::routes())
                .merge(categories::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

fn install_kind(r: &mut Registrar<'_>) {
    r.install(|state: AppState| async move {
        state
            .ext::<CommentRegistry>()
            .install(KIND, Arc::new(Replies));
        state
            .ext::<Cards>()
            .install(KIND, Arc::new(DiscussionCards));
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::DiscussionsExport))?;
        una_social::kind::install_path(&state, &SPEC);
        state
            .ext::<una_social::ModerationRegistry>()
            .install(KIND, Arc::new(una_social::Announced));
        una_social::kind::install_authored_tile(
            &state,
            una_social::kind::AuthoredTile {
                module: "discussions",
                kind: KIND,
                key: "bx_forum",
                title_key: "dashboard.discussions",
                icon: "messages-square",
                path: "/discussions",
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
        "Start discussions.",
        roles::PARTICIPANTS,
        Some(Quota {
            count: 20,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::MODERATE,
        "Pin, lock, resolve, edit and delete any discussion.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::MANAGE_CATEGORIES,
        "Manage discussion categories.",
        roles::ADMIN_ONLY,
        None,
    ));
}

fn blocks(r: &mut Registrar<'_>) {
    r.block(
        BlockSpec::new::<browse::ListBlock>(
            "discussions.list",
            "Discussions, by category, group or author, in an order or filter.",
            "/discussions",
            true,
        )
        .address_params(&["sort", "category", "filter", "period"])
        .searchable(),
    );
    r.block(
        BlockSpec::new::<ItemParams>(
            "discussions.view",
            "One discussion with its body.",
            "/discussions/{id}",
            false,
        )
        .item_of("discussions.list"),
    );
    r.block(
        BlockSpec::new::<NoParams>(
            "discussions.categories",
            "The categories the viewer may see, as a filter of the discussions list.",
            "/discussions/categories",
            false,
        )
        .facet_of("discussions.list", "/discussions")
        .facet_all("web.discussions.all_categories"),
    );
    r.block(BlockSpec::new::<ItemParams>(
        "discussions.participants",
        "The people replying most to a discussion.",
        "/discussions/{id}/participants",
        false,
    ));
}

fn forms(r: &mut Registrar<'_>) {
    r.form(FormSpec::new::<api::NewDiscussion>(
        "discussions.new",
        "Start a discussion.",
        FormMethod::Post,
        "/discussions",
        Some(permissions::CREATE),
        const {
            &[
                FieldHint::new("title", Widget::Text),
                FieldHint::new("body_html", Widget::RichText),
                FieldHint::select("category_id", "/discussions/categories"),
                FieldHint::new("context_id", Widget::Context).options("/me/groups"),
                FieldHint::new("audience", Widget::Select),
                FieldHint::new("resolvable", Widget::Toggle),
                FieldHint::new("poll", Widget::Poll),
            ]
        },
    ));
    r.form(
        FormSpec::new::<api::DiscussionChanges>(
            "discussions.edit",
            "Edit a discussion.",
            FormMethod::Patch,
            "/discussions/{id}",
            None,
            const {
                &[
                    FieldHint::new("title", Widget::Text).required(),
                    FieldHint::new("body_html", Widget::RichText).required(),
                    FieldHint::select("category_id", "/discussions/categories"),
                    FieldHint::new("audience", Widget::Select),
                    FieldHint::new("resolvable", Widget::Toggle),
                ]
            },
        )
        .source("/discussions/{id}"),
    );
}

/// Feeds show a discussion's title and the start of its body.
struct DiscussionCards;

impl CardSource for DiscussionCards {
    fn table(&self) -> &'static str {
        "discussions"
    }

    fn cards<'a>(
        &'a self,
        state: &'a AppState,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Card>>> {
        Box::pin(async move {
            let raw: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", title, left(body_text, 280) AS "text!" FROM discussions WHERE id = ANY($1)"#,
                &raw
            )
            .fetch_all(state.db().rw())
            .await?;
            Ok(rows
                .into_iter()
                .map(|r| {
                    let card = Card {
                        title: Some(r.title),
                        text: r.text,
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
pub struct DiscussionsSettings {
    /// Subscribe people to the discussions they start.
    pub subscribe_authors: bool,
    /// Subscribe people to the discussions they reply to.
    pub subscribe_repliers: bool,
    /// Pinned discussions shown above the first page.
    pub max_pinned: u32,
}

impl Default for DiscussionsSettings {
    fn default() -> Self {
        Self {
            subscribe_authors: true,
            subscribe_repliers: true,
            max_pinned: 10,
        }
    }
}

impl SettingsGroup for DiscussionsSettings {
    const KEY: &'static str = "discussions";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        if (0..=50).contains(&self.max_pinned) {
            Ok(())
        } else {
            Err(vec![FieldError::new(
                "max_pinned",
                "out_of_range",
                "Must be 0 to 50.",
            )])
        }
    }
}

pub(crate) async fn subscribe(conn: &mut PgConnection, discussion: Id, profile: Id) -> Result<()> {
    sqlx::query!(
        "INSERT INTO discussion_subscriptions (discussion_id, profile_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
        discussion.get(),
        profile.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Moves `profile`'s read position forward to `reply` (0: the opening
/// post); it never moves back.
pub(crate) async fn mark_read(
    conn: &mut PgConnection,
    discussion: Id,
    profile: Id,
    reply: i64,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO discussion_reads (profile_id, discussion_id, last_read_id) VALUES ($1, $2, $3)
         ON CONFLICT (profile_id, discussion_id) DO UPDATE
         SET last_read_id = GREATEST(discussion_reads.last_read_id, EXCLUDED.last_read_id), read_at = now()",
        profile.get(),
        discussion.get(),
        reply,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Keeps replies in step with their discussion.
struct Replies;

impl CommentHooks for Replies {
    fn check<'a>(&'a self, state: &'a AppState, target: Id) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let locked = sqlx::query_scalar!(
                r#"SELECT locked_at IS NOT NULL AS "locked!" FROM discussions WHERE id = $1"#,
                target.get()
            )
            .fetch_optional(state.db().rw())
            .await?;
            if locked == Some(true) {
                return Err(Error::forbidden("discussion_locked"));
            }
            Ok(())
        })
    }

    fn created<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        change: CommentChange,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            // Ids are time-ordered; the guard keeps the newest reply when
            // two commit out of order.
            sqlx::query!(
                "UPDATE discussions SET last_reply_id = $2, last_reply_by = $3, last_activity_at = now()
                 WHERE id = $1 AND (last_reply_id IS NULL OR last_reply_id < $2)",
                change.target_id.get(),
                change.comment_id.get(),
                change.author_id.get(),
            )
            .execute(&mut *conn)
            .await?;
            mark_read(
                conn,
                change.target_id,
                change.author_id,
                change.comment_id.get(),
            )
            .await?;
            if state
                .settings()
                .get::<DiscussionsSettings>()
                .subscribe_repliers
            {
                subscribe(conn, change.target_id, change.author_id).await?;
            }
            Ok(())
        })
    }

    fn deleted<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut PgConnection,
        change: CommentChange,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            sqlx::query!(
                "UPDATE discussions SET answer_id = NULL WHERE id = $1 AND answer_id = $2",
                change.target_id.get(),
                change.comment_id.get(),
            )
            .execute(&mut *conn)
            .await?;
            sqlx::query!(
                "UPDATE discussions d
                 SET last_reply_id = latest.id, last_reply_by = latest.author_id,
                     last_activity_at = COALESCE(latest.created_at, c.created_at)
                 FROM content c
                 LEFT JOIN LATERAL (
                     SELECT cm.id, cc.author_id, cc.created_at FROM comments cm JOIN content cc ON cc.id = cm.id
                     WHERE cm.target_id = $1 AND cc.state = 'published'
                     ORDER BY cm.id DESC LIMIT 1
                 ) latest ON true
                 WHERE d.id = $1 AND c.id = d.id AND d.last_reply_id = $2",
                change.target_id.get(),
                change.comment_id.get(),
            )
            .execute(&mut *conn)
            .await?;
            Ok(())
        })
    }
}

/// Has subscribers told about a reply, a page of them a job, so that the
/// last of many doesn't wait for all the others and one that fails is tried
/// again by itself. The discussion's author and the author of the comment
/// replied to already hear about it from notifications' own comment and
/// reply notes.
async fn queue_subscribers(state: &AppState, e: Envelope<CommentCreated>) -> anyhow::Result<()> {
    let CommentCreated {
        comment_id,
        target_id,
        parent_id,
        author_id,
    } = e.event;
    let Some(discussion) = sqlx::query!(
        r#"SELECT c.author_id AS "author_id: Id", d.title FROM discussions d JOIN content c ON c.id = d.id
           WHERE d.id = $1 AND c.state = 'published'"#,
        target_id.get()
    )
    .fetch_optional(state.db().ro())
    .await?
    else {
        return Ok(());
    };
    let parent_author = match parent_id {
        Some(parent) => {
            sqlx::query_scalar!(
                r#"SELECT author_id AS "id: Id" FROM content WHERE id = $1"#,
                parent.get()
            )
            .fetch_optional(state.db().ro())
            .await?
        }
        None => None,
    };
    let skip: Vec<i64> = [Some(author_id), Some(discussion.author_id), parent_author]
        .into_iter()
        .flatten()
        .map(Id::get)
        .collect();
    // All the pages or none: run again after some, this would find others
    // under the same first subscriber, and leave out who moved up a page.
    let mut tx = state.db().rw().begin().await?;
    let mut after = 0_i64;
    loop {
        let batch: Vec<Id> = sqlx::query_scalar!(
            r#"SELECT profile_id AS "id: Id" FROM discussion_subscriptions
               WHERE discussion_id = $1 AND profile_id > $2 AND profile_id <> ALL($3)
               ORDER BY profile_id LIMIT $4"#,
            target_id.get(),
            after,
            &skip,
            FAN_OUT_BATCH,
        )
        .fetch_all(&mut *tx)
        .await?;
        let (Some(first), Some(last)) = (batch.first().copied(), batch.last()) else {
            break;
        };
        after = last.get();
        let full = batch.len() == FAN_OUT_BATCH as usize;
        let job = TellSubscribers {
            event: e.id,
            discussion: target_id,
            title: discussion.title.clone(),
            comment: comment_id,
            by: author_id,
            subscribers: batch,
        };
        Enqueue::new(&job)?
            .unique_key(format!("{}:{}:{first}", TellSubscribers::KIND, e.id))
            .send(&mut tx, state.ids())
            .await?;
        if !full {
            break;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Tells one page of a discussion's subscribers about a reply. Run again,
/// it passes over those it reached: notifications record who heard of the
/// event.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct TellSubscribers {
    event: Id,
    discussion: Id,
    title: String,
    comment: Id,
    by: Id,
    subscribers: Vec<Id>,
}

impl Job for TellSubscribers {
    const KIND: &'static str = "discussions.tell_subscribers";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        // Whoever unsubscribed while this waited isn't told.
        let subscribers: Vec<i64> = self.subscribers.iter().map(|id| id.get()).collect();
        let notes = sqlx::query_scalar!(
            r#"SELECT profile_id AS "id: Id" FROM discussion_subscriptions
               WHERE discussion_id = $1 AND profile_id = ANY($2) ORDER BY profile_id"#,
            self.discussion.get(),
            &subscribers,
        )
        .fetch_all(state.db().ro())
        .await?
        .into_iter()
        .map(|recipient| Note {
            object_id: Some(self.discussion),
            data: json!({ "comment_id": self.comment, "title": self.title }),
            ..Note::new(
                recipient,
                "discussions.reply",
                self.by,
                format!("discussions.reply:{}", self.discussion),
            )
        })
        .collect();
        una_notify::deliver_all(&state, self.event, notes).await
    }
}

/// What a `discussions.reply` notification carries.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscussionReplyNote {
    pub comment_id: una_core::Id,
    /// The discussion's title when the reply was written.
    pub title: String,
}
