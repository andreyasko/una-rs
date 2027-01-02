//! Polls: a question with options that any item can carry, at most one per
//! item. A profile votes once and can't change its vote, as in UNA. With
//! hidden results, counts are shown only to people who voted, the item's
//! author and staff. Who voted for what is never shown.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_acl::{Acl, RoleSet};
use una_content::ViewerCtx;
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem, Valid};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::{item_to_take_part, permissions, visible_item};

const MAX_OPTIONS: usize = 10;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(get_poll, delete_poll))
        .routes(routes!(vote))
        .routes(routes!(add_poll))
}

/// A poll to create with an item.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewPoll {
    pub question: String,
    /// 2 to 10 answers, in display order.
    pub options: Vec<String>,
    /// Show counts only to people who voted.
    #[serde(default)]
    #[schema(default = false)]
    pub hidden_results: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PollOption {
    pub id: Id,
    pub title: String,
    /// Absent while the results are hidden from the viewer.
    pub votes: Option<i32>,
}

/// The viewer's part in a poll; absent for guests.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PollViewer {
    /// The option they chose.
    pub voted: Option<Id>,
    pub can_vote: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Poll {
    pub id: Id,
    /// The item the poll is on.
    pub content_id: Id,
    pub question: String,
    pub options: Vec<PollOption>,
    /// How many people voted; always shown.
    pub voters: i32,
    pub hidden_results: bool,
    /// Whether `votes` are filled for this viewer.
    pub results_visible: bool,
    pub viewer: Option<PollViewer>,
}

struct Validated {
    question: String,
    options: Vec<String>,
}

fn validate(poll: &NewPoll, field: &str) -> std::result::Result<Validated, Vec<FieldError>> {
    let mut checks = Checks::default();
    let question = poll.question.trim().to_owned();
    checks.fail_if(
        !(1..=300).contains(&question.chars().count()),
        format!("{field}.question"),
        "invalid_length",
        "Use 1 to 300 characters.",
    );
    let options: Vec<String> = poll
        .options
        .iter()
        .map(|o| o.trim().to_owned())
        .filter(|o| !o.is_empty())
        .collect();
    let field = format!("{field}.options");
    if !(2..=MAX_OPTIONS).contains(&options.len()) {
        checks.fail(field, "invalid_count", "Give 2 to 10 answers.");
    } else if options.iter().any(|o| o.chars().count() > 200) {
        checks.fail(field, "too_long", "Use at most 200 characters per answer.");
    } else {
        let mut seen: Vec<String> = options.iter().map(|o| o.to_lowercase()).collect();
        seen.sort();
        seen.dedup();
        checks.fail_if(
            seen.len() != options.len(),
            field,
            "duplicate",
            "Each answer must be different.",
        );
    }
    checks.finish(Validated { question, options })
}

/// Every rule a poll in a body breaks, so its errors come with the item's
/// other field errors. `field` is the request field holding it.
pub fn poll_errors(poll: &NewPoll, field: &str) -> Vec<FieldError> {
    validate(poll, field).err().unwrap_or_default()
}

/// A poll added on its own (`addPoll`).
impl Validate for NewPoll {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        checks.extend(poll_errors(&self, "poll"));
        checks.finish(self)
    }
}

/// Adds a poll to `content_id` in the caller's transaction. Fails with
/// `poll_exists` when the item already has one.
pub async fn create_poll(
    conn: &mut PgConnection,
    state: &AppState,
    content_id: Id,
    poll: &NewPoll,
    field: &str,
) -> Result<Id> {
    let valid = validate(poll, field).map_err(Error::Invalid)?;
    let id = state.new_id()?;
    let inserted = sqlx::query!(
        "INSERT INTO polls (id, content_id, question, hidden_results) VALUES ($1, $2, $3, $4)
         ON CONFLICT (content_id) DO NOTHING",
        id.get(),
        content_id.get(),
        valid.question,
        poll.hidden_results,
    )
    .execute(&mut *conn)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict("poll_exists"));
    }
    let ids = valid
        .options
        .iter()
        .map(|_| state.new_id().map(Id::get))
        .collect::<una_core::Result<Vec<i64>>>()?;
    let positions: Vec<i16> = (0..valid.options.len() as i16).collect();
    sqlx::query!(
        "INSERT INTO poll_options (id, poll_id, position, title)
         SELECT o.id, $1, o.position, o.title FROM unnest($2::bigint[], $3::smallint[], $4::text[]) AS o(id, position, title)",
        id.get(),
        &ids,
        &positions,
        &valid.options,
    )
    .execute(&mut *conn)
    .await?;
    Ok(id)
}

/// A poll as prebuilt item documents keep it: what's the same for everyone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PollDef {
    pub id: Id,
    pub question: String,
    pub hidden_results: bool,
    /// Option ids and titles, in display order.
    pub options: Vec<(Id, String)>,
}

/// A poll's live counts.
#[derive(Debug, Clone, Default)]
pub struct PollCounts {
    pub voters: i32,
    pub votes: HashMap<Id, i32>,
}

impl PollDef {
    /// The poll as `ctx` sees it. `rights` is [`poll_rights`] for the
    /// viewer; `voted` is the option they chose. Counts are hidden, when the
    /// poll hides them, from everyone but voters, the item's author and
    /// holders of `social.view_hidden_results`.
    pub fn to_poll(
        &self,
        content_id: Id,
        author_id: Id,
        ctx: &ViewerCtx,
        rights: PollRights,
        counts: &PollCounts,
        voted: Option<Id>,
    ) -> Poll {
        let visible = !self.hidden_results
            || voted.is_some()
            || rights.view_hidden_results
            || ctx.owns(author_id);
        Poll {
            id: self.id,
            content_id,
            question: self.question.clone(),
            options: self
                .options
                .iter()
                .map(|(id, title)| PollOption {
                    id: *id,
                    title: title.clone(),
                    votes: visible.then(|| counts.votes.get(id).copied().unwrap_or(0)),
                })
                .collect(),
            voters: counts.voters,
            hidden_results: self.hidden_results,
            results_visible: visible,
            viewer: ctx.signed_in.then_some(PollViewer {
                voted,
                can_vote: rights.may_vote && voted.is_none(),
            }),
        }
    }
}

/// Whether the viewer may vote in polls at all.
pub fn may_vote(state: &AppState, ctx: &ViewerCtx) -> bool {
    poll_rights(state, ctx).may_vote
}

/// What the viewer may do with every poll on a page, read once for it.
#[derive(Debug, Clone, Copy, Default)]
pub struct PollRights {
    /// Signed in as a profile and allowed `social.react`.
    pub may_vote: bool,
    /// Holds `social.view_hidden_results`: sees counts a poll hides.
    pub view_hidden_results: bool,
}

/// [`PollRights`] for the viewer.
pub fn poll_rights(state: &AppState, ctx: &ViewerCtx) -> PollRights {
    let acl = state.ext::<Acl>();
    let roles = RoleSet::from_names(ctx.roles.iter().cloned());
    PollRights {
        may_vote: ctx.acting.is_some() && acl.allows(&roles, permissions::REACT),
        view_hidden_results: acl.allows(&roles, permissions::VIEW_HIDDEN_RESULTS),
    }
}

/// The polls on `content_ids` without counts, by item, in one query. Read
/// from the primary: prebuilt documents keep them.
pub async fn poll_definitions(
    state: &AppState,
    content_ids: &[Id],
) -> Result<HashMap<Id, PollDef>> {
    if content_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let raw: Vec<i64> = content_ids.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.content_id AS "content_id: Id", p.question, p.hidden_results,
                  array_agg(o.id ORDER BY o.position) AS "option_ids!: Vec<i64>",
                  array_agg(o.title ORDER BY o.position) AS "option_titles!: Vec<String>"
           FROM polls p JOIN poll_options o ON o.poll_id = p.id
           WHERE p.content_id = ANY($1) GROUP BY p.id"#,
        &raw,
    )
    .fetch_all(state.db().rw())
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let def = PollDef {
                id: r.id,
                question: r.question,
                hidden_results: r.hidden_results,
                options: r
                    .option_ids
                    .into_iter()
                    .map(Id::from_raw)
                    .zip(r.option_titles)
                    .collect(),
            };
            (r.content_id, def)
        })
        .collect())
}

/// Polls on `content_ids`, which the caller has checked the viewer may see,
/// by item. Three queries at most.
pub async fn polls_for(
    state: &AppState,
    ctx: &ViewerCtx,
    content_ids: &[Id],
) -> Result<HashMap<Id, Poll>> {
    if content_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let raw: Vec<i64> = content_ids.iter().map(|id| id.get()).collect();
    let polls = sqlx::query!(
        r#"SELECT p.id AS "id: Id", p.content_id AS "content_id: Id", p.question, p.hidden_results, p.voters,
                  c.author_id AS "author_id: Id"
           FROM polls p JOIN content c ON c.id = p.content_id WHERE p.content_id = ANY($1)"#,
        &raw,
    )
    .fetch_all(state.db().ro())
    .await?;
    if polls.is_empty() {
        return Ok(HashMap::new());
    }
    let poll_ids: Vec<i64> = polls.iter().map(|p| p.id.get()).collect();
    let options = async {
        Ok::<_, Error>(
            sqlx::query!(
                r#"SELECT id AS "id: Id", poll_id AS "poll_id: Id", title, votes
                   FROM poll_options WHERE poll_id = ANY($1) ORDER BY poll_id, position"#,
                &poll_ids,
            )
            .fetch_all(state.db().ro())
            .await?,
        )
    };
    let votes = async {
        let Some(me) = ctx.acting else {
            return Ok(HashMap::new());
        };
        Ok::<_, Error>(
            sqlx::query!(
                r#"SELECT poll_id AS "poll_id: Id", option_id AS "option_id: Id"
                   FROM poll_votes WHERE profile_id = $1 AND poll_id = ANY($2)"#,
                me.get(),
                &poll_ids,
            )
            .fetch_all(state.db().ro())
            .await?
            .into_iter()
            .map(|v| (v.poll_id, v.option_id))
            .collect::<HashMap<Id, Id>>(),
        )
    };
    let (options, votes) = futures::try_join!(options, votes)?;
    let mut defs: HashMap<Id, (Vec<(Id, String)>, PollCounts)> = HashMap::new();
    for o in options {
        let (titles, counts) = defs.entry(o.poll_id).or_default();
        titles.push((o.id, o.title));
        counts.votes.insert(o.id, o.votes);
    }
    let rights = poll_rights(state, ctx);
    Ok(polls
        .into_iter()
        .map(|p| {
            let (options, mut counts) = defs.remove(&p.id).unwrap_or_default();
            counts.voters = p.voters;
            let def = PollDef {
                id: p.id,
                question: p.question,
                hidden_results: p.hidden_results,
                options,
            };
            let poll = def.to_poll(
                p.content_id,
                p.author_id,
                ctx,
                rights,
                &counts,
                votes.get(&p.id).copied(),
            );
            (p.content_id, poll)
        })
        .collect())
}

/// The item a poll is on, if the viewer may see it.
async fn poll_item(state: &AppState, ctx: &ViewerCtx, id: Id) -> Result<una_content::ContentMeta> {
    let content_id = poll_content(state, id).await?;
    visible_item(state, ctx, content_id)
        .await
        .map_err(|_| Error::not_found("poll"))
}

/// The item a poll is on, if the viewer may vote there: what its
/// audience shows them, not what report access or an elevation opens.
async fn poll_to_vote_on(
    state: &AppState,
    ctx: &ViewerCtx,
    id: Id,
) -> Result<una_content::ContentMeta> {
    let content_id = poll_content(state, id).await?;
    item_to_take_part(state, ctx, content_id)
        .await
        .map_err(|_| Error::not_found("poll"))
}

async fn poll_content(state: &AppState, id: Id) -> Result<Id> {
    let content_id = sqlx::query_scalar!(
        r#"SELECT content_id AS "id: Id" FROM polls WHERE id = $1"#,
        id.get()
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("poll"))?;
    Ok(content_id)
}

async fn load_poll(state: &AppState, ctx: &ViewerCtx, content_id: Id) -> Result<Poll> {
    polls_for(state, ctx, &[content_id])
        .await?
        .remove(&content_id)
        .ok_or(Error::not_found("poll"))
}

#[utoipa::path(
    get, path = "/polls/{id}", tag = "social", operation_id = "getPoll", security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses((status = 200, body = Poll), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn get_poll(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<Poll>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let item = poll_item(&state, &ctx, id).await?;
    Ok(Json(load_poll(&state, &ctx, item.id).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PollVote {
    pub option_id: Id,
}

/// Votes for one option. Votes are final.
#[utoipa::path(
    put, path = "/polls/{id}/vote", tag = "social", operation_id = "votePoll",
    params(("id" = Id, Path)),
    request_body = PollVote,
    responses(
        (status = 200, description = "The poll with the vote counted.", body = Poll),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`already_voted`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, description = "`unknown_option`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn vote(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Json(request): Json<PollVote>,
) -> ApiResult<Json<Poll>> {
    let actor = viewer.require_profile()?;
    acl.check(&viewer.roles, permissions::REACT)?;
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = poll_to_vote_on(&state, &ctx, id).await?;

    let mut tx = state.db().rw().begin().await?;
    let option = sqlx::query_scalar!(
        "SELECT id FROM poll_options WHERE id = $1 AND poll_id = $2",
        request.option_id.get(),
        id.get(),
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::invalid(
        "option_id",
        "unknown_option",
        "Choose one of the poll's answers.",
    ))?;
    let inserted = sqlx::query!(
        "INSERT INTO poll_votes (poll_id, profile_id, option_id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
        id.get(),
        actor.get(),
        option,
    )
    .execute(&mut *tx)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict("already_voted").into());
    }
    sqlx::query!(
        "UPDATE poll_options SET votes = votes + 1 WHERE id = $1",
        option
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE polls SET voters = voters + 1 WHERE id = $1",
        id.get()
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(load_poll(&state, &ctx, item.id).await?))
}

/// Adds a poll to an item that has none. Only its author may.
#[utoipa::path(
    post, path = "/content/{id}/poll", tag = "social", operation_id = "addPoll",
    params(("id" = Id, Path)),
    request_body = NewPoll,
    responses(
        (status = 201, body = Poll),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`poll_exists`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn add_poll(
    State(state): State<AppState>,
    viewer: Viewer,
    Path(id): Path<Id>,
    Valid(request): Valid<NewPoll>,
) -> ApiResult<(StatusCode, Json<Poll>)> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = visible_item(&state, &ctx, id).await?;
    if !ctx.owns(item.author_id) {
        return Err(Error::forbidden("not_author").into());
    }
    if item.kind == "comment" {
        return Err(Error::forbidden("polls_not_allowed").into());
    }
    if let Some(spec) = state.ext::<crate::kind::Specs>().get(&item.kind) {
        crate::kind::check_author(&state, &viewer, &spec, &item).await?;
    }
    let mut tx = state.db().rw().begin().await?;
    create_poll(&mut tx, &state, id, &request, "poll").await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(load_poll(&state, &ctx, id).await?),
    ))
}

/// Removes a poll and its votes, for its item's author or `social.moderate`.
#[utoipa::path(
    delete, path = "/polls/{id}", tag = "social", operation_id = "deletePoll",
    params(("id" = Id, Path)),
    responses(
        (status = 204, description = "Deleted."),
        (status = 403, body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn delete_poll(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    Path(id): Path<Id>,
) -> ApiResult<StatusCode> {
    let ctx = ViewerCtx::load(&state, &MaybeViewer(Some(viewer.clone()))).await?;
    let item = poll_item(&state, &ctx, id).await?;
    let moderates = acl.allows(&viewer.roles, permissions::MODERATE);
    if !moderates && !ctx.owns(item.author_id) {
        return Err(Error::forbidden("not_author").into());
    }
    sqlx::query!("DELETE FROM polls WHERE id = $1", id.get())
        .execute(state.db().rw())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}
