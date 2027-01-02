//! Groups: context profiles people join and post into.
//!
//! - Membership is a typed table with a role (owner, admin, moderator,
//!   member) and a status (active, pending, invited, banned). UNA kept
//!   membership as a connection plus a role bitmask whose meaning depended
//!   on a site option.
//! - The module installs the content [`ContextProvider`], so "members only"
//!   content is filtered by the shared visibility predicate.
//! - Posting into a group is checked against membership and the group's
//!   post policy when the post is submitted. UNA checked only when it
//!   rendered the form, which let a crafted request post into closed groups.
//! - Making a group less visible narrows the audience of its existing
//!   content in the same transaction. Making it more visible never widens it.

mod api;
mod dashboard;
pub mod events;
mod export;
mod members;
mod model;
pub mod reports;
pub mod rows;
pub mod workspace;

use std::collections::HashMap;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_content::{Audience, ContextProvider, Contexts, Membership};
use una_core::{Error, FieldError, Id, Result};
use una_kernel::{
    AppState, BlockSpec, Enqueue, Envelope, FieldHint, FormMethod, FormSpec, ItemParams, Job,
    Manifest, Module, PermissionSpec, Quota, Registrar, SettingsGroup, Widget, roles,
};
use una_notify::Note;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;

pub use model::{JoinPolicy, PostPolicy, Role, Status, Visibility};

use crate::events::{Invited, JoinApproved, JoinRequested};
use crate::model::{PostPolicy as Policy, Visibility as Seen, load_groups, membership};

pub mod permissions {
    pub const CREATE: &str = "groups.create";
    /// Invite people into a group one may invite into, and make its links.
    pub const INVITE: &str = "groups.invite";
    /// Staff power over any group: see secret groups, edit, delete.
    pub const MANAGE_ANY: &str = "groups.manage_any";
}

/// Rows of a deleted group's content removed per statement.
const DELETE_BATCH: i64 = 500;
const DELETE_BUDGET: std::time::Duration = std::time::Duration::from_mins(2);
/// How long a deleted group's removal waits for what another module
/// removes with it ([`Dependents`]) before it asks again.
const DEPENDENTS_WAIT: chrono::TimeDelta = chrono::TimeDelta::seconds(30);
/// Every this many waits (ten minutes of them) the removal says in the log
/// that it is still waiting.
const STUCK_WAITS: u32 = 20;

/// What another module keeps of a group, or of what was posted in it, and
/// removes itself, a batch at a time, when the group is deleted (the
/// messages module's talks of the group and of its events). The group's
/// removal ([`DeleteGroup`]) waits while any of it is left, so the rows'
/// keys never take it all by cascade in one statement.
pub trait Dependent: Send + Sync {
    /// Makes sure the module's removal of what it keeps of `group` is
    /// under way: queued again if it died, or ran too early and did
    /// nothing. Asked before every wait, so it must cost little when the
    /// removal is queued already, and change nothing more run again.
    fn release<'a>(&'a self, state: &'a AppState, group: Id) -> BoxFuture<'a, Result<()>>;

    /// Whether anything of `group`'s, or of what was posted in it, is
    /// still there for the module to remove.
    fn holds<'a>(&'a self, state: &'a AppState, group: Id) -> BoxFuture<'a, Result<bool>>;
}

/// Where modules install their [`Dependent`]s.
#[derive(Default)]
pub struct Dependents(std::sync::RwLock<Vec<Arc<dyn Dependent>>>);

impl Dependents {
    pub fn install(&self, dependent: Arc<dyn Dependent>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .push(dependent);
    }

    /// Whether any module still holds something of `group`'s; each one
    /// that does is first asked to make sure its removal is under way
    /// ([`Dependent::release`]), so a wait never outlasts a removal that
    /// died.
    pub async fn hold(&self, state: &AppState, group: Id) -> Result<bool> {
        let all = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        let mut held = false;
        for dependent in all {
            if dependent.holds(state, group).await? {
                dependent.release(state, group).await?;
                held = true;
            }
        }
        Ok(held)
    }
}

/// Removes a deleted group: once no other module holds anything of it
/// ([`Dependents`]), what was posted in it, a batch at a time, then the
/// group. One that runs out of time, or has to wait, queues itself again.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct DeleteGroup {
    pub(crate) group_id: Id,
    /// How many times it has waited for [`Dependents`]: each wait queues
    /// the next under a key of its own, so a run delivered twice waits
    /// once.
    #[serde(default)]
    pub(crate) waited: u32,
}

impl Job for DeleteGroup {
    const KIND: &'static str = "groups.delete";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let group = self.group_id.get();
        let doomed = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM profiles
                              WHERE id = $1 AND kind = 'group' AND status = 'deleted') AS "doomed!""#,
            group,
        )
        .fetch_one(state.db().rw())
        .await?;
        if !doomed {
            return Ok(());
        }
        if state
            .ext::<Dependents>()
            .hold(&state, self.group_id)
            .await?
        {
            let next = Self {
                waited: self.waited + 1,
                ..self
            };
            if next.waited.is_multiple_of(STUCK_WAITS) {
                tracing::warn!(
                    group = %self.group_id,
                    waited = next.waited,
                    "a deleted group's removal is still waiting for another module"
                );
            }
            let mut tx = state.db().rw().begin().await?;
            Enqueue::new(&next)?
                .run_at(state.clock().database_now() + DEPENDENTS_WAIT)
                .unique_key(format!("{}:{}:{}", Self::KIND, self.group_id, next.waited))
                .send(&mut tx, state.ids())
                .await?;
            tx.commit().await?;
            return Ok(());
        }
        delete_content(&state, group).await?;
        let mut tx = state.db().rw().begin().await?;
        let left = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM content WHERE context_id = $1) AS "left!""#,
            group,
        )
        .fetch_one(&mut *tx)
        .await?;
        if left {
            Enqueue::new(&self)?.send(&mut tx, state.ids()).await?;
        } else {
            let gone = sqlx::query!(
                r#"DELETE FROM profiles WHERE id = $1 AND kind = 'group' AND status = 'deleted'
                   RETURNING avatar_media_id AS "avatar: Id", cover_media_id AS "cover: Id""#,
                group,
            )
            .fetch_optional(&mut *tx)
            .await?;
            if let Some(gone) = gone {
                let pictures: Vec<Id> = [gone.avatar, gone.cover].into_iter().flatten().collect();
                una_media::release_pictures(&mut tx, &pictures).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Deletes what was posted in `group`, as far as the time goes, locking rows
/// in the order everything else does, which an author's erasure or a change
/// to one photo may be doing at the same moment.
async fn delete_content(state: &AppState, group: i64) -> anyhow::Result<()> {
    let started = std::time::Instant::now();
    let left = || DELETE_BUDGET.saturating_sub(started.elapsed());
    // Albums are marked deleted first: a change to a photo writes its album's
    // document after the photo, and deleting the album does it before.
    una_kernel::jobs::in_batches(DELETE_BATCH as u64, left(), || async {
        sqlx::query_scalar!(
            r#"WITH picked AS MATERIALIZED (
                   SELECT id FROM content
                   WHERE context_id = $1 AND kind = 'album' AND state <> 'deleted' LIMIT $2
               ), held AS MATERIALIZED (
                   SELECT id FROM content WHERE id IN (SELECT id FROM picked)
                   ORDER BY id FOR NO KEY UPDATE
               ), hidden AS (
                   UPDATE content SET state = 'deleted', updated_at = now()
                   WHERE id IN (SELECT id FROM held)
               )
               SELECT count(*) AS "n!" FROM picked"#,
            group,
            DELETE_BATCH,
        )
        .fetch_one(state.db().rw())
        .await
        .map(|n| n as u64)
    })
    .await?;
    // Comments before the items they are on, which would take all of their
    // comments in one statement. Newest first, so a reply goes before what it
    // answers.
    una_kernel::jobs::in_batches(DELETE_BATCH as u64, left(), || async {
        let picked = sqlx::query_scalar!(
            "SELECT c.id FROM content c JOIN comments cm ON cm.id = c.id
             WHERE c.context_id = $1 AND c.kind = 'comment' ORDER BY c.id DESC LIMIT $2",
            group,
            DELETE_BATCH,
        )
        .fetch_all(state.db().rw())
        .await?;
        una_social::delete_comments(state, &picked).await?;
        Ok(picked.len() as u64)
    })
    .await?;
    if left().is_zero() {
        return Ok(());
    }
    una_kernel::jobs::in_batches(DELETE_BATCH as u64, left(), || async {
        sqlx::query_scalar!(
            r#"WITH picked AS MATERIALIZED (
                   SELECT id FROM content WHERE context_id = $1 ORDER BY id DESC LIMIT $2
               ), held AS MATERIALIZED (
                   SELECT id FROM content WHERE id IN (SELECT id FROM picked)
                   ORDER BY kind <> 'album', id FOR UPDATE
               ), gone AS (
                   DELETE FROM content WHERE id IN (SELECT id FROM held)
               )
               SELECT count(*) AS "n!" FROM picked"#,
            group,
            DELETE_BATCH,
        )
        .fetch_one(state.db().rw())
        .await
        .map(|n| n as u64)
    })
    .await?;
    Ok(())
}

/// A profile that owns groups isn't deleted (`409 owns_groups`): a group
/// keeps an owner, so the profile hands each to another member first, or
/// deletes it. Groups being deleted don't count.
struct OwnsGroups;

impl una_identity::deletion::ProfileDeletionCheck for OwnsGroups {
    fn holds<'a>(
        &'a self,
        _state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        profile: Id,
    ) -> BoxFuture<'a, Result<Option<una_identity::deletion::Holding>>> {
        Box::pin(async move {
            let count = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!" FROM group_members m JOIN profiles g ON g.id = m.group_id
                   WHERE m.profile_id = $1 AND m.role = 'owner' AND g.status <> 'deleted'"#,
                profile.get(),
            )
            .fetch_one(&mut *conn)
            .await?;
            Ok((count > 0).then_some(una_identity::deletion::Holding {
                code: "owns_groups",
                count,
            }))
        })
    }
}

/// Memberships handled per run of [`ForgetMember`] before it queues the
/// rest.
const FORGET_BATCH: i64 = 200;

/// A deleted profile's memberships, gone once it is (alone or with its
/// account, `identity.profile_deleted`): each the way leaving goes, the
/// group's member count and its talk following (`groups.member_left`),
/// invitations, requests and bans with them. An owner's stays: a profile
/// that owns a group isn't deleted alone (`owns_groups`), and a group
/// outlives the account that owns it. Run again, there is nothing left.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct ForgetMember {
    pub(crate) profile_id: Id,
}

impl Job for ForgetMember {
    const KIND: &'static str = "groups.forget_member";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let profile = self.profile_id;
        let groups = sqlx::query_scalar!(
            r#"SELECT group_id AS "id: Id" FROM group_members
               WHERE profile_id = $1 AND role <> 'owner'
               ORDER BY group_id LIMIT $2"#,
            profile.get(),
            FORGET_BATCH,
        )
        .fetch_all(state.db().rw())
        .await?;
        for group in &groups {
            let mut tx = state.db().rw().begin().await?;
            let gone = sqlx::query_scalar!(
                r#"DELETE FROM group_members WHERE group_id = $1 AND profile_id = $2 AND role <> 'owner'
                   RETURNING status::text = 'active' AS "active!""#,
                group.get(),
                profile.get(),
            )
            .fetch_optional(&mut *tx)
            .await?;
            if gone == Some(true) {
                members::adjust_count(&mut tx, *group, -1).await?;
                members::left(&state, &mut tx, *group, profile).await?;
            }
            tx.commit().await?;
        }
        if groups.len() as i64 == FORGET_BATCH {
            let mut tx = state.db().rw().begin().await?;
            Enqueue::new(&self)?.send(&mut tx, state.ids()).await?;
            tx.commit().await?;
        }
        Ok(())
    }
}

pub struct GroupsModule;

impl Module for GroupsModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "groups",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["content", "notify"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_content::Contexts>();
        r.requires::<una_identity::DashboardSources>();
        r.requires::<una_identity::deletion::ProfileDeletionChecks>();
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_identity::RowActions>();
        r.settings::<GroupsSettings>();
        r.job::<DeleteGroup>();
        r.job::<ForgetMember>();
        r.on(
            "forget_member",
            |state: AppState, e: Envelope<una_identity::events::ProfileDeleted>| async move {
                let mut tx = state.db().rw().begin().await?;
                let job = ForgetMember {
                    profile_id: e.event.profile_id,
                };
                Enqueue::new(&job)?
                    .unique_key(format!("{}:{}", ForgetMember::KIND, job.profile_id))
                    .send(&mut tx, state.ids())
                    .await?;
                tx.commit().await?;
                Ok(())
            },
        );
        extensions(r);
        declare_permissions(r);
        notify_on_events(r);
        blocks_and_forms(r);
        notifications(r);
        r.routes(
            OpenApiRouter::new()
                .merge(api::routes())
                .merge(members::routes()),
        );
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
        dashboard::install(r);
        rows::install(r);
    }
}

fn extensions(r: &mut Registrar<'_>) {
    r.extension(|_state: AppState| async { Ok(Dependents::default()) });
    // A group's page and the sections the app shows under it
    // (docs/web-member-groups.md); its settings and invite link's
    // landing are members' pages of their own.
    r.profile_type(
        una_kernel::ProfileType::new("group", "groups")
            .with_sections(&["about", "members", "content"])
            .posted_into(),
    );
    r.install(|state: AppState| async move {
        state.ext::<Contexts>().install(Arc::new(GroupContexts));
        state
            .ext::<una_identity::export::ExportSources>()
            .install(Arc::new(export::GroupsExport))?;
        state
            .ext::<una_identity::deletion::ProfileDeletionChecks>()
            .install(Arc::new(OwnsGroups));
        if let Some(reports) = state.try_ext::<una_social::reports::Reports>() {
            reports.install(Arc::new(reports::GroupReports));
        }
        Ok(())
    });
}

fn declare_permissions(r: &mut Registrar<'_>) {
    r.permission(PermissionSpec {
        key: permissions::CREATE,
        description: "Create groups.",
        granted_to: roles::MEMBERS,
        quota: Some(Quota {
            count: 10,
            period_secs: 86_400,
        }),
        sensitive: false,
    });
    // Each tells someone, by email too.
    r.permission(PermissionSpec {
        key: permissions::INVITE,
        description: "Invite people into groups.",
        granted_to: roles::MEMBERS,
        quota: Some(Quota {
            count: 100,
            period_secs: 3_600,
        }),
        sensitive: false,
    });
    r.permission(PermissionSpec {
        key: permissions::MANAGE_ANY,
        description: "See, edit and delete any group.",
        granted_to: roles::STAFF,
        quota: None,
        sensitive: false,
    });
}

/// Notes to staff, invitees and the approved, and invitations withdrawn on a block.
fn notify_on_events(r: &mut Registrar<'_>) {
    r.on("join_requested", |state: AppState, e: Envelope<JoinRequested>| async move {
        let staff: Vec<Id> = sqlx::query_scalar!(
            r#"SELECT profile_id AS "id: Id" FROM group_members
                   WHERE group_id = $1 AND status = 'active' AND role IN ('owner', 'admin', 'moderator')"#,
            e.event.group_id.get(),
        )
        .fetch_all(state.db().ro())
        .await?;
        let notes = staff
            .into_iter()
            .map(|recipient| Note {
                data: json!({ "group_id": e.event.group_id }),
                ..Note::new(recipient, "groups.join_requested", e.event.profile_id, format!("groups.join_requested:{}", e.event.group_id))
            })
            .collect();
        una_notify::deliver_all(&state, e.id, notes).await
    });
    r.on(
        "blocked",
        |state: AppState, e: Envelope<una_graph::events::Blocked>| async move {
            withdraw_invitations(&state, e.event.blocker_id, e.event.blocked_id).await
        },
    );
    r.on(
        "invited",
        |state: AppState, e: Envelope<Invited>| async move {
            let note = Note {
                data: json!({ "group_id": e.event.group_id }),
                ..Note::new(
                    e.event.profile_id,
                    "groups.invited",
                    e.event.by_id,
                    format!("groups.invited:{}", e.event.group_id),
                )
            };
            una_notify::deliver(&state, e.id, note).await
        },
    );
    r.on(
        "approved",
        |state: AppState, e: Envelope<JoinApproved>| async move {
            let note = Note {
                data: json!({ "group_id": e.event.group_id }),
                ..Note::new(
                    e.event.profile_id,
                    "groups.approved",
                    e.event.by_id,
                    format!("groups.approved:{}", e.event.group_id),
                )
            };
            una_notify::deliver(&state, e.id, note).await
        },
    );
}

fn blocks_and_forms(r: &mut Registrar<'_>) {
    r.block(
        BlockSpec::new::<api::GroupListBlock>(
            "groups.list",
            "Groups people can find, largest first, or the featured ones.",
            "/groups",
            true,
        )
        .searchable(),
    );
    r.block(
        BlockSpec::new::<ItemParams>("groups.view", "One group's card.", "/groups/{id}", false)
            .item_of("groups.list"),
    );
    r.form(FormSpec::new::<api::NewGroup>(
        "groups.new",
        "Create a group.",
        FormMethod::Post,
        "/groups",
        Some(permissions::CREATE),
        const {
            &[
                FieldHint::new("display_name", Widget::Text),
                FieldHint::new("handle", Widget::Text),
                FieldHint::new("about", Widget::Textarea),
                FieldHint::new("avatar_media_id", Widget::Media),
                FieldHint::new("cover_media_id", Widget::Media),
                FieldHint::new("visibility", Widget::Select),
                FieldHint::new("join_policy", Widget::Select),
                FieldHint::new("post_policy", Widget::Select),
            ]
        },
    ));
    r.form(
        FormSpec::new::<api::GroupChanges>(
            "groups.edit",
            "Edit a group.",
            FormMethod::Patch,
            "/groups/{id}",
            None,
            const {
                &[
                    FieldHint::new("display_name", Widget::Text).required(),
                    FieldHint::new("handle", Widget::Text),
                    FieldHint::new("about", Widget::Textarea),
                    FieldHint::new("visibility", Widget::Select),
                    FieldHint::new("join_policy", Widget::Select),
                    FieldHint::new("post_policy", Widget::Select),
                ]
            },
        )
        .source("/groups/{id}"),
    );
}

fn notifications(r: &mut Registrar<'_>) {
    r.notification(
        una_kernel::NotificationSpec::new::<GroupNote>(
            "groups.join_requested",
            "Someone asked to join a group the recipient runs.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .about_profile("group_id")
        .email(true)
        .push(true),
    );
    r.notification(
        una_kernel::NotificationSpec::new::<GroupNote>(
            "groups.invited",
            "Someone invited the recipient to a group.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .about_profile("group_id")
        .email(true)
        .push(true),
    );
    r.notification(
        una_kernel::NotificationSpec::new::<GroupNote>(
            "groups.approved",
            "The recipient's request to join a group was approved.",
        )
        .group(una_kernel::NotificationGroup::Personal)
        .about_profile("group_id")
        .email(true)
        .push(true),
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct GroupsSettings {
    /// Groups one profile may own.
    pub max_owned_per_profile: u32,
    /// Days an invite link stays valid unless set shorter.
    pub invite_link_days: u32,
}

impl Default for GroupsSettings {
    fn default() -> Self {
        Self {
            max_owned_per_profile: 20,
            invite_link_days: 14,
        }
    }
}

impl SettingsGroup for GroupsSettings {
    const KEY: &'static str = "groups";
    /// A content module's app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.content");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=1_000).contains(&self.max_owned_per_profile) {
            errors.push(FieldError::new(
                "max_owned_per_profile",
                "out_of_range",
                "Must be 1 to 1000.",
            ));
        }
        if !(1..=365).contains(&self.invite_link_days) {
            errors.push(FieldError::new(
                "invite_link_days",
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

struct GroupContexts;

impl ContextProvider for GroupContexts {
    fn memberships<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
    ) -> BoxFuture<'a, Result<Vec<Membership>>> {
        Box::pin(async move {
            let mut of = self.memberships_of(state, &[profile]).await?;
            Ok(of.remove(&profile).unwrap_or_default())
        })
    }

    fn memberships_of<'a>(
        &'a self,
        state: &'a AppState,
        profiles: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Vec<Membership>>>> {
        Box::pin(async move {
            let ids: Vec<i64> = profiles.iter().map(|id| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT profile_id AS "profile: Id", group_id AS "group: Id",
                          role IN ('owner', 'admin', 'moderator') AS "moderates!"
                   FROM group_members WHERE profile_id = ANY($1) AND status = 'active'"#,
                &ids,
            )
            .fetch_all(state.db().rw())
            .await?;
            let mut of: HashMap<Id, Vec<Membership>> = HashMap::new();
            for m in rows {
                of.entry(m.profile).or_default().push(Membership {
                    context: m.group,
                    moderates: m.moderates,
                });
            }
            Ok(of)
        })
    }

    fn posting_audience<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
        requested: Audience,
    ) -> BoxFuture<'a, Result<Audience>> {
        Box::pin(async move {
            let mut conn = state.db().rw().acquire().await?;
            let group = load_groups(&mut conn, &[context])
                .await?
                .pop()
                .ok_or(Error::not_found("group"))?;
            let current = membership(&mut conn, context, profile).await?;
            let Some(role) = current.and_then(|m| m.active_role()) else {
                // Outsiders can't learn that a secret group exists, nor one
                // of another workspace, where nobody of this one is invited,
                // nor a workspace's guest that any does.
                let invited = current.is_some_and(|m| m.status == Status::Invited);
                let place = una_identity::Place::of_profile(&mut *conn, profile).await?;
                let Some(place) = place.filter(|_| group.visibility != Seen::Secret || invited)
                else {
                    return Err(Error::not_found("group"));
                };
                if !place.has(&mut *conn, context).await? {
                    return Err(Error::not_found("group"));
                }
                return Err(Error::forbidden("not_a_member"));
            };
            if group.post_policy == Policy::Admins && !role.at_least(Role::Admin) {
                return Err(Error::forbidden("admins_only"));
            }
            Ok(effective_audience(group.visibility, requested))
        })
    }

    fn moderates<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let mut conn = state.db().rw().acquire().await?;
            let role = membership(&mut conn, context, profile)
                .await?
                .and_then(|m| m.active_role());
            Ok(role.is_some_and(|r| r.at_least(Role::Moderator)))
        })
    }

    fn administers<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut sqlx::PgConnection,
        viewer: &'a una_identity::Viewer,
        context: Id,
    ) -> BoxFuture<'a, Result<una_content::Administers>> {
        Box::pin(members::administers(state, conn, viewer, context))
    }

    fn members<'a>(
        &'a self,
        state: &'a AppState,
        context: Id,
        after: Id,
        limit: i64,
    ) -> BoxFuture<'a, Result<Vec<Id>>> {
        Box::pin(async move {
            Ok(sqlx::query_scalar!(
                r#"SELECT profile_id AS "id: Id" FROM group_members
                   WHERE group_id = $1 AND status = 'active' AND profile_id > $2
                   ORDER BY profile_id LIMIT $3"#,
                context.get(),
                after.get(),
                limit,
            )
            .fetch_all(state.db().ro())
            .await?)
        })
    }

    fn member_count<'a>(&'a self, state: &'a AppState, context: Id) -> BoxFuture<'a, Result<i64>> {
        Box::pin(async move {
            let count = sqlx::query_scalar!(
                "SELECT member_count FROM groups WHERE id = $1",
                context.get()
            )
            .fetch_optional(state.db().ro())
            .await?;
            Ok(count.map_or(0, i64::from))
        })
    }

    fn runs<'a>(
        &'a self,
        state: &'a AppState,
        profile: Id,
        context: Id,
    ) -> BoxFuture<'a, Result<bool>> {
        Box::pin(async move {
            let mut conn = state.db().rw().acquire().await?;
            let role = membership(&mut conn, context, profile)
                .await?
                .and_then(|m| m.active_role());
            Ok(role.is_some_and(|r| r.at_least(Role::Admin)))
        })
    }

    fn push_open(&self, query: &mut sqlx::QueryBuilder<sqlx::Postgres>, context: &str) {
        query.push(format!(
            "EXISTS (SELECT 1 FROM groups og JOIN profiles op ON op.id = og.id \
             WHERE og.id = {context} AND og.visibility = 'public' AND op.status = 'active')"
        ));
    }
}

/// Content in a public group may be public or for members of the site;
/// content in any group may be for people its author picked, of whom
/// only the group's members see it; anything else, and everything else in
/// closed or secret groups, is for the group's members.
pub(crate) fn effective_audience(visibility: Seen, requested: Audience) -> Audience {
    match (visibility, requested) {
        (Seen::Public, Audience::Public | Audience::Members) => requested,
        // Picked people who are members: narrower than the members.
        (_, Audience::Selected) => requested,
        _ => Audience::Context,
    }
}

/// What a group notification carries.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GroupNote {
    pub group_id: una_core::Id,
}

/// Withdraws, quietly, the invitations either of two profiles, one of
/// whom just blocked the other, has made the other and the other hasn't
/// answered. Nobody is told; an invitation the block found answered is
/// membership, which stays. Run again, or after an unblock, it withdraws
/// nothing more.
async fn withdraw_invitations(state: &AppState, blocker: Id, blocked: Id) -> anyhow::Result<()> {
    sqlx::query!(
        "DELETE FROM group_members
         WHERE status = 'invited'
           AND ((profile_id = $1 AND invited_by = $2) OR (profile_id = $2 AND invited_by = $1))
           AND EXISTS (SELECT 1 FROM blocks WHERE blocker_id = $1 AND blocked_id = $2)",
        blocker.get(),
        blocked.get(),
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}
