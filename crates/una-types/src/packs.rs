//! Declarative App Packs & Starter Recipes (`studio.apps`):
//!
//! Bundles zero-DDL `TypeManifest` definitions and budgeted `DeclaredSignal`s
//! into a versioned, SHA-256 digest-bound unit that installs atomically in one
//! transaction with zero runtime DDL and zero arbitrary code execution.

use std::fmt::Write as _;

use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use una_admin::{audit_in, permissions, require_admin, require_admin_change};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Page, PageRequest, Validate};
use una_identity::Viewer;
use una_kernel::AppState;
use una_kernel::http::{ApiResult, ClientIp, Ext, Json, Path, Problem, Query, Valid};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::admin::{CreateTypeDraftRequest, publish_spec_in_tx};
use crate::schema::{
    CHANGE_TOPIC, TypeFieldKind, TypeFieldSpec, TypeRegistry, TypeSlot, valid_key, validate_fields,
};
use crate::signals::{NewDeclaredSignal, upsert_pack_signal_in_tx, validate_signal_fields};

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_recipes))
        .routes(routes!(list_packs, create_pack_draft))
        .routes(routes!(install_pack))
        .routes(routes!(discard_pack))
        .routes(routes!(set_pack_disabled))
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[schema(example = json!({
    "types": [],
    "signals": [{
        "signal_key": "sample_audit",
        "label_en": "Sample audit",
        "label_ru": "Пример аудита",
        "event_type": "types.item_created",
        "action_kind": "audit_event",
        "action_config_json": "{}",
        "daily_budget": 100
    }]
}))]
pub struct AppPackSpec {
    #[serde(default)]
    pub types: Vec<CreateTypeDraftRequest>,
    #[serde(default)]
    pub signals: Vec<NewDeclaredSignal>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AppPackInfo {
    pub id: Id,
    pub pack_key: String,
    pub version: i32,
    pub status: String,
    pub label_en: String,
    pub label_ru: String,
    pub description_en: String,
    pub description_ru: String,
    pub manifest: AppPackSpec,
    pub digest: String,
    pub disabled: bool,
    pub created_by: Option<Id>,
    pub installed_by: Option<Id>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub installed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AppPackRecipe {
    pub pack_key: String,
    pub label_en: String,
    pub label_ru: String,
    pub description_en: String,
    pub description_ru: String,
    pub manifest: AppPackSpec,
}

#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct CreateAppPackDraftRequest {
    #[schema(example = "job_board")]
    pub pack_key: String,
    #[schema(example = "Job Board")]
    pub label_en: String,
    #[schema(example = "Биржа вакансий")]
    pub label_ru: String,
    #[serde(default)]
    pub description_en: String,
    #[serde(default)]
    pub description_ru: String,
    pub manifest: AppPackSpec,
}

impl Validate for CreateAppPackDraftRequest {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        self.pack_key = self.pack_key.trim().to_owned();
        self.label_en = self.label_en.trim().to_owned();
        self.label_ru = self.label_ru.trim().to_owned();
        self.description_en = self.description_en.trim().to_owned();
        self.description_ru = self.description_ru.trim().to_owned();
        let mut checks = Checks::default();
        checks.fail_if(
            !valid_key(&self.pack_key, 2),
            "pack_key",
            "invalid_key",
            "Use 2 to 48 lowercase letters, digits and underscores starting with a letter.",
        );
        checks.fail_if(
            self.label_en.is_empty() || self.label_en.chars().count() > 80,
            "label_en",
            "invalid_length",
            "Use 1 to 80 characters.",
        );
        checks.fail_if(
            self.label_ru.is_empty() || self.label_ru.chars().count() > 80,
            "label_ru",
            "invalid_length",
            "Use 1 to 80 characters.",
        );
        checks.fail_if(
            self.manifest.types.len() > 16 || self.manifest.signals.len() > 16,
            "manifest",
            "too_many",
            "An App Pack may bundle at most 16 types and 16 signals.",
        );
        for (i, t) in self.manifest.types.iter().enumerate() {
            if !valid_key(&t.type_key, 2) {
                checks.fail_if(
                    true,
                    format!("manifest.types[{i}].type_key"),
                    "invalid_key",
                    "Use a valid snake_case type key.",
                );
            }
            if let Err(errs) = validate_fields(&t.fields) {
                for err in errs {
                    checks.fail_if(
                        true,
                        format!("manifest.types[{i}].{}", err.field),
                        err.code,
                        err.message,
                    );
                }
            }
        }
        for (i, s) in self.manifest.signals.iter().enumerate() {
            validate_signal_fields(s, &format!("manifest.signals[{i}]"), &mut checks);
        }
        checks.finish(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InstallAppPackRequest {
    #[schema(example = "0000000000000000000000000000000000000000000000000000000000000000")]
    pub digest: String,
}

impl Validate for InstallAppPackRequest {
    type Checked = Self;

    fn validate(mut self) -> Result<Self, Vec<FieldError>> {
        self.digest = self.digest.trim().to_ascii_lowercase();
        let mut checks = Checks::default();
        checks.fail_if(
            self.digest.len() != 64 || !self.digest.bytes().all(|b| b.is_ascii_hexdigit()),
            "digest",
            "invalid_digest",
            "Provide the exact 64-character SHA-256 hex digest of the pack draft.",
        );
        checks.finish(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetPackDisabledRequest {
    pub disabled: bool,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PacksQuery {
    pub cursor: Option<String>,
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    pub status: Option<String>,
    pub pack_key: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Cursor(Id);

fn pack_digest(pack_key: &str, spec: &AppPackSpec) -> String {
    let payload = json!({ "pack_key": pack_key, "manifest": spec });
    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    let hash = Sha256::digest(&bytes);
    let mut out = String::with_capacity(64);
    for b in hash {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Built-in starter recipes operators can stage and install in two clicks.
fn starter_recipes() -> Vec<AppPackRecipe> {
    vec![
        AppPackRecipe {
            pack_key: "job_board".into(),
            label_en: "Job Board".into(),
            label_ru: "Биржа вакансий".into(),
            description_en: "Zero-DDL job listings with indexed location and salary slots plus an audit signal.".into(),
            description_ru: "Вакансии без миграций с индексируемыми слотами локации и зарплаты и сигналом аудита.".into(),
            manifest: AppPackSpec {
                types: vec![CreateTypeDraftRequest {
                    type_key: "job_listing".into(),
                    label_en: "Job listing".into(),
                    label_ru: "Вакансия".into(),
                    plural_en: "Job listings".into(),
                    plural_ru: "Вакансии".into(),
                    description_en: "Open roles posted by community members.".into(),
                    description_ru: "Открытые позиции от участников сообщества.".into(),
                    icon: "briefcase".into(),
                    fields: vec![
                        TypeFieldSpec {
                            name: "location".into(),
                            label_en: "Location".into(),
                            label_ru: "Локация".into(),
                            kind: TypeFieldKind::Text,
                            required: true,
                            slot: Some(TypeSlot::TextSlot1),
                            choices: Vec::new(),
                        },
                        TypeFieldSpec {
                            name: "salary_k".into(),
                            label_en: "Salary (k)".into(),
                            label_ru: "Зарплата (тыс.)".into(),
                            kind: TypeFieldKind::Number,
                            required: false,
                            slot: Some(TypeSlot::NumSlot1),
                            choices: Vec::new(),
                        },
                    ],
                }],
                signals: vec![NewDeclaredSignal {
                    signal_key: "job_listing_audit".into(),
                    label_en: "Audit new job listings".into(),
                    label_ru: "Аудит новых вакансий".into(),
                    event_type: "types.item_created".into(),
                    filter_type_key: Some("job_listing".into()),
                    action_kind: "audit_event".into(),
                    action_config_json: "{}".into(),
                    daily_budget: 250,
                }],
            },
        },
        AppPackRecipe {
            pack_key: "knowledge_base".into(),
            label_en: "Knowledge Base".into(),
            label_ru: "База знаний".into(),
            description_en: "Structured guides and FAQs with indexed topic filtering.".into(),
            description_ru: "Структурированные руководства и ответы с фильтрацией по темам.".into(),
            manifest: AppPackSpec {
                types: vec![CreateTypeDraftRequest {
                    type_key: "kb_guide".into(),
                    label_en: "Guide".into(),
                    label_ru: "Руководство".into(),
                    plural_en: "Guides".into(),
                    plural_ru: "Руководства".into(),
                    description_en: "Step-by-step documentation articles.".into(),
                    description_ru: "Пошаговые статьи и инструкции.".into(),
                    icon: "book-open".into(),
                    fields: vec![TypeFieldSpec {
                        name: "topic".into(),
                        label_en: "Topic".into(),
                        label_ru: "Тема".into(),
                        kind: TypeFieldKind::Select,
                        required: true,
                        slot: Some(TypeSlot::TextSlot1),
                        choices: vec!["getting_started".into(), "billing".into(), "api".into()],
                    }],
                }],
                signals: Vec::new(),
            },
        },
    ]
}

/// Lists built-in starter App Pack recipes available to stage and install.
#[utoipa::path(
    get, path = "/admin/packs/recipes", tag = "types", operation_id = "listAppPackRecipes",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    responses((status = 200, body = Vec<AppPackRecipe>)),
)]
async fn list_recipes(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<AppPackRecipe>>> {
    require_admin(&state, &viewer, permissions::APPS).await?;
    Ok(Json(starter_recipes()))
}

/// Lists App Pack drafts and installed versions, newest first.
#[utoipa::path(
    get, path = "/admin/packs", tag = "types", operation_id = "listAppPacks",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(PacksQuery),
    responses((status = 200, body = Page<AppPackInfo>)),
)]
async fn list_packs(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<PacksQuery>,
) -> ApiResult<Json<Page<AppPackInfo>>> {
    require_admin(&state, &viewer, permissions::APPS).await?;
    let page = PageRequest {
        cursor: query.cursor,
        limit: query.limit,
    };
    let after = page.after::<Cursor>()?.map(|c| c.0.get());
    let rows = sqlx::query!(
        "SELECT id, pack_key, version, status, label_en, label_ru,
                description_en, description_ru, manifest, digest, disabled,
                created_by, installed_by, created_at, updated_at, installed_at
         FROM app_packs
         WHERE ($1::text IS NULL OR status = $1)
           AND ($2::text IS NULL OR pack_key = $2)
           AND ($3::bigint IS NULL OR id < $3)
         ORDER BY id DESC
         LIMIT $4",
        query.status.as_deref(),
        query.pack_key.as_deref(),
        after,
        page.fetch_limit(),
    )
    .fetch_all(state.db().ro())
    .await?;
    let items: Vec<AppPackInfo> = rows
        .into_iter()
        .map(|r| AppPackInfo {
            id: Id::from_raw(r.id),
            pack_key: r.pack_key,
            version: r.version,
            status: r.status,
            label_en: r.label_en,
            label_ru: r.label_ru,
            description_en: r.description_en,
            description_ru: r.description_ru,
            manifest: serde_json::from_value(r.manifest).unwrap_or(AppPackSpec {
                types: Vec::new(),
                signals: Vec::new(),
            }),
            digest: r.digest,
            disabled: r.disabled,
            created_by: r.created_by.map(Id::from_raw),
            installed_by: r.installed_by.map(Id::from_raw),
            created_at: r.created_at,
            updated_at: r.updated_at,
            installed_at: r.installed_at,
        })
        .collect();
    Ok(Json(Page::from_overfetch(items, page.limit(), |p| {
        Cursor(p.id)
    })))
}

/// Stages a declarative App Pack draft for digest-bound review and install.
#[utoipa::path(
    post, path = "/admin/packs", tag = "types", operation_id = "createAppPackDraft",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    request_body = CreateAppPackDraftRequest,
    responses(
        (status = 201, body = AppPackInfo),
        (status = 422, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn create_pack_draft(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Valid(req): Valid<CreateAppPackDraftRequest>,
) -> ApiResult<(StatusCode, Json<AppPackInfo>)> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    if req.manifest.types.is_empty() && req.manifest.signals.is_empty() {
        return Err(Error::invalid(
            "manifest",
            "empty",
            "An App Pack must bundle at least one custom type or declared signal.",
        )
        .into());
    }
    let digest = pack_digest(&req.pack_key, &req.manifest);
    let manifest_json = serde_json::to_value(&req.manifest).map_err(anyhow::Error::from)?;
    let id = state.new_id()?;
    let mut tx = state.db().rw().begin().await?;
    let row = sqlx::query!(
        "INSERT INTO app_packs
             (id, pack_key, version, status, label_en, label_ru,
              description_en, description_ru, manifest, digest, created_by)
         VALUES ($1, $2, 0, 'draft', $3, $4, $5, $6, $7, $8, $9)
         RETURNING created_at, updated_at",
        id.get(),
        req.pack_key,
        req.label_en,
        req.label_ru,
        req.description_en,
        req.description_ru,
        manifest_json,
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
        "packs.draft",
        &req.pack_key,
        json!({
            "id": id,
            "digest": digest,
            "types": req.manifest.types.len(),
            "signals": req.manifest.signals.len(),
        }),
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(AppPackInfo {
            id,
            pack_key: req.pack_key,
            version: 0,
            status: "draft".into(),
            label_en: req.label_en,
            label_ru: req.label_ru,
            description_en: req.description_en,
            description_ru: req.description_ru,
            manifest: req.manifest,
            digest,
            disabled: false,
            created_by: Some(by),
            installed_by: None,
            created_at: row.created_at,
            updated_at: row.updated_at,
            installed_at: None,
        }),
    ))
}

async fn fetch_pack(
    conn: &mut sqlx::PgConnection,
    id: Id,
) -> una_core::Result<Option<AppPackInfo>> {
    let row = sqlx::query!(
        "SELECT id, pack_key, version, status, label_en, label_ru,
                description_en, description_ru, manifest, digest, disabled,
                created_by, installed_by, created_at, updated_at, installed_at
         FROM app_packs WHERE id = $1",
        id.get(),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| AppPackInfo {
        id: Id::from_raw(r.id),
        pack_key: r.pack_key,
        version: r.version,
        status: r.status,
        label_en: r.label_en,
        label_ru: r.label_ru,
        description_en: r.description_en,
        description_ru: r.description_ru,
        manifest: serde_json::from_value(r.manifest).unwrap_or(AppPackSpec {
            types: Vec::new(),
            signals: Vec::new(),
        }),
        digest: r.digest,
        disabled: r.disabled,
        created_by: r.created_by.map(Id::from_raw),
        installed_by: r.installed_by.map(Id::from_raw),
        created_at: r.created_at,
        updated_at: r.updated_at,
        installed_at: r.installed_at,
    }))
}

/// Atomically installs a draft App Pack by SHA-256 digest, publishing all bundled
/// `TypeManifest`s and upserting all bundled budgeted `DeclaredSignal`s.
#[utoipa::path(
    post, path = "/admin/packs/{id}/install", tag = "types", operation_id = "installAppPack",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(("id" = Id, Path)),
    request_body = InstallAppPackRequest,
    responses(
        (status = 200, body = AppPackInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`pack_not_draft`, `pack_digest_mismatch`, or `type_incompatible_change`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn install_pack(
    State(state): State<AppState>,
    Ext(type_registry): Ext<TypeRegistry>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
    Valid(req): Valid<InstallAppPackRequest>,
) -> ApiResult<Json<AppPackInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    let mut tx = state.db().rw().begin().await?;
    let draft = fetch_pack(&mut tx, id)
        .await?
        .ok_or(Error::not_found("app pack"))?;
    if draft.status != "draft" {
        return Err(Error::conflict("pack_not_draft").into());
    }
    if draft.digest != req.digest {
        return Err(Error::conflict("pack_digest_mismatch").into());
    }
    sqlx::query!(
        "SELECT pg_advisory_xact_lock(hashtext($1))",
        format!("una.app_pack.{}", draft.pack_key)
    )
    .execute(&mut *tx)
    .await?;
    for spec in &draft.manifest.types {
        publish_spec_in_tx(&mut tx, &state, by, spec).await?;
    }
    for sig in &draft.manifest.signals {
        upsert_pack_signal_in_tx(&mut tx, &state, &draft.pack_key, by, sig).await?;
    }
    sqlx::query!(
        "UPDATE app_packs SET status = 'superseded', updated_at = now()
         WHERE pack_key = $1 AND status = 'installed'",
        draft.pack_key,
    )
    .execute(&mut *tx)
    .await?;
    let next_version = sqlx::query_scalar!(
        r#"SELECT COALESCE(MAX(version), 0)::int + 1 AS "next!"
           FROM app_packs WHERE pack_key = $1"#,
        draft.pack_key,
    )
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE app_packs
         SET status = 'installed', version = $2, disabled = false,
             installed_by = $3, installed_at = now(), updated_at = now()
         WHERE id = $1",
        id.get(),
        next_version,
        by.get(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "packs.install",
        &draft.pack_key,
        json!({ "id": id, "version": next_version, "digest": draft.digest }),
    )
    .await?;
    una_kernel::notify(&mut tx, CHANGE_TOPIC).await?;
    una_realtime::broadcast(
        &mut tx,
        una_admin::revisions::CONFIG_CHANGED_EVENT,
        json!({ "pack_key": draft.pack_key, "version": next_version }),
    )
    .await?;
    let installed = fetch_pack(&mut tx, id)
        .await?
        .ok_or(Error::not_found("app pack"))?;
    tx.commit().await?;
    type_registry.reload(&state).await?;
    Ok(Json(installed))
}

/// Discards an uninstalled App Pack draft.
#[utoipa::path(
    post, path = "/admin/packs/{id}/discard", tag = "types", operation_id = "discardAppPackDraft",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = AppPackInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
        (status = 409, description = "`pack_not_draft`.", body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn discard_pack(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(id): Path<Id>,
) -> ApiResult<Json<AppPackInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    let mut tx = state.db().rw().begin().await?;
    let draft = fetch_pack(&mut tx, id)
        .await?
        .ok_or(Error::not_found("app pack"))?;
    if draft.status != "draft" {
        return Err(Error::conflict("pack_not_draft").into());
    }
    sqlx::query!(
        "UPDATE app_packs SET status = 'discarded', updated_at = now() WHERE id = $1",
        id.get(),
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "packs.discard",
        &draft.pack_key,
        json!({ "id": id }),
    )
    .await?;
    tx.commit().await?;
    let mut conn = state.db().rw().acquire().await?;
    let updated = fetch_pack(&mut conn, id)
        .await?
        .ok_or(Error::not_found("app pack"))?;
    Ok(Json(updated))
}

/// Disables or re-enables an installed App Pack and its bundled signals without deleting data.
#[utoipa::path(
    put, path = "/admin/packs/{key}/disabled", tag = "types", operation_id = "setAppPackDisabled",
    extensions(("x-una-permission" = json!(["studio.apps"]))),
    params(("key" = String, Path)),
    request_body = SetPackDisabledRequest,
    responses(
        (status = 200, body = AppPackInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn set_pack_disabled(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Path(key): Path<String>,
    Json(req): Json<SetPackDisabledRequest>,
) -> ApiResult<Json<AppPackInfo>> {
    let by = require_admin_change(&state, &viewer, permissions::APPS).await?;
    let mut tx = state.db().rw().begin().await?;
    let id = sqlx::query_scalar!(
        "UPDATE app_packs SET disabled = $2, updated_at = now()
         WHERE pack_key = $1 AND status = 'installed'
         RETURNING id",
        key,
        req.disabled,
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(Error::not_found("app pack"))?;
    sqlx::query!(
        "UPDATE declared_signals SET enabled = $2, updated_at = now() WHERE pack_key = $1",
        key,
        !req.disabled,
    )
    .execute(&mut *tx)
    .await?;
    audit_in(
        &mut tx,
        &state,
        by,
        ip,
        "packs.set_disabled",
        &key,
        json!({ "disabled": req.disabled }),
    )
    .await?;
    tx.commit().await?;
    let mut conn = state.db().rw().acquire().await?;
    let updated = fetch_pack(&mut conn, Id::from_raw(id))
        .await?
        .ok_or(Error::not_found("app pack"))?;
    Ok(Json(updated))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Digests are stored with their packs and compared with new ones: what
    /// one is made from can't change. Its keys are in the order they are
    /// declared, not sorted.
    #[test]
    fn a_packs_digest_is_what_it_was() {
        let spec: AppPackSpec = serde_json::from_value(json!({
            "types": [{
                "type_key": "job_listing",
                "label_en": "Job",
                "label_ru": "Вакансия",
                "plural_en": "Jobs",
                "plural_ru": "Вакансии",
                "fields": [{
                    "name": "location",
                    "label_en": "Location",
                    "label_ru": "Локация",
                    "kind": "text",
                    "slot": "text_slot_1"
                }]
            }],
            "signals": [{
                "signal_key": "job_audit",
                "label_en": "Audit",
                "label_ru": "Аудит",
                "event_type": "types.item_created",
                "filter_type_key": "job_listing",
                "action_kind": "audit_event",
                "action_config_json": "{\"z\":1,\"a\":{\"y\":2,\"b\":3}}",
                "daily_budget": 100
            }]
        }))
        .unwrap();
        assert_eq!(
            pack_digest("job_board", &spec),
            "2d475dfd589a364b04a3185b290ac3fdba981af5b2e09383bdc35722736f6a7f"
        );
    }
}
