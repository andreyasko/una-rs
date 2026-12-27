//! Admin API for Runtime Type Manifests (`studio.structure`):
//! draft -> digest-bound publish (with schema compatibility check) ->
//! discard -> enable/disable. Types are never deleted once published.

use axum::extract::State;
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_admin::{audit_in, permissions, require_admin, require_admin_change};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::schema::{
    CHANGE_TOPIC, TypeFieldSpec, TypeManifestInfo, TypeManifestStatus, TypeRegistry,
    manifest_digest, valid_key, validate_fields,
};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_manifests, create_draft))
        .routes(routes!(publish_manifest))
        .routes(routes!(discard_manifest))
        .routes(routes!(set_disabled))
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ManifestsQuery {
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    pub status: Option<TypeManifestStatus>,
    pub type_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CreateTypeDraftRequest {
    #[schema(example = "job_listing")]
    pub type_key: String,
    #[schema(example = "Job listing")]
    pub label_en: String,
    #[schema(example = "Вакансия")]
    pub label_ru: String,
    #[schema(example = "Job listings")]
    pub plural_en: String,
    #[schema(example = "Вакансии")]
    pub plural_ru: String,
    #[serde(default)]
    pub description_en: String,
    #[serde(default)]
    pub description_ru: String,
    #[serde(default = "default_icon")]
    #[schema(default = "layers")]
    pub icon: String,
    #[serde(default)]
    pub fields: Vec<TypeFieldSpec>,
}

fn default_icon() -> String {
    "layers".to_owned()
}

impl Validate for CreateTypeDraftRequest {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        self.type_key = self.type_key.trim().to_owned();
        self.label_en = self.label_en.trim().to_owned();
        self.label_ru = self.label_ru.trim().to_owned();
        self.plural_en = self.plural_en.trim().to_owned();
        self.plural_ru = self.plural_ru.trim().to_owned();
        self.description_en = self.description_en.trim().to_owned();
        self.description_ru = self.description_ru.trim().to_owned();
        self.icon = self.icon.trim().to_owned();
        if self.icon.is_empty() {
            self.icon = default_icon();
        }
        let mut checks = Checks::default();
        checks.fail_if(
            !valid_key(&self.type_key, 2),
            "type_key",
            "invalid_key",
            "Use 2 to 48 lowercase letters, digits and underscores starting with a letter.",
        );
        for (field, val) in [
            ("label_en", &self.label_en),
            ("label_ru", &self.label_ru),
            ("plural_en", &self.plural_en),
            ("plural_ru", &self.plural_ru),
        ] {
            checks.fail_if(
                val.is_empty() || val.chars().count() > 80,
                field,
                "invalid_length",
                "Use 1 to 80 characters.",
            );
        }
        checks.fail_if(
            self.description_en.chars().count() > 500 || self.description_ru.chars().count() > 500,
            "description_en",
            "too_long",
            "Descriptions must be 500 characters or fewer.",
        );
        checks.fail_if(
            self.icon.len() > 40
                || !self
                    .icon
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
            "icon",
            "invalid_icon",
            "Use a lowercase icon identifier.",
        );
        if let Err(field_errors) = validate_fields(&self.fields) {
            for e in field_errors {
                checks.fail(e.field, e.code, e.message);
            }
        }
        checks.finish(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublishTypeRequest {
    #[schema(example = "0000000000000000000000000000000000000000000000000000000000000000")]
    pub digest: String,
}

impl Validate for PublishTypeRequest {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        self.digest = self.digest.trim().to_ascii_lowercase();
        let mut checks = Checks::default();
        let valid_hex =
            self.digest.len() == 64 && self.digest.bytes().all(|b| b.is_ascii_hexdigit());
        checks.fail_if(
            !valid_hex,
            "digest",
            "invalid_digest",
            "Digest must be a 64-character SHA-256 hex string.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetTypeDisabledRequest {
    pub disabled: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Cursor(Id);

/// Lists runtime type manifest versions, newest first.
#[utoipa::path(
    get, path = "/admin/types", tag = "types", operation_id = "listTypeManifests",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(ManifestsQuery),
    responses((status = 200, body = Page<TypeManifestInfo>)),
)]
async fn list_manifests(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<ManifestsQuery>,
) -> ApiResult<Json<Page<TypeManifestInfo>>> {
    require_admin(&state, &viewer, permissions::STRUCTURE).await?;
    let page = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after = page.after::<Cursor>()?.map(|c| c.0.get());
    let rows = sqlx::query!(
        r#"SELECT id, type_key, version,
                  status AS "status: TypeManifestStatus",
                  label_en, label_ru, plural_en, plural_ru,
                  description_en, description_ru, icon, fields, digest, disabled,
                  created_by, published_by, created_at, updated_at, published_at
           FROM type_manifests
           WHERE ($1::type_manifest_status IS NULL OR status = $1)
             AND ($2::text IS NULL OR type_key = $2)
             AND id < COALESCE($3::bigint, 9223372036854775807)
           ORDER BY id DESC
           LIMIT $4"#,
        query.status as Option<TypeManifestStatus>,
        query.type_key.as_deref(),
        after,
        page.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let items: Vec<TypeManifestInfo> = rows
        .into_iter()
        .map(|r| TypeManifestInfo {
            id: Id::from_raw(r.id),
            type_key: r.type_key,
            version: r.version,
            status: r.status,
            label_en: r.label_en,
            label_ru: r.label_ru,
            plural_en: r.plural_en,
            plural_ru: r.plural_ru,
            description_en: r.description_en,
            description_ru: r.description_ru,
            icon: r.icon,
            fields: serde_json::from_value(r.fields).unwrap_or_default(),
            digest: r.digest,
            disabled: r.disabled,
            created_by: r.created_by.map(Id::from_raw),
            published_by: r.published_by.map(Id::from_raw),
            created_at: r.created_at,
            updated_at: r.updated_at,
            published_at: r.published_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(items, page.limit(), |m| {
        Cursor(m.id)
    })))
}

/// Stages a validated draft `TypeManifest` with EN/RU labels and typed slot mappings.
#[utoipa::path(
    post, path = "/admin/types", tag = "types", operation_id = "createTypeDraft",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    request_body = CreateTypeDraftRequest,
    responses(
        (status = 201, body = TypeManifestInfo),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_draft(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(req): Valid<CreateTypeDraftRequest>,
) -> ApiResult<(StatusCode, Json<TypeManifestInfo>)> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let digest = manifest_digest(
        &req.type_key,
        (&req.label_en, &req.label_ru, &req.plural_en, &req.plural_ru),
        &req.fields,
    );
    let fields_json = serde_json::to_value(&req.fields).map_err(anyhow::Error::from)?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        "INSERT INTO type_manifests
             (id, type_key, version, status, label_en, label_ru, plural_en, plural_ru,
              description_en, description_ru, icon, fields, digest, created_by)
         VALUES ($1, $2, 0, 'draft', $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
         RETURNING created_at, updated_at",
        id.get(),
        req.type_key,
        req.label_en,
        req.label_ru,
        req.plural_en,
        req.plural_ru,
        req.description_en,
        req.description_ru,
        req.icon,
        fields_json,
        digest,
        by.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "types.draft",
        &req.type_key,
        json!({ "id": id, "digest": digest, "field_count": req.fields.len() }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(TypeManifestInfo {
            id,
            type_key: req.type_key,
            version: 0,
            status: TypeManifestStatus::Draft,
            label_en: req.label_en,
            label_ru: req.label_ru,
            plural_en: req.plural_en,
            plural_ru: req.plural_ru,
            description_en: req.description_en,
            description_ru: req.description_ru,
            icon: req.icon,
            fields: req.fields,
            digest,
            disabled: false,
            created_by: Some(by),
            published_by: None,
            created_at: row.created_at,
            updated_at: row.updated_at,
            published_at: None,
        }),
    ))
}

pub(crate) async fn publish_spec_in_tx(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    by: Id,
    req: &CreateTypeDraftRequest,
) -> una_core::Result<i32> {
    let digest = manifest_digest(
        &req.type_key,
        (&req.label_en, &req.label_ru, &req.plural_en, &req.plural_ru),
        &req.fields,
    );
    let fields_json = serde_json::to_value(&req.fields).map_err(anyhow::Error::from)?;
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext($1))",
        format!("una.type_manifest.{}", req.type_key)
    )
    .execute(&mut *tx)
    .await?;
    let prev = sqlx::query!(
        "SELECT id, fields, disabled FROM type_manifests
         WHERE type_key = $1 AND status = 'published'",
        req.type_key,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let mut disabled = false;
    if let Some(p) = &prev {
        let prev_fields: Vec<TypeFieldSpec> =
            serde_json::from_value(p.fields.clone()).unwrap_or_default();
        check_compatibility(&mut *tx, &req.type_key, &prev_fields, &req.fields).await?;
        disabled = p.disabled;
        sqlx::query!(
            "UPDATE type_manifests SET status = 'superseded', updated_at = now() WHERE id = $1",
            p.id,
        )
        .execute(&mut *tx)
        .await?;
    }
    let next_version = sqlx::query_scalar!(
        r#"SELECT COALESCE(MAX(version), 0)::int + 1 AS "next!"
           FROM type_manifests WHERE type_key = $1"#,
        req.type_key,
    )
    .fetch_one(&mut *tx)
    .await?;
    let id = state.new_id()?;
    sqlx::query!(
        "INSERT INTO type_manifests
             (id, type_key, version, status, label_en, label_ru, plural_en, plural_ru,
              description_en, description_ru, icon, fields, digest, disabled,
              created_by, published_by, published_at)
         VALUES ($1, $2, $3, 'published', $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $14, now())",
        id.get(),
        req.type_key,
        next_version,
        req.label_en,
        req.label_ru,
        req.plural_en,
        req.plural_ru,
        req.description_en,
        req.description_ru,
        req.icon,
        fields_json,
        digest,
        disabled,
        by.get(),
    )
    .execute(&mut *tx)
    .await?;
    Ok(next_version)
}

async fn check_compatibility(
    tx: &mut sqlx::PgConnection,
    type_key: &str,
    prev_fields: &[TypeFieldSpec],
    next_fields: &[TypeFieldSpec],
) -> una_core::Result<()> {
    for old in prev_fields {
        let same_kind = next_fields
            .iter()
            .find(|n| n.name == old.name)
            .is_some_and(|n| n.kind == old.kind);
        if !same_kind {
            let has_values = sqlx::query_scalar!(
                r#"SELECT EXISTS(
                       SELECT 1 FROM type_items
                       WHERE type_key = $1 AND data ? $2
                   ) AS "exists!""#,
                type_key,
                old.name,
            )
            .fetch_one(&mut *tx)
            .await?;
            if has_values {
                return Err(Error::conflict("type_incompatible_change"));
            }
        }
    }
    Ok(())
}

/// Publishes a draft `TypeManifest` by canonical SHA-256 digest and reloads all nodes.
#[utoipa::path(
    post, path = "/admin/types/{id}/publish", tag = "types", operation_id = "publishTypeManifest",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    request_body = PublishTypeRequest,
    responses(
        (status = 200, body = TypeManifestInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`type_not_draft`, `type_digest_mismatch`, or `type_incompatible_change`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn publish_manifest(
    State(state): State<AppState>,
    Ext(type_registry): Ext<TypeRegistry>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(req): Valid<PublishTypeRequest>,
) -> ApiResult<Json<TypeManifestInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let draft = fetch_manifest(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("type manifest"))?;
    if draft.status != TypeManifestStatus::Draft {
        return Err(Error::conflict("type_not_draft").into());
    }
    if draft.digest != req.digest {
        return Err(Error::conflict("type_digest_mismatch").into());
    }
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext($1))",
        format!("una.type_manifest.{}", draft.type_key)
    )
    .execute(&mut *tx)
    .await?;

    let prev = sqlx::query!(
        "SELECT id, version, fields, disabled FROM type_manifests
         WHERE type_key = $1 AND status = 'published'",
        draft.type_key,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let mut disabled = false;
    if let Some(p) = &prev {
        let prev_fields: Vec<TypeFieldSpec> =
            serde_json::from_value(p.fields.clone()).unwrap_or_default();
        check_compatibility(&mut tx, &draft.type_key, &prev_fields, &draft.fields).await?;
        disabled = p.disabled;
        sqlx::query!(
            "UPDATE type_manifests SET status = 'superseded', updated_at = now() WHERE id = $1",
            p.id,
        )
        .execute(&mut *tx)
        .await?;
    }
    let next_version = sqlx::query_scalar!(
        r#"SELECT COALESCE(MAX(version), 0)::int + 1 AS "next!"
           FROM type_manifests WHERE type_key = $1"#,
        draft.type_key,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE type_manifests
         SET status = 'published', version = $2, disabled = $3,
             published_by = $4, published_at = now(), updated_at = now()
         WHERE id = $1",
        id.get(),
        next_version,
        disabled,
        by.get(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "types.publish",
        &draft.type_key,
        json!({ "id": id, "version": next_version, "digest": draft.digest }),
    )
    .await?;
    una_kernel::notify(&mut tx, CHANGE_TOPIC).await?;
    una_realtime::broadcast(
        &mut tx,
        una_admin::revisions::CONFIG_CHANGED_EVENT,
        json!({ "type_key": draft.type_key, "version": next_version }),
    )
    .await?;
    let published = fetch_manifest(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("type manifest"))?;
    tx.commit().await?;
    type_registry.reload(&state).await?;
    Ok(Json(published))
}

/// Discards an unpublished draft `TypeManifest`.
#[utoipa::path(
    post, path = "/admin/types/{id}/discard", tag = "types", operation_id = "discardTypeDraft",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = TypeManifestInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`type_not_draft`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn discard_manifest(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<TypeManifestInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let draft = fetch_manifest(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("type manifest"))?;
    if draft.status != TypeManifestStatus::Draft {
        return Err(Error::conflict("type_not_draft").into());
    }
    sqlx::query!(
        "UPDATE type_manifests SET status = 'discarded', updated_at = now() WHERE id = $1",
        id.get(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "types.discard",
        &draft.type_key,
        json!({ "id": id, "digest": draft.digest }),
    )
    .await?;
    let out = fetch_manifest(&mut *tx, id)
        .await?
        .ok_or(Error::not_found("type manifest"))?;
    tx.commit().await?;
    Ok(Json(out))
}

/// Enables or disables a published custom type without deleting its existing items.
#[utoipa::path(
    put, path = "/admin/types/{key}/disabled", tag = "types", operation_id = "setTypeDisabled",
    extensions(("x-una-permission" = json!(["studio.structure"]))),
    params(("key" = String, Path)),
    request_body = SetTypeDisabledRequest,
    responses(
        (status = 200, body = TypeManifestInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_disabled(
    State(state): State<AppState>,
    Ext(type_registry): Ext<TypeRegistry>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(req): Json<SetTypeDisabledRequest>,
) -> ApiResult<Json<TypeManifestInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::STRUCTURE).await?;
    let mut tx = state.db().rw().begin().await?;
    let id = sqlx::query_scalar!(
        "UPDATE type_manifests
         SET disabled = $2, updated_at = now()
         WHERE type_key = $1 AND status = 'published'
         RETURNING id",
        key,
        req.disabled,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("type manifest"))?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "types.set_disabled",
        &key,
        json!({ "disabled": req.disabled }),
    )
    .await?;
    una_kernel::notify(&mut tx, CHANGE_TOPIC).await?;
    una_realtime::broadcast(
        &mut tx,
        una_admin::revisions::CONFIG_CHANGED_EVENT,
        json!({ "type_key": key, "disabled": req.disabled }),
    )
    .await?;
    let info = fetch_manifest(&mut *tx, Id::from_raw(id))
        .await?
        .ok_or(Error::not_found("type manifest"))?;
    tx.commit().await?;
    type_registry.reload(&state).await?;
    Ok(Json(info))
}

async fn fetch_manifest<'e, E>(executor: E, id: Id) -> una_core::Result<Option<TypeManifestInfo>>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let row = sqlx::query!(
        r#"SELECT id, type_key, version,
                  status AS "status: TypeManifestStatus",
                  label_en, label_ru, plural_en, plural_ru,
                  description_en, description_ru, icon, fields, digest, disabled,
                  created_by, published_by, created_at, updated_at, published_at
           FROM type_manifests WHERE id = $1"#,
        id.get(),
    )
    .fetch_optional(executor)
    .await?;
    Ok(row.map(|r| TypeManifestInfo {
        id: Id::from_raw(r.id),
        type_key: r.type_key,
        version: r.version,
        status: r.status,
        label_en: r.label_en,
        label_ru: r.label_ru,
        plural_en: r.plural_en,
        plural_ru: r.plural_ru,
        description_en: r.description_en,
        description_ru: r.description_ru,
        icon: r.icon,
        fields: serde_json::from_value(r.fields).unwrap_or_default(),
        digest: r.digest,
        disabled: r.disabled,
        created_by: r.created_by.map(Id::from_raw),
        published_by: r.published_by.map(Id::from_raw),
        created_at: r.created_at,
        updated_at: r.updated_at,
        published_at: r.published_at,
    }))
}
