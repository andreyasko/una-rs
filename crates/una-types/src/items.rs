//! Public type catalog and keyset-paginated CRUD routes for runtime `type_items`.
//!
//! Uses `una_social::kind` for audience resolution, visibility, moderation,
//! comments, reactions, and `una_content` announcements so every runtime type
//! inherits the full social kernel with zero per-type boilerplate.

use std::collections::HashMap;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use una_acl::Acl;
use una_content::{
    Audience, ContentMeta, ContentState, Moderation, NewContent, ViewerCtx, announce,
};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::{MaybeViewer, Profile, Viewer};
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use una_social::kind::{self, NewItem, Requested, SortKey, StaffChange};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::schema::{PublicTypeInfo, TypeManifestInfo, TypeRegistry, validate_item_data};
use crate::{KIND, SPEC, permissions};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_public_types))
        .routes(routes!(get_public_type))
        .routes(routes!(list_items, create_item))
        .routes(routes!(get_item, update_item, delete_item))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TypeItemView {
    pub id: Id,
    pub type_key: String,
    pub manifest_version: i32,
    pub title: String,
    pub summary: String,
    /// Validated JSON object of the item's declared fields, serialized as a string.
    pub data_json: String,
    pub author: Profile,
    pub context_id: Option<Id>,
    pub audience: Audience,
    pub moderation: Moderation,
    pub comments_enabled: bool,
    pub comment_count: i32,
    pub can_edit: bool,
    pub can_delete: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TypeItemsQuery {
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// Exact filter on pre-indexed `text_slot_1`.
    pub text_slot_1: Option<String>,
    /// Exact filter on pre-indexed `text_slot_2`.
    pub text_slot_2: Option<String>,
    /// Minimum filter on pre-indexed `num_slot_1`.
    pub num_slot_1_min: Option<i64>,
    /// Maximum filter on pre-indexed `num_slot_1`.
    pub num_slot_1_max: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NewTypeItem {
    #[schema(example = "Senior Rust Engineer")]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    /// JSON object of declared field values matching the published TypeManifest.
    #[serde(default = "empty_object")]
    #[schema(example = "{}")]
    pub data_json: String,
    pub context_id: Option<Id>,
    pub audience: Option<Audience>,
    #[serde(default)]
    pub selected_roles: Vec<String>,
    #[serde(default = "yes")]
    pub comments_enabled: bool,
}

fn empty_object() -> String {
    "{}".to_owned()
}
fn yes() -> bool {
    true
}

impl Validate for NewTypeItem {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        self.title = self.title.trim().to_owned();
        self.summary = self.summary.trim().to_owned();
        let mut checks = Checks::default();
        checks.fail_if(
            self.title.is_empty() || self.title.chars().count() > 200,
            "title",
            "invalid_length",
            "Title must be 1 to 200 characters.",
        );
        checks.fail_if(
            self.summary.chars().count() > 2000,
            "summary",
            "too_long",
            "Summary must be 2000 characters or fewer.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateTypeItem {
    pub title: Option<String>,
    pub summary: Option<String>,
    /// Replacement JSON object of declared field values.
    pub data_json: Option<String>,
    pub audience: Option<Audience>,
    pub comments_enabled: Option<bool>,
}

impl Validate for UpdateTypeItem {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        let mut checks = Checks::default();
        if let Some(title) = self.title.as_mut() {
            *title = title.trim().to_owned();
            checks.fail_if(
                title.is_empty() || title.chars().count() > 200,
                "title",
                "invalid_length",
                "Title must be 1 to 200 characters.",
            );
        }
        if let Some(summary) = self.summary.as_mut() {
            *summary = summary.trim().to_owned();
            checks.fail_if(
                summary.chars().count() > 2000,
                "summary",
                "too_long",
                "Summary must be 2000 characters or fewer.",
            );
        }
        checks.finish(self)
    }
}

struct RawItem {
    id: Id,
    type_key: String,
    manifest_version: i32,
    title: String,
    summary: String,
    data: Value,
    comment_count: i32,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

fn active_manifest(state: &AppState, key: &str) -> una_core::Result<TypeManifestInfo> {
    let manifest = state
        .ext::<TypeRegistry>()
        .get(key)
        .ok_or(Error::not_found("type"))?;
    if manifest.disabled {
        return Err(Error::conflict("type_disabled"));
    }
    Ok(manifest)
}

/// Lists all published, active runtime content types.
#[utoipa::path(
    get, path = "/types", tag = "types", operation_id = "listPublicTypes",
    security((), ("session" = []), ("bearer" = [])),
    responses((status = 200, body = Vec<PublicTypeInfo>)),
)]
async fn list_public_types(
    Ext(type_registry): Ext<TypeRegistry>,
    _viewer: MaybeViewer,
) -> ApiResult<Json<Vec<PublicTypeInfo>>> {
    Ok(Json(type_registry.list_enabled()))
}

/// Returns the published schema for one runtime content type.
#[utoipa::path(
    get, path = "/types/{key}", tag = "types", operation_id = "getPublicType",
    security((), ("session" = []), ("bearer" = [])),
    params(("key" = String, Path)),
    responses(
        (status = 200, body = PublicTypeInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_public_type(
    Ext(type_registry): Ext<TypeRegistry>,
    _viewer: MaybeViewer,
    Path(key): Path<String>,
) -> ApiResult<Json<PublicTypeInfo>> {
    let manifest = type_registry
        .get(&key)
        .filter(|m| !m.disabled)
        .ok_or(Error::not_found("type"))?;
    Ok(Json(PublicTypeInfo::from(&manifest)))
}

/// Lists visible items of runtime type `key`, newest first, with optional pre-indexed slot filters.
#[utoipa::path(
    get, path = "/types/{key}/items", tag = "types", operation_id = "listTypeItems",
    security((), ("session" = []), ("bearer" = [])),
    params(("key" = String, Path), TypeItemsQuery),
    responses(
        (status = 200, body = Page<TypeItemView>),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn list_items(
    State(state): State<AppState>,
    Ext(type_registry): Ext<TypeRegistry>,
    viewer: MaybeViewer,
    Path(key): Path<String>,
    Query(query): Query<TypeItemsQuery>,
) -> ApiResult<Json<Page<TypeItemView>>> {
    let _ = type_registry.get(&key).ok_or(Error::not_found("type"))?;
    let page = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let ids = kind::list_ids(
        &state,
        &ctx,
        "type_items t JOIN content c ON c.id = t.id",
        SortKey::Time("c.created_at"),
        &page,
        |sql| {
            sql.push(" AND t.type_key = ").push_bind(&key);
            if let Some(ref s1) = query.text_slot_1 {
                sql.push(" AND t.text_slot_1 = ").push_bind(s1);
            }
            if let Some(ref s2) = query.text_slot_2 {
                sql.push(" AND t.text_slot_2 = ").push_bind(s2);
            }
            if let Some(min) = query.num_slot_1_min {
                sql.push(" AND t.num_slot_1 >= ").push_bind(min);
            }
            if let Some(max) = query.num_slot_1_max {
                sql.push(" AND t.num_slot_1 <= ").push_bind(max);
            }
        },
    )
    .await?;
    let views = load_views_for_ids(&state, &viewer, &ctx, &ids.items).await?;
    Ok(Json(Page {
        items: views,
        next_cursor: ids.next_cursor,
    }))
}

/// Creates a validated item of runtime type `key`, writing fixed pre-indexed slots.
#[utoipa::path(
    post, path = "/types/{key}/items", tag = "types", operation_id = "createTypeItem",
    params(("key" = String, Path)),
    request_body = NewTypeItem,
    responses(
        (status = 201, body = TypeItemView),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`type_disabled`.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_item(
    State(state): State<AppState>,
    Ext(acl): Ext<Acl>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Valid(req): Valid<NewTypeItem>,
) -> ApiResult<(StatusCode, Json<TypeItemView>)> {
    acl.check(&viewer.roles, permissions::CREATE)?;
    let manifest = active_manifest(&state, &key)?;
    let raw_data: Value = serde_json::from_str(&req.data_json)
        .map_err(|e| Error::invalid("data_json", "malformed", e.to_string()))?;
    let slots = validate_item_data(&manifest.fields, &raw_data).map_err(Error::Invalid)?;
    let author = viewer.require_profile()?;
    let shared = kind::resolve_audience(
        &state,
        &SPEC,
        author,
        req.context_id,
        req.audience,
        Requested {
            profiles: &[],
            roles: &req.selected_roles,
        },
    )
    .await?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    acl.consume_in(
        &mut tx,
        viewer.account_id,
        &viewer.roles,
        permissions::CREATE,
    )
    .await?;
    let check_text = format!("{} {}", req.title, req.summary);
    let moderation = kind::check_new(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        NewItem {
            spec: &SPEC,
            id,
            text: &check_text,
            review_new: false,
        },
    )
    .await?;
    let new_content = NewContent {
        kind: KIND,
        author_id: author,
        anonymous: false,
        context_id: req.context_id,
        audience: shared.audience,
        state: ContentState::Published,
        moderation,
        publish_at: None,
        comments_enabled: req.comments_enabled,
    };
    una_content::insert(&mut tx, id, &new_content).await?;
    una_content::insert_picks(&mut tx, id, &shared.picks).await?;
    sqlx::query!(
        "INSERT INTO type_items
             (id, type_key, manifest_version, title, summary,
              text_slot_1, text_slot_2, text_slot_3,
              num_slot_1, num_slot_2, time_slot_1, ref_slot_1, data)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)",
        id.get(),
        manifest.type_key,
        manifest.version,
        req.title,
        req.summary,
        slots.text_slot_1,
        slots.text_slot_2,
        slots.text_slot_3,
        slots.num_slot_1,
        slots.num_slot_2,
        slots.time_slot_1,
        slots.ref_slot_1,
        slots.normalized_data,
    )
    .execute(&mut *tx)
    .await?;
    announce(&mut tx, &state, id, &new_content).await?;
    crate::signals::fire_item_created(&mut tx, &state, &manifest.type_key, id, author).await?;
    tx.commit().await?;
    let (maybe, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let mut views = load_views_for_ids(&state, &maybe, &ctx, &[id]).await?;
    let view = views.pop().ok_or(Error::not_found("type item"))?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// Returns one visible item of runtime type `key`.
#[utoipa::path(
    get, path = "/types/{key}/items/{id}", tag = "types", operation_id = "getTypeItem",
    security((), ("session" = []), ("bearer" = [])),
    params(("key" = String, Path), ("id" = Id, Path)),
    responses(
        (status = 200, body = TypeItemView),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn get_item(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path((key, id)): Path<(String, Id)>,
) -> ApiResult<Json<TypeItemView>> {
    let ctx = ViewerCtx::load(&state, &viewer).await?;
    let meta = kind::visible(&state, &ctx, &SPEC, id).await?;
    let raw = fetch_raw_item(state.db().ro(), &key, id)
        .await?
        .ok_or(Error::not_found("type item"))?;
    let mut views = hydrate_items(&state, &viewer, &ctx, vec![raw], vec![meta]).await?;
    let view = views.pop().ok_or(Error::not_found("type item"))?;
    Ok(Json(view))
}

/// Updates an existing item of runtime type `key` after re-validating against its manifest.
#[utoipa::path(
    patch, path = "/types/{key}/items/{id}", tag = "types", operation_id = "updateTypeItem",
    params(("key" = String, Path), ("id" = Id, Path)),
    request_body = UpdateTypeItem,
    responses(
        (status = 200, body = TypeItemView),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn update_item(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((key, id)): Path<(String, Id)>,
    Valid(req): Valid<UpdateTypeItem>,
) -> ApiResult<Json<TypeItemView>> {
    let manifest = active_manifest(&state, &key)?;
    let (maybe, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let meta = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_edit(&state, &viewer, &ctx, &SPEC, &meta).await?;
    let existing = fetch_raw_item(state.db().rw(), &key, id)
        .await?
        .ok_or(Error::not_found("type item"))?;
    let title = req.title.unwrap_or(existing.title);
    let summary = req.summary.unwrap_or(existing.summary);
    let raw_data = match req.data_json {
        Some(s) => serde_json::from_str(&s)
            .map_err(|e| Error::invalid("data_json", "malformed", e.to_string()))?,
        None => existing.data,
    };
    let slots = validate_item_data(&manifest.fields, &raw_data).map_err(Error::Invalid)?;
    let shared = kind::resolve_change(&state, &SPEC, &meta, req.audience, None, None).await?;
    let mut tx = state.db().rw().begin().await?;
    una_content::hold(&mut tx, id).await?;
    sqlx::query!(
        "UPDATE type_items
         SET manifest_version = $2, title = $3, summary = $4,
             text_slot_1 = $5, text_slot_2 = $6, text_slot_3 = $7,
             num_slot_1 = $8, num_slot_2 = $9, time_slot_1 = $10, ref_slot_1 = $11,
             data = $12, updated_at = now()
         WHERE id = $1 AND type_key = $13",
        id.get(),
        manifest.version,
        title,
        summary,
        slots.text_slot_1,
        slots.text_slot_2,
        slots.text_slot_3,
        slots.num_slot_1,
        slots.num_slot_2,
        slots.time_slot_1,
        slots.ref_slot_1,
        slots.normalized_data,
        key,
    )
    .execute(&mut *tx)
    .await?;
    if req.audience.is_some() || req.comments_enabled.is_some() {
        kind::save_shared(&mut tx, &state, id, shared.as_ref(), req.comments_enabled).await?;
    }
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &meta,
        StaffChange::Edit,
    )
    .await?;
    tx.commit().await?;
    let mut views = load_views_for_ids(&state, &maybe, &ctx, &[id]).await?;
    let view = views.pop().ok_or(Error::not_found("type item"))?;
    Ok(Json(view))
}

/// Soft-deletes an item of runtime type `key`.
#[utoipa::path(
    delete, path = "/types/{key}/items/{id}", tag = "types", operation_id = "deleteTypeItem",
    params(("key" = String, Path), ("id" = Id, Path)),
    responses((status = 204), (status = 404, body = Problem, content_type = "application/problem+json")),
)]
async fn delete_item(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path((key, id)): Path<(String, Id)>,
) -> ApiResult<StatusCode> {
    let (_maybe, ctx) = kind::viewer_ctx(&state, &viewer).await?;
    let meta = kind::visible(&state, &ctx, &SPEC, id).await?;
    kind::require_delete(&state, &viewer, &ctx, &SPEC, &meta).await?;
    let _ = fetch_raw_item(state.db().rw(), &key, id)
        .await?
        .ok_or(Error::not_found("type item"))?;
    let mut tx = state.db().rw().begin().await?;
    una_content::set_state(&mut tx, id, ContentState::Deleted).await?;
    kind::audit_staff_change_in(
        &mut tx,
        &state,
        &viewer,
        ip.0,
        &ctx,
        &meta,
        StaffChange::Delete,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn load_views_for_ids(
    state: &AppState,
    viewer: &MaybeViewer,
    ctx: &ViewerCtx,
    ids: &[Id],
) -> una_core::Result<Vec<TypeItemView>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let raw_ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT t.id, t.type_key, t.manifest_version, t.title, t.summary, t.data,
                  t.created_at, t.updated_at, cs.comments
           FROM type_items t
           JOIN content_stats cs ON cs.content_id = t.id
           WHERE t.id = ANY($1)"#,
        &raw_ids,
    )
    .fetch_all(state.db().ro())
    .await?;
    let mut raw_map: HashMap<Id, RawItem> = rows
        .into_iter()
        .map(|r| {
            let id = Id::from_raw(r.id);
            (
                id,
                RawItem {
                    id,
                    type_key: r.type_key,
                    manifest_version: r.manifest_version,
                    title: r.title,
                    summary: r.summary,
                    data: r.data,
                    comment_count: r.comments,
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                },
            )
        })
        .collect();
    // Given back at once: hydrating takes connections of its own.
    let metas = una_content::load_all(&mut *state.db().ro().acquire().await?, ids).await?;
    let mut meta_map: HashMap<Id, ContentMeta> = metas.into_iter().map(|m| (m.id, m)).collect();
    let mut ordered_raw = Vec::with_capacity(ids.len());
    let mut ordered_meta = Vec::with_capacity(ids.len());
    for id in ids {
        if let (Some(r), Some(m)) = (raw_map.remove(id), meta_map.remove(id)) {
            ordered_raw.push(r);
            ordered_meta.push(m);
        }
    }
    hydrate_items(state, viewer, ctx, ordered_raw, ordered_meta).await
}

async fn fetch_raw_item<'e, E>(executor: E, key: &str, id: Id) -> una_core::Result<Option<RawItem>>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let row = sqlx::query!(
        r#"SELECT t.id, t.type_key, t.manifest_version, t.title, t.summary, t.data,
                  t.created_at, t.updated_at, cs.comments
           FROM type_items t
           JOIN content_stats cs ON cs.content_id = t.id
           WHERE t.id = $1 AND t.type_key = $2"#,
        id.get(),
        key,
    )
    .fetch_optional(executor)
    .await?;
    Ok(row.map(|r| RawItem {
        id: Id::from_raw(r.id),
        type_key: r.type_key,
        manifest_version: r.manifest_version,
        title: r.title,
        summary: r.summary,
        data: r.data,
        comment_count: r.comments,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }))
}

async fn hydrate_items(
    state: &AppState,
    viewer: &MaybeViewer,
    ctx: &ViewerCtx,
    items: Vec<RawItem>,
    metas: Vec<ContentMeta>,
) -> una_core::Result<Vec<TypeItemView>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let author_ids: Vec<Id> = metas.iter().map(|m| m.author_id).collect();
    let authors: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(state, &author_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let acl = state.ext::<Acl>();
    let can_edit_any = viewer
        .0
        .as_ref()
        .is_some_and(|v| acl.allows(&v.roles, permissions::EDIT_ANY));
    let may_change_own = viewer
        .0
        .as_ref()
        .is_some_and(|v| acl.may_change_own(&v.roles, permissions::CREATE));
    let can_delete_any = viewer
        .0
        .as_ref()
        .is_some_and(|v| acl.allows(&v.roles, permissions::DELETE_ANY));

    let mut out = Vec::with_capacity(items.len());
    for (raw, meta) in items.into_iter().zip(metas) {
        let Some(author) = authors.get(&meta.author_id).cloned() else {
            continue;
        };
        let is_author = ctx.owns(meta.author_id);
        out.push(TypeItemView {
            id: raw.id,
            type_key: raw.type_key,
            manifest_version: raw.manifest_version,
            title: raw.title,
            summary: raw.summary,
            data_json: raw.data.to_string(),
            author,
            context_id: meta.context_id,
            audience: meta.audience,
            moderation: meta.moderation,
            comments_enabled: meta.comments_enabled,
            comment_count: raw.comment_count,
            can_edit: is_author
                && may_change_own
                && una_social::kind::author_stands(
                    &acl,
                    ctx,
                    authors.get(&meta.author_id),
                    permissions::CREATE,
                )
                || can_edit_any,
            can_delete: is_author || can_delete_any,
            created_at: raw.created_at,
            updated_at: raw.updated_at,
        });
    }
    Ok(out)
}
