//! Interactions shared by every kind of content: comments, reactions,
//! votes, favorites, reports, views, featuring, tags and mentions, plus
//! polls, link previews and the spam check.
//!
//! Every endpoint first checks that the viewer may see the item (through
//! the shared visibility policy), so none of them can probe hidden content.
//! Counters change in the same transaction as the interaction, and each
//! profile can react, vote or report once per item, enforced by primary keys.

pub mod categories;
mod comments;
pub mod defaults;
pub mod erase;
mod erase_deleted;
pub mod events;
mod export;
mod fetch;
mod interactions;
pub mod kind;
mod links;
mod polls;
mod reportables;
pub mod reports;
pub mod rows;
pub mod spam;
mod tags;
mod viewer;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Switch;
use una_core::{FieldError, Id, Result};
use una_kernel::{
    AppState, BlockSpec, FieldHint, FormMethod, FormSpec, ItemListParams, Job, Manifest, Module,
    PermissionSpec, Quota, Registrar, SettingsGroup, Widget, roles,
};
use utoipa_axum::router::OpenApiRouter;

pub use comments::delete_comments;
pub use links::{
    LinkImage, LinkPreview, LinkPreviewSettings, LinkPreviewState, extract_urls, links_for,
    load_links_for,
};
pub use polls::{
    NewPoll, Poll, PollCounts, PollDef, PollOption, PollRights, PollViewer, create_poll, may_vote,
    poll_definitions, poll_errors, poll_rights, polls_for,
};
pub use spam::{Checked, SpamSettings, check_content, check_edit};
pub use tags::{extract_mentions, extract_tags, index_imported_text, index_text};
pub use viewer::{ItemViewer, ViewerMarks};

pub mod permissions {
    pub const COMMENT: &str = "social.comment";
    pub const REACT: &str = "social.react";
    pub const REPORT: &str = "social.report";
    pub const MODERATE: &str = "social.moderate";
    pub const FEATURE: &str = "social.feature";
    /// See the counts of polls that hide them until one votes.
    pub const VIEW_HIDDEN_RESULTS: &str = "social.view_hidden_results";
    /// Publish without the spam check (`check_content`).
    pub const SKIP_SPAM_CHECK: &str = "social.skip_spam_check";
}

/// Whether `roles` may decide items waiting for review, and so publish their
/// own without one. Modules without a moderation permission of their own ask
/// this, not for a role by name.
pub fn may_moderate(state: &AppState, roles: &una_acl::RoleSet) -> bool {
    state
        .ext::<una_acl::Acl>()
        .allows(roles, permissions::MODERATE)
}

pub struct SocialModule;

impl Module for SocialModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "social",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["content"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Cards>();
        r.requires::<una_content::Contexts>();
        r.requires::<una_content::Gates>();
        r.requires::<una_identity::DashboardSources>();
        r.requires::<una_identity::RowActions>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_identity::SignupChecks>();
        extensions(r);
        declare_permissions(r);
        jobs(r);
        blocks_and_forms(r);
        notifications(r);
        r.routes(
            OpenApiRouter::new()
                .merge(comments::routes())
                .merge(defaults::routes())
                .merge(interactions::routes())
                .merge(links::routes())
                .merge(polls::routes())
                .merge(reports::routes())
                .merge(tags::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// The settings, config and extensions the module keeps.
fn extensions(r: &mut Registrar<'_>) {
    r.settings::<SocialSettings>();
    r.settings::<LinkPreviewSettings>();
    r.settings::<SpamSettings>();
    r.config::<links::LinkPreviewConfig>("link_previews");
    r.config::<spam::SpamConfig>("spam");
    r.extension(|_state: AppState| async { Ok(CommentRegistry::default()) });
    r.extension(|_state: AppState| async { Ok(erase::ErasureHolds::default()) });
    r.extension(|_state: AppState| async { Ok(kind::Paths::default()) });
    r.extension(|_state: AppState| async { Ok(kind::Specs::default()) });
    r.extension(|_state: AppState| async { Ok(ModerationRegistry::default()) });
    r.extension(|_state: AppState| async { Ok(reports::Reports::default()) });
    r.extension(|state: AppState| async move {
        Ok(links::ContentLinks(una_kernel::IdCache::new(
            "social.links",
            state.config().cache.items(),
        )))
    });
    r.on_change_detail(
        links::LINKS_CHANGED,
        |state: AppState, id: Option<String>| async move {
            if let Some(links) = state.try_ext::<links::ContentLinks>() {
                links.0.changed(id.as_deref());
            }
            Ok(())
        },
    );
    r.install(|state: AppState| async move {
        let acl = state.ext::<una_acl::Acl>();
        acl.switched(permissions::COMMENT, Switch::Comments);
        acl.switched(permissions::REACT, Switch::Reactions);
        acl.switched(permissions::REPORT, Switch::Reports);
        state
            .ext::<una_identity::SignupChecks>()
            .install(Arc::new(spam::SpamSignupCheck));
        state
            .ext::<una_identity::RowActions>()
            .declare("social", rows::ACTIONS);
        let reports = state.ext::<reports::Reports>();
        reports.install(Arc::new(reportables::ContentReports));
        reports.install(Arc::new(reportables::ProfileReports));
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::ContentExport))?;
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
        permissions::COMMENT,
        "Comment and reply.",
        roles::PARTICIPANTS,
        Some(Quota {
            count: 120,
            period_secs: 3_600,
        }),
    ));
    r.permission(permission(
        permissions::REACT,
        "React, vote and favorite.",
        roles::PARTICIPANTS,
        None,
    ));
    r.permission(permission(
        permissions::REPORT,
        "Report content, people, groups and messages to moderators.",
        roles::PARTICIPANTS,
        Some(Quota {
            count: 30,
            period_secs: 86_400,
        }),
    ));
    r.permission(permission(
        permissions::MODERATE,
        "Review reports and hide or delete what was reported.",
        roles::REPORT_HANDLERS,
        None,
    ));
    r.permission(permission(
        permissions::FEATURE,
        "Feature content.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::VIEW_HIDDEN_RESULTS,
        "See the results of polls that show them only to those who voted.",
        roles::STAFF,
        None,
    ));
    r.permission(permission(
        permissions::SKIP_SPAM_CHECK,
        "Publish without the spam check.",
        roles::STAFF,
        None,
    ));
}

/// Jobs, the erasure subscriber and the cron entries.
fn jobs(r: &mut Registrar<'_>) {
    r.job::<erase::EraseProfile>();
    r.on(
        "erase_profile",
        |state: AppState,
         e: una_kernel::Envelope<una_identity::events::ProfileDeleted>| async move {
            defaults::forget(&state, e.event.profile_id).await?;
            if e.event.erases_marks() {
                erase::queue(&state, e.event.profile_id, e.event.delete_content).await?;
            }
            Ok(())
        },
    );
    r.job::<PruneViewMarks>();
    r.cron("social.prune_view_marks", "0 20 2 * * *", PruneViewMarks);
    r.job::<comments::SweepCommentRows>();
    r.cron(
        "social.sweep_comment_rows",
        "0 25 * * * *",
        comments::SweepCommentRows,
    );
    r.job::<erase_deleted::EraseDeleted>();
    r.cron(
        "social.erase_deleted",
        "0 45 * * * *",
        erase_deleted::EraseDeleted,
    );
    r.job::<links::FetchLinkPreview>();
    r.job::<links::PruneLinkPreviews>();
    r.cron(
        "social.prune_link_previews",
        "0 40 3 * * *",
        links::PruneLinkPreviews,
    );
    r.job::<spam::RecheckSpam>();
    r.job::<spam::RefreshDisposableDomains>();
    r.cron(
        "social.refresh_disposable_domains",
        "0 30 4 * * Sun",
        spam::RefreshDisposableDomains,
    );
    r.job::<spam::PruneFingerprints>();
    r.cron(
        "social.prune_spam_fingerprints",
        "0 10 * * * *",
        spam::PruneFingerprints,
    );
}

fn blocks_and_forms(r: &mut Registrar<'_>) {
    r.block(BlockSpec::new::<ItemListParams>(
        "social.comments",
        "Comments on an item, oldest first.",
        "/content/{id}/comments",
        true,
    ));
    r.form(FormSpec::new::<comments::NewComment>(
        "social.comment",
        "Comment on an item, or reply to a comment.",
        FormMethod::Post,
        "/content/{id}/comments",
        Some(permissions::COMMENT),
        const {
            &[
                FieldHint::new("body", Widget::Textarea),
                FieldHint::new("parent_id", Widget::Hidden),
            ]
        },
    ));
}

fn notifications(r: &mut Registrar<'_>) {
    r.notification(
        una_kernel::NotificationSpec::new::<ReactionNote>(
            "social.reacted",
            "Someone reacted to the recipient's item.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .email(true)
        .push(true),
    );
    r.notification(
        una_kernel::NotificationSpec::new::<una_kernel::NoData>(
            "social.mentioned",
            "Someone mentioned the recipient.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .email(true)
        .push(true),
    );
    r.notification(
        una_kernel::NotificationSpec::new::<CommentNote>(
            "social.comment",
            "Someone commented on the recipient's item.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .email(true)
        .push(true),
    );
    r.notification(
        una_kernel::NotificationSpec::new::<CommentNote>(
            "social.reply",
            "Someone replied to the recipient's comment.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .email(true)
        .push(true),
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct SocialSettings {
    /// Reaction kinds people can choose, in display order.
    pub reactions: Vec<String>,
    /// Deepest reply level; replies below it attach to the deepest level.
    pub max_comment_depth: u8,
    /// Friends and roles one item with the audience `selected` may be
    /// shown to, together.
    pub max_selected: u32,
    /// How many days a deleted item or comment is kept, out of sight,
    /// before it is erased with its files.
    pub deleted_items_days: u32,
}

impl Default for SocialSettings {
    fn default() -> Self {
        Self {
            reactions: ["like", "love", "laugh", "wow", "sad", "angry"]
                .map(String::from)
                .to_vec(),
            max_comment_depth: 4,
            max_selected: 200,
            deleted_items_days: 30,
        }
    }
}

impl SettingsGroup for SocialSettings {
    const KEY: &'static str = "social";

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        let valid = |k: &String| {
            (1..=24).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        };
        if self.reactions.is_empty()
            || self.reactions.len() > 12
            || !self.reactions.iter().all(valid)
        {
            errors.push(FieldError::new(
                "reactions",
                "invalid",
                "Use 1 to 12 lowercase names.",
            ));
        }
        if self.max_comment_depth > 8 {
            errors.push(FieldError::new(
                "max_comment_depth",
                "out_of_range",
                "Must be 0 to 8.",
            ));
        }
        if !(1..=5_000).contains(&self.max_selected) {
            errors.push(FieldError::new(
                "max_selected",
                "out_of_range",
                "Must be 1 to 5000.",
            ));
        }
        if !(1..=365).contains(&self.deleted_items_days) {
            errors.push(FieldError::new(
                "deleted_items_days",
                "out_of_range",
                "Must be 1 to 365.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

/// A comment that was just written or deleted.
#[derive(Debug, Clone, Copy)]
pub struct CommentChange {
    pub comment_id: Id,
    pub target_id: Id,
    pub parent_id: Option<Id>,
    pub author_id: Id,
}

/// Lets the module that owns a content kind take part in comments on it:
/// refuse new ones (a locked discussion) and keep its own data in step,
/// inside the transaction that writes the comment.
pub trait CommentHooks: Send + Sync + 'static {
    /// `Err` with a `Forbidden` reason closes comments on `target`.
    fn check<'a>(&'a self, state: &'a AppState, target: Id) -> BoxFuture<'a, Result<()>>;

    /// After a comment on an item of this kind was inserted.
    fn created<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _change: CommentChange,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// After a comment on an item of this kind was marked deleted.
    fn deleted<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _change: CommentChange,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// Comment hooks by content kind.
#[derive(Default)]
pub struct CommentRegistry(RwLock<HashMap<String, Arc<dyn CommentHooks>>>);

impl CommentRegistry {
    pub fn install(&self, kind: &str, hooks: Arc<dyn CommentHooks>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(kind.to_owned(), hooks);
    }

    pub(crate) fn hooks(&self, kind: &str) -> Option<Arc<dyn CommentHooks>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .cloned()
    }
}

/// Lets the module that owns a content kind act when a moderator decides
/// about one of its items: approves or rejects it in the shared moderation
/// queue, or rejects or deletes it through a report. The queue itself announces an
/// approved, published item (`una_content::ItemPublished`) when the kind's
/// hooks say so; [`Announced`] is the hooks of a kind that wants nothing
/// more. A kind without hooks isn't announced.
pub trait ModerationHooks: Send + Sync + 'static {
    /// Before a moderator's decision about `item` locks its shared row: locks
    /// what a change to that row writes to and other changes take first, such
    /// as the album a photo is in, whose own delete goes from the album to its
    /// photos.
    fn hold<'a>(&'a self, _conn: &'a mut PgConnection, _item: Id) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// In the transaction that approves `item`, which was pending. Answers
    /// whether the item is announced, if it is published.
    fn approved<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, Result<bool>>;

    /// In the transaction in which a moderator resolves a report by deleting
    /// `item` (given as it was before), once it is marked deleted: what the
    /// kind's own delete route does besides, such as an album's photos going
    /// with it. The author may have deleted the item a moment before, so
    /// this changes only what is still there. Comments have
    /// [`CommentHooks::deleted`] instead.
    fn deleted<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// In the transaction in which a moderator rejects `item` (given as it
    /// was before), in the moderation queue or by resolving a report, once
    /// its own row is rejected: what belongs to it and shows on its own is
    /// rejected with it, and no longer waits by itself.
    fn rejected<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
}

/// The hooks of a kind that only wants its approved items announced.
pub struct Announced;

impl ModerationHooks for Announced {
    fn approved<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _item: &'a una_content::ContentMeta,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async { Ok(true) })
    }
}

/// Moderation hooks by content kind.
#[derive(Default)]
pub struct ModerationRegistry(RwLock<HashMap<String, Arc<dyn ModerationHooks>>>);

impl ModerationRegistry {
    pub fn install(&self, kind: &str, hooks: Arc<dyn ModerationHooks>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(kind.to_owned(), hooks);
    }

    pub(crate) fn hooks(&self, kind: &str) -> Option<Arc<dyn ModerationHooks>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .cloned()
    }
}

/// Rows a prune drops per statement.
pub(crate) const PRUNE_BATCH: i64 = 5_000;
/// How long each table's prune goes on; what's left waits for the next run.
pub(crate) const PRUNE_BUDGET: std::time::Duration = std::time::Duration::from_mins(1);

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct PruneViewMarks;

impl Job for PruneViewMarks {
    const KIND: &'static str = "social.prune_view_marks";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        una_kernel::jobs::in_batches(PRUNE_BATCH as u64, PRUNE_BUDGET, || async {
            // In the key's order: without it a plan may read the whole table
            // from its start, past every mark it keeps.
            let done = sqlx::query!(
                "DELETE FROM view_marks WHERE ctid IN (
                     SELECT ctid FROM view_marks WHERE day < now()::date - 1
                     ORDER BY day LIMIT $1)",
                PRUNE_BATCH,
            )
            .execute(state.db().rw())
            .await?;
            Ok(done.rows_affected())
        })
        .await?;
        Ok(())
    }
}

/// `profile`'s reaction to each of `ids` that it reacted to.
pub async fn reactions_of(
    state: &AppState,
    profile: Id,
    ids: &[Id],
) -> Result<HashMap<Id, String>> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT target_id AS "id: Id", kind FROM reactions WHERE profile_id = $1 AND target_id = ANY($2)"#,
        profile.get(),
        &ids,
    )
    .fetch_all(state.db().ro())
    .await?;
    Ok(rows.into_iter().map(|r| (r.id, r.kind)).collect())
}

/// An item the viewer may see. For a comment, the item it's on must be
/// visible too, so a comment's id never exposes a hidden post.
pub async fn visible_item(
    state: &AppState,
    ctx: &una_content::ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    let item = una_content::visible(state, ctx, id).await?;
    if item.kind == "comment" {
        let target = sqlx::query_scalar!(
            r#"SELECT target_id AS "id: Id" FROM comments WHERE id = $1"#,
            id.get()
        )
        .fetch_optional(state.db().ro())
        .await?
        .ok_or(una_core::Error::not_found("content"))?;
        una_content::visible(state, ctx, target).await?;
    }
    Ok(item)
}

/// An item the viewer may take part in ([`una_content::visible_to_take_part`]):
/// what its audience shows them, never what only report access or an
/// elevation opens for reading. For a comment, the item it's on too.
pub async fn item_to_take_part(
    state: &AppState,
    ctx: &una_content::ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    let item = una_content::visible_to_take_part(state, ctx, id).await?;
    if item.kind == "comment" {
        let target = sqlx::query_scalar!(
            r#"SELECT target_id AS "id: Id" FROM comments WHERE id = $1"#,
            id.get()
        )
        .fetch_optional(state.db().ro())
        .await?
        .ok_or(una_core::Error::not_found("content"))?;
        una_content::visible_to_take_part(state, ctx, target).await?;
    }
    Ok(item)
}

/// What a `social.reacted` notification carries.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReactionNote {
    /// The reaction's name, one of the site's reaction kinds.
    pub kind: String,
}

/// What a `social.comment` or `social.reply` notification carries.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CommentNote {
    pub comment_id: una_core::Id,
}
