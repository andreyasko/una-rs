//! Reports to moderators and their resolution.
//!
//! Anything people write that isn't a mark (a reaction, a vote) may be
//! reported: what can hold their words or their pictures. A report names
//! its subject by type and id. The types are a registry ([`Reports`]):
//! each module installs a [`Reportable`] for what it keeps, in
//! `Registrar::install`, which says who may report one (only someone who
//! sees it), what moderators are shown of it in the queue, and what they
//! may do to it. The platform's are `content` (items and comments, this
//! crate), `profile` (people and organizations, this crate), `group`
//! (`una-groups`) and `message` (`una-messages`).
//!
//! A reporter reports a subject once. The queue lists open reports of
//! every type, oldest first; a page costs one query, the queries of each
//! type on it (a fixed number a type) and the profiles of reporters and
//! authors. A moderator resolves a report with every other open report on
//! the same subject, audited in the change's transaction.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::Acl;
use una_content::{Card, Cards, ContentState, Moderation, ViewerCtx};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Result, Validate};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_kernel::{AppState, publish};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::events::Reported;
use crate::{ModerationRegistry, permissions};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(report))
        .routes(routes!(report_subject))
        .routes(routes!(open_reports))
        .routes(routes!(pending))
        .routes(routes!(decide))
        .routes(routes!(resolve))
}

/// The type of items and comments: every row of `content`.
pub const CONTENT: &str = "content";
/// The type of people and organizations.
pub const PROFILE: &str = "profile";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "report_reason", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ReportReason {
    Spam,
    Abuse,
    Harassment,
    Sexual,
    Violence,
    Illegal,
    Misinformation,
    Other,
}

/// What a moderator does with a report. Every type may be dismissed; what
/// else a report's subject allows is in its `actions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ReportResolution)]
pub enum Resolution {
    /// Nothing wrong; close the reports.
    Dismiss,
    /// Reject the item: only its author and staff still see it.
    Reject,
    /// Delete it: an item or a comment, a message (a tombstone stays), a
    /// group with what was posted in it.
    Delete,
}

impl Resolution {
    fn audited(self) -> &'static str {
        match self {
            Self::Dismiss => "moderation.report_dismiss",
            Self::Reject => "moderation.report_reject",
            Self::Delete => "moderation.report_delete",
        }
    }
}

/// What moderators are shown of a reported subject, as its type's
/// [`Reportable::show`] finds it.
#[derive(Debug, Clone, Default)]
pub struct Shown {
    /// Its kind within the type: a content kind (`post`, `comment`), a
    /// profile's (`person`, `organization`), `group`, `message`.
    pub kind: String,
    /// The profile that wrote it or whose it is: an item's author (none
    /// for an anonymous one, unless the moderator may be told), a message's,
    /// a profile itself, a group's owner.
    pub author: Option<Id>,
    /// Its title or name.
    pub title: Option<String>,
    /// Its words, plain, or their start.
    pub text: Option<String>,
    /// Its page in the app, when it has one.
    pub path: Option<String>,
    /// Deleted since it was reported: nothing of it is shown.
    pub gone: bool,
    /// Its words are withheld from this moderator: reading them needs an
    /// open elevation of this sensitive permission.
    pub sealed_by: Option<&'static str>,
}

/// A reported subject as a resolution finds it, for the audit log.
#[derive(Debug, Clone)]
pub struct Found {
    /// As [`Shown::kind`].
    pub kind: String,
    /// Whom the resolution is about.
    pub subject: una_acl::Subject,
}

/// A type of subject that may be reported. Installed in [`Reports`] by the
/// module that keeps it.
pub trait Reportable: Send + Sync + 'static {
    /// The type's name, as reports carry it: lowercase letters, digits and
    /// `_`, starting with a letter, at most 32 (`profile`, `message`).
    fn subject_type(&self) -> &'static str;

    /// Whether `viewer` may report `id`: `404` unless it exists and their
    /// own audience shows it to them (what only an elevation or report
    /// access opens isn't reported), or would but for their own block.
    /// Answers whether it is theirs, which isn't reported.
    fn check<'a>(
        &'a self,
        state: &'a AppState,
        viewer: &'a Viewer,
        id: Id,
    ) -> BoxFuture<'a, Result<bool>>;

    /// What `moderator` is shown of `ids` in the queue, in a fixed number
    /// of queries whatever their number. A read past the moderator's own
    /// audience is recorded before it is answered (`report.read`, or
    /// `elevation.read` for what needs an elevation); words that need an
    /// elevation the moderator hasn't open are withheld
    /// ([`Shown::sealed_by`]). Ids with no row are left out.
    fn show<'a>(
        &'a self,
        state: &'a AppState,
        moderator: &'a Viewer,
        ids: &'a [Id],
    ) -> BoxFuture<'a, Result<HashMap<Id, Shown>>>;

    /// What a moderator may do besides dismissing.
    fn actions(&self) -> &'static [Resolution];

    /// The subject `id` as a resolution names it in the audit log, read
    /// in its transaction; `None` when it is gone.
    fn find<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        id: Id,
    ) -> BoxFuture<'a, Result<Option<Found>>>;

    /// Locks the subject's own row, and before it whatever deleting the
    /// subject locks before that, ahead of an action. The resolution then
    /// takes the subject's reports, which deleting the subject for good
    /// takes after it too (`reports_forget`), so the two wait for each other
    /// in one order, and only then acts: an action may delete the subject
    /// for good, with its reports. Does nothing for a subject that is gone,
    /// nor by default, for a type with no actions.
    fn hold<'a>(
        &'a self,
        _state: &'a AppState,
        _conn: &'a mut PgConnection,
        _id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    /// Does `action`, one of [`Reportable::actions`], to `id`, in the
    /// resolution's transaction, after [`Reportable::hold`].
    fn act<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        id: Id,
        action: Resolution,
    ) -> BoxFuture<'a, Result<()>>;
}

/// Reportable types by name; for `Registrar::install`.
#[derive(Default)]
pub struct Reports(RwLock<BTreeMap<&'static str, Arc<dyn Reportable>>>);

impl Reports {
    /// Installs a type. Panics on a name reports can't carry, or one
    /// installed already: both are mistakes in the code that installs it.
    pub fn install(&self, reportable: Arc<dyn Reportable>) {
        let name = reportable.subject_type();
        assert!(
            valid_type(name),
            "report subject type {name:?}: use 1 to 32 lowercase letters, digits and _, starting with a letter"
        );
        let mut types = self.0.write().unwrap_or_else(|e| e.into_inner());
        assert!(
            !types.contains_key(name),
            "report subject type {name:?} is installed twice"
        );
        types.insert(name, reportable);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Reportable>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    /// The installed types' names, in order.
    pub fn names(&self) -> Vec<&'static str> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .copied()
            .collect()
    }
}

fn valid_type(name: &str) -> bool {
    let mut bytes = name.bytes();
    (1..=32).contains(&name.len())
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReportRequest {
    pub reason: ReportReason,
    /// For the moderators, at most 1000 characters.
    #[serde(default)]
    pub note: String,
}

/// A report of any subject.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewReport {
    /// What is reported: `content` (an item or a comment), `profile` (a
    /// person or an organization), `group`, `message`, or a type a module
    /// adds.
    pub subject_type: String,
    pub subject_id: Id,
    pub reason: ReportReason,
    /// For the moderators, at most 1000 characters.
    #[serde(default)]
    pub note: String,
}

fn check_note(note: String) -> std::result::Result<String, Vec<FieldError>> {
    let note = note.trim().to_owned();
    let mut checks = Checks::default();
    checks.fail_if(
        note.chars().count() > 1_000,
        "note",
        "too_long",
        "Use at most 1000 characters.",
    );
    checks.finish(note)
}

/// The report, its note trimmed.
impl Validate for ReportRequest {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        Ok(Self {
            note: check_note(self.note)?,
            ..self
        })
    }
}

/// The report, its note trimmed.
impl Validate for NewReport {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        Ok(Self {
            note: check_note(self.note)?,
            ..self
        })
    }
}

/// Reports an item or a comment to moderators: `reportSubject` with the
/// type `content`. Once per profile per item. One the viewer can't see is
/// `404`, but one it would see if it didn't block its author: a block
/// doesn't stop its maker from reporting.
#[utoipa::path(
    post, path = "/content/{id}/report", tag = "social", operation_id = "report",
    params(("id" = Id, Path)), request_body = ReportRequest,
    responses((status = 202), (status = 409, description = "`already_reported`.", body = Problem, content_type = "application/problem+json")),
)]
async fn report(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(request): Valid<ReportRequest>,
) -> ApiResult<StatusCode> {
    file(&state, &viewer, CONTENT, id, request, "id").await?;
    Ok(StatusCode::ACCEPTED)
}

/// Reports anything people write to moderators: an item or a comment, a
/// person or an organization, a group, a message. Once per profile per
/// subject. One the viewer's own audience doesn't show them is `404` (a
/// message of a conversation they aren't in, a secret group they aren't
/// in), but one hidden only by their own block may be reported; their own
/// is `422 own_content` under `errors`.
#[utoipa::path(
    post, path = "/reports", tag = "social", operation_id = "reportSubject",
    request_body = NewReport,
    responses(
        (status = 202),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`already_reported`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`unknown` (`subject_type`), `own_content` (`subject_id`), `too_long` (`note`) under `errors`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn report_subject(
    State(state): State<AppState>,
    viewer: Viewer,
    Valid(request): Valid<NewReport>,
) -> ApiResult<StatusCode> {
    let NewReport {
        subject_type,
        subject_id,
        reason,
        note,
    } = request;
    file(
        &state,
        &viewer,
        &subject_type,
        subject_id,
        ReportRequest { reason, note },
        "subject_id",
    )
    .await?;
    Ok(StatusCode::ACCEPTED)
}

/// Files a report of `id` of `subject_type` by `viewer`; `field` names the
/// id in a refusal.
async fn file(
    state: &AppState,
    viewer: &Viewer,
    subject_type: &str,
    id: Id,
    request: ReportRequest,
    field: &str,
) -> Result<()> {
    let reporter = viewer.require_profile()?;
    let Some(kind) = state.ext::<Reports>().get(subject_type) else {
        return Err(Error::invalid(
            "subject_type",
            "unknown",
            "No such type of subject.",
        ));
    };
    if kind.check(state, viewer, id).await? {
        return Err(Error::invalid(
            field,
            "own_content",
            "You can't report your own content.",
        ));
    }
    let note = request.note;
    let report_id = state.new_id()?;
    let subject_type = kind.subject_type();
    let mut tx = state.db().rw().begin().await?;
    state
        .ext::<Acl>()
        .consume_in(
            &mut tx,
            viewer.account_id,
            &viewer.roles,
            permissions::REPORT,
        )
        .await?;
    let inserted = sqlx::query!(
        "INSERT INTO reports (id, subject_type, target_id, reporter_id, reason, note)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        report_id.get(),
        subject_type,
        id.get(),
        reporter.get(),
        request.reason as ReportReason,
        note,
    )
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict("already_reported"));
    }
    if subject_type == CONTENT {
        sqlx::query!(
            "UPDATE content_stats SET reports = reports + 1 WHERE content_id = $1",
            id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    publish(
        &mut tx,
        state.ids(),
        &Reported {
            report_id,
            subject_type: subject_type.to_owned(),
            target_id: id,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// A reported subject as the queue shows it to a moderator.
#[derive(Debug, Serialize, ToSchema)]
pub struct ReportSubject {
    /// Its kind within its type: a content kind (`post`, `comment`), a
    /// profile's (`person`, `organization`), `group`, `message`.
    pub kind: String,
    /// Who wrote it, or whose it is: an item's or a message's author, a
    /// profile itself, a group's owner. Null when unknown, gone, or an
    /// anonymous item's author the moderator isn't told.
    pub author: Option<Profile>,
    /// Its title or name.
    pub title: Option<String>,
    /// Its words, plain, or their start.
    pub text: Option<String>,
    /// Its page in the app (`/posts/12`), when it has one.
    pub path: Option<String>,
    /// Deleted since it was reported; nothing else of it is sent.
    pub gone: bool,
    /// Its words are withheld: reading them needs an open elevation of
    /// this sensitive permission (`messages.moderate` for a message),
    /// each read audited. Null when they are sent.
    pub sealed_by: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct OpenReport {
    pub id: Id,
    /// The subject's type: `content`, `profile`, `group`, `message`, or a
    /// module's.
    pub subject_type: String,
    /// The subject's id.
    pub target_id: Id,
    /// The subject's kind, as `subject.kind`.
    pub target_kind: String,
    /// What the moderator is shown of the subject.
    pub subject: ReportSubject,
    pub reporter_id: Id,
    pub reporter: Option<Profile>,
    pub reason: ReportReason,
    pub note: String,
    /// Open reports on the same subject.
    pub reports_on_target: i64,
    /// What `resolveReport` may do to the subject: `dismiss`, and what its
    /// type allows.
    pub actions: Vec<Resolution>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Which open reports to list.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReportQuery {
    /// Opaque cursor from a previous page's `next_cursor`. Send the same
    /// `subject_type` with it.
    pub cursor: Option<String>,
    /// Items per page, 1 to 100. Defaults to 20.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// Only reports of this type of subject.
    pub subject_type: Option<String>,
}

/// Open reports of every type of subject, or of one, oldest first, with
/// what the moderator may be shown of each subject. Moderators only.
///
/// What a subject's audience keeps from the moderator (a private item, a
/// secret group, a profile shown only to friends) is shown, since judging
/// it means reading it, and recorded (`report.read`); a message's words
/// need an open elevation of `messages.moderate` and are recorded
/// (`elevation.read`), and are withheld without it (`sealed_by`).
#[utoipa::path(
    get, path = "/moderation/reports", tag = "moderation", operation_id = "listOpenReports",
    params(ReportQuery), responses((status = 200, body = Page<OpenReport>)),
)]
async fn open_reports(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(registry): Ext<Reports>,
    viewer: Viewer,
    Query(query): Query<ReportQuery>,
) -> ApiResult<Json<Page<OpenReport>>> {
    acl.check(&viewer.roles, permissions::MODERATE)?;
    let request = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after: Option<Cursor> = request.after()?;
    // Read from the primary: a report resolved a moment ago isn't shown,
    // and what it shows past an audience is the open reports'.
    let rows = sqlx::query!(
        r#"SELECT r.id AS "id: Id", r.subject_type, r.target_id AS "target_id: Id",
                  r.reporter_id AS "reporter_id: Id", r.reason AS "reason: ReportReason", r.note,
                  (SELECT count(*) FROM reports o
                   WHERE o.subject_type = r.subject_type AND o.target_id = r.target_id AND o.status = 'open')
                  AS "reports_on_target!",
                  r.created_at
           FROM reports r
           WHERE r.status = 'open' AND r.id > $1 AND ($3::text IS NULL OR r.subject_type = $3)
             AND EXISTS (SELECT 1 FROM profiles p WHERE p.id = r.reporter_id AND p.workspace_id = $4)
           ORDER BY r.id LIMIT $2"#,
        after.map_or(0, |c| c.0.get()),
        request.fetch_limit(),
        query.subject_type,
        viewer.workspace_id.get(),
    )
    .fetch_all(state.db().rw())
    .await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor(r.id));

    let subjects = page
        .items
        .iter()
        .map(|row| (row.subject_type.as_str(), row.target_id));
    let mut shown = show_subjects(&state, &viewer, &registry, subjects).await?;
    let reporters = page.items.iter().map(|r| r.reporter_id);
    let profiles = load_people(&state, reporters, &shown).await?;

    Ok(Json(Page {
        items: page
            .items
            .into_iter()
            .map(|r| {
                let kind = registry.get(&r.subject_type);
                let one = shown.remove(&(r.subject_type.clone(), r.target_id));
                let gone = one.as_ref().is_none_or(|s| s.gone);
                let one = one.unwrap_or_else(|| Shown {
                    kind: r.subject_type.clone(),
                    gone: true,
                    ..Shown::default()
                });
                let mut actions = vec![Resolution::Dismiss];
                if let (Some(kind), false) = (&kind, gone) {
                    actions.extend_from_slice(kind.actions());
                }
                OpenReport {
                    id: r.id,
                    target_id: r.target_id,
                    target_kind: one.kind.clone(),
                    subject: ReportSubject {
                        author: one.author.and_then(|a| profiles.get(&a).cloned()),
                        kind: one.kind,
                        title: one.title,
                        text: one.text,
                        path: one.path,
                        gone,
                        sealed_by: one.sealed_by.map(str::to_owned),
                    },
                    subject_type: r.subject_type,
                    reporter: profiles.get(&r.reporter_id).cloned(),
                    reporter_id: r.reporter_id,
                    reason: r.reason,
                    note: r.note,
                    reports_on_target: r.reports_on_target,
                    actions,
                    created_at: r.created_at,
                }
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}

/// Each type on the page shows its subjects once.
async fn show_subjects<'a>(
    state: &AppState,
    viewer: &Viewer,
    registry: &Reports,
    subjects: impl Iterator<Item = (&'a str, Id)>,
) -> Result<HashMap<(String, Id), Shown>> {
    let mut by_type: BTreeMap<&str, Vec<Id>> = BTreeMap::new();
    for (subject_type, target_id) in subjects {
        by_type.entry(subject_type).or_default().push(target_id);
    }
    let mut shown: HashMap<(String, Id), Shown> = HashMap::new();
    for (name, mut ids) in by_type {
        let Some(kind) = registry.get(name) else {
            continue;
        };
        ids.sort_unstable();
        ids.dedup();
        for (id, one) in kind.show(state, viewer, &ids).await? {
            shown.insert((name.to_owned(), id), one);
        }
    }
    Ok(shown)
}

/// The reporters and the subjects' authors.
async fn load_people(
    state: &AppState,
    reporters: impl Iterator<Item = Id>,
    shown: &HashMap<(String, Id), Shown>,
) -> Result<HashMap<Id, Profile>> {
    let mut people: Vec<Id> = reporters.collect();
    people.extend(shown.values().filter_map(|s| s.author));
    people.sort_unstable();
    people.dedup();
    Ok(una_identity::load_profiles_by_ids(state, &people)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ResolveRequest {
    pub action: Resolution,
}

/// Resolves a report, and every other open report on the same subject:
/// dismisses them, or does one of the report's `actions` to the subject.
/// Audited (`moderation.report_dismiss`, `_reject`, `_delete`).
#[utoipa::path(
    post, path = "/moderation/reports/{id}/resolve", tag = "moderation", operation_id = "resolveReport",
    params(("id" = Id, Path)), request_body = ResolveRequest,
    responses(
        (status = 204),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`not_available` (`action`): the subject's type doesn't allow it, or the subject is gone.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn resolve(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(reports): Ext<Reports>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<ResolveRequest>,
) -> ApiResult<StatusCode> {
    acl.check(&viewer.roles, permissions::MODERATE)?;
    let mut tx = state.db().rw().begin().await?;
    let report = sqlx::query!(
        r#"SELECT subject_type, target_id AS "target: Id" FROM reports
           WHERE id = $1 AND status = 'open'
             AND EXISTS (SELECT 1 FROM profiles p WHERE p.id = reporter_id AND p.workspace_id = $2)"#,
        id.get(),
        viewer.workspace_id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("report"))?;
    let target = report.target;
    let kind = reports.get(&report.subject_type);
    if let (Some(kind), true) = (&kind, request.action != Resolution::Dismiss) {
        kind.hold(&state, &mut tx, target).await?;
    }
    // After the subject, as deleting it for good takes them, and all of them
    // in one order: another moderator may hold any of them.
    let open = sqlx::query_scalar!(
        "SELECT id FROM reports WHERE subject_type = $1 AND target_id = $2 AND status = 'open'
         ORDER BY id FOR UPDATE",
        report.subject_type,
        target.get(),
    )
    .fetch_all(&mut *tx)
    .await?;
    if !open.contains(&id.get()) {
        // Resolved since it was read, or gone with its subject.
        return Err(Error::not_found("report").into());
    }
    let found = match &kind {
        Some(kind) => kind.find(&mut tx, target).await?,
        None => None,
    };
    if request.action != Resolution::Dismiss {
        let kind = kind
            .filter(|kind| found.is_some() && kind.actions().contains(&request.action))
            .ok_or_else(|| {
                Error::invalid(
                    "action",
                    "not_available",
                    "This can't be done to what was reported.",
                )
            })?;
        kind.act(&state, &mut tx, target, request.action).await?;
    }
    let status = if request.action == Resolution::Dismiss {
        "dismissed"
    } else {
        "actioned"
    };
    sqlx::query!(
        "UPDATE reports SET status = $2::text::report_status, handled_by = $3, handled_at = now()
         WHERE id = ANY($1)",
        &open,
        status,
        viewer.account_id.get(),
    )
    .execute(&mut *tx)
    .await?;
    let (kind_name, subject) = match found {
        Some(found) => (found.kind, found.subject),
        None => (report.subject_type.clone(), una_acl::Subject::default()),
    };
    una_acl::Record {
        action: request.action.audited(),
        target: target.to_string(),
        details: serde_json::json!({ "report": id, "type": report.subject_type, "kind": kind_name }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip: ip.0,
        subject,
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PendingItem {
    pub id: Id,
    /// `post`, `discussion`, …; approve or reject it through its module.
    pub kind: String,
    pub author: Option<Profile>,
    pub card: Card,
    pub state: ContentState,
    pub created_at: DateTime<Utc>,
}

/// Items of every kind waiting for a moderator, oldest first. Moderators
/// only.
#[utoipa::path(get, path = "/moderation/pending", tag = "moderation", operation_id = "listPendingContent", params(PageRequest), responses((status = 200, body = Page<PendingItem>)))]
async fn pending(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(sources): Ext<Cards>,
    viewer: Viewer,
    Query(request): Query<PageRequest>,
) -> ApiResult<Json<Page<PendingItem>>> {
    acl.check(&viewer.roles, permissions::MODERATE)?;
    let after: Option<Cursor> = request.after()?;
    let rows = sqlx::query!(
        r#"SELECT id AS "id: Id", kind, author_id AS "author_id: Id", state AS "state: ContentState", created_at
           FROM content
           WHERE moderation = 'pending' AND state <> 'deleted' AND id > $1 AND workspace_id = $3
           ORDER BY id LIMIT $2"#,
        after.map_or(0, |c| c.0.get()),
        request.fetch_limit(),
        viewer.workspace_id.get(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let page = Page::from_overfetch(rows, request.limit(), |r| Cursor(r.id));
    let items: Vec<(Id, String)> = page.items.iter().map(|r| (r.id, r.kind.clone())).collect();
    // Moderators judge what waits by reading it, whatever its audience:
    // the queue is the reason, as a report is. An item whose audience
    // leaves the moderator out (private, friends', a group they aren't
    // in) is read with a record, one statement for the page, written
    // before the cards are served.
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let ids: Vec<Id> = page.items.iter().map(|r| r.id).collect();
    let shown = una_content::audience_shows(&state, &ctx, &ids).await?;
    let past: Vec<(String, una_acl::Subject)> = page
        .items
        .iter()
        .filter(|r| !shown.contains(&r.id))
        .map(|r| {
            (
                r.id.to_string(),
                una_acl::Subject::item(r.id, Some(r.author_id)),
            )
        })
        .collect();
    if !past.is_empty() {
        let mut conn = state.db().rw().acquire().await?;
        una_acl::audit::record_all_in(
            &mut conn,
            state.ids(),
            "moderation.read",
            reader(&viewer),
            &past,
            serde_json::json!({ "via": "pending" }),
        )
        .await?;
    }
    let mut cards = sources.load(&state, &items).await?;
    let authors: Vec<Id> = page.items.iter().map(|r| r.author_id).collect();
    let profiles = una_identity::load_profiles_by_ids(&state, &authors).await?;
    Ok(Json(Page {
        items: page
            .items
            .into_iter()
            .map(|r| PendingItem {
                author: profiles.iter().find(|p| p.id == r.author_id).cloned(),
                card: cards.remove(&r.id).unwrap_or_default(),
                id: r.id,
                kind: r.kind,
                state: r.state,
                created_at: r.created_at,
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}

/// Who reads, for the audit log.
pub fn reader(viewer: &Viewer) -> una_acl::Reader {
    una_acl::Reader {
        account: viewer.account_id,
        profile: viewer.profile_id,
        session: viewer.session_id,
    }
}

/// Records `moderator` reading `reads` through their reports
/// (`report.read`, `via: reports`), one statement for them all, before
/// they are served. A type's [`Reportable::show`] calls it for what it
/// shows past the moderator's own audience.
pub async fn record_report_reads(
    state: &AppState,
    moderator: &Viewer,
    reads: &[(String, una_acl::Subject)],
    mut details: serde_json::Value,
) -> Result<()> {
    if reads.is_empty() {
        return Ok(());
    }
    if let serde_json::Value::Object(map) = &mut details {
        map.insert("via".into(), "reports".into());
    }
    let mut conn = state.db().rw().acquire().await?;
    una_acl::audit::record_all_in(
        &mut conn,
        state.ids(),
        "report.read",
        reader(moderator),
        reads,
        details,
    )
    .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
#[schema(as = ModerationDecision)]
pub enum Decision {
    Approve,
    Reject,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DecisionRequest {
    pub decision: Decision,
}

/// Approves or rejects an item of any kind waiting for a moderator, such as
/// one the spam check held. An album's photos and videos are decided with
/// it. Moderators only.
#[utoipa::path(
    post, path = "/moderation/content/{id}", tag = "moderation", operation_id = "decidePendingContent",
    params(("id" = Id, Path)), request_body = DecisionRequest,
    responses(
        (status = 204, description = "Decided."),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`not_pending`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn decide(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    Ext(moderation_registry): Ext<ModerationRegistry>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Json(request): Json<DecisionRequest>,
) -> ApiResult<StatusCode> {
    acl.check(&viewer.roles, permissions::MODERATE)?;
    let mut tx = state.db().rw().begin().await?;
    // Read under its lock: another moderator may be deciding about it too.
    crate::reportables::hold(&state, &mut tx, id).await?;
    let item = una_content::load(&mut tx, id)
        .await?
        .filter(|item| {
            item.state != ContentState::Deleted && item.workspace_id == viewer.workspace_id
        })
        .ok_or(Error::not_found("content"))?;
    if item.moderation != Moderation::Pending {
        return Err(Error::conflict("not_pending").into());
    }
    let decision = match request.decision {
        Decision::Approve => Moderation::Approved,
        Decision::Reject => Moderation::Rejected,
    };
    sqlx::query!(
        "UPDATE content SET moderation = $2, updated_at = now() WHERE id = $1",
        id.get(),
        decision as Moderation
    )
    .execute(&mut *tx)
    .await?;
    let hooks = moderation_registry.hooks(&item.kind);
    if decision == Moderation::Approved {
        let announce = match hooks {
            Some(hooks) => hooks.approved(&state, &mut tx, &item).await?,
            // A kind without hooks, such as comments, isn't announced.
            None => false,
        };
        if announce && item.state == ContentState::Published {
            let event = una_content::ItemPublished::of(&item);
            una_kernel::publish(&mut tx, state.ids(), &event).await?;
        }
    } else if let Some(hooks) = hooks {
        hooks.rejected(&state, &mut tx, &item).await?;
    }
    una_acl::Record {
        action: match request.decision {
            Decision::Approve => "moderation.approve",
            Decision::Reject => "moderation.reject",
        },
        target: id.to_string(),
        details: serde_json::json!({ "kind": item.kind }),
        account: Some(viewer.account_id),
        profile: viewer.profile_id,
        ip: ip.0,
        subject: una_acl::Subject::item(id, Some(item.author_id)),
        elevation: None,
    }
    .write_in(&mut tx, state.ids())
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::valid_type;

    #[test]
    fn type_names() {
        for good in ["content", "profile", "a", "group_post2"] {
            assert!(valid_type(good), "{good}");
        }
        for bad in ["", "Profile", "2x", "_x", "a-b", &"x".repeat(33)] {
            assert!(!valid_type(bad), "{bad}");
        }
    }
}
