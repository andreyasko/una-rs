//! What a profile's fields say to whoever looks at it: `GET
//! /profiles/{id}/info`, as UNA's `getProfileInfo`, and the values the
//! edit form starts from. A profile's values are kept in memory
//! (`fields.profile_values`) and forgotten when the database says they
//! changed; who may see each one is worked out per request, from the
//! viewer's relation to the owner, read once.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::State;
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use una_acl::elevation::Elevation;
use una_acl::{Acl, RoleSet};
use una_core::{Error, Id};
use una_identity::{
    FieldAudience, FieldValue, Looker, MaybeViewer, Profile, ProfileKind, ProfileStatus, Relation,
};
use una_kernel::http::{ApiResult, Ext, Json, Path, Problem};
use una_kernel::{AppState, IdCache};
use utoipa::ToSchema;

use crate::defs::{Definitions, FieldDef, FieldDisplay, FieldForm, FieldType, Snapshot};
use crate::permissions;

/// The change the triggers on `profile_field_values` send, with the profile.
pub(crate) const VALUES_CHANGED: &str = "fields.profile_values";

/// One stored row of a value.
#[derive(Debug, Clone)]
pub(crate) struct Cell {
    field: Id,
    t: Option<String>,
    n: Option<f64>,
    d: Option<NaiveDate>,
    ts: Option<DateTime<Utc>>,
    b: Option<bool>,
    audience: FieldAudience,
}

/// Each profile's stored values, in field and `ord` order, kept for
/// `[cache] items_seconds`.
pub(crate) struct ProfileValues(IdCache<Arc<Vec<Cell>>>);

impl ProfileValues {
    pub(crate) fn new(state: &AppState) -> Self {
        Self(IdCache::new(
            "fields.profile_values",
            state.config().cache.items(),
        ))
    }

    pub(crate) fn changed(&self, profile: Option<&str>) {
        self.0.changed(profile);
    }
}

/// A profile's stored values: from memory, or one query.
pub(crate) async fn stored(state: &AppState, profile: Id) -> una_core::Result<Arc<Vec<Cell>>> {
    let mut found = state
        .ext::<ProfileValues>()
        .0
        .get_or_load(&[profile], Some(Arc::new(Vec::new())), |ids| async move {
            let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
            // From the primary: what's read here is kept.
            let rows = sqlx::query!(
                r#"SELECT profile_id AS "profile_id: Id", field_id AS "field_id: Id", t, n, d, ts, b,
                          audience::text AS "audience!"
                   FROM profile_field_values
                   WHERE profile_id = ANY($1)
                   ORDER BY profile_id, field_id, ord"#,
                &ids,
            )
            .fetch_all(state.db().rw())
            .await?;
            let mut values: HashMap<Id, Vec<Cell>> = HashMap::new();
            for row in rows {
                // The table's check keeps `context` out; anything else
                // unknown would be a newer server's, shown to no one.
                let audience = FieldAudience::parse(&row.audience).unwrap_or(FieldAudience::Private);
                values.entry(row.profile_id).or_default().push(Cell {
                    field: row.field_id,
                    t: row.t,
                    n: row.n,
                    d: row.d,
                    ts: row.ts,
                    b: row.b,
                    audience,
                });
            }
            Ok::<_, Error>(
                values
                    .into_iter()
                    .map(|(id, cells)| (id, Arc::new(cells)))
                    .collect(),
            )
        })
        .await?;
    Ok(found.remove(&profile).unwrap_or_default())
}

/// One field's value as stored, with the audience it has now.
pub(crate) struct Stored<'a> {
    pub(crate) def: &'a Arc<FieldDef>,
    pub(crate) value: FieldValue,
    /// By the definition as it is now ([`FieldDef::audience_of`]): the
    /// stored one where the owner may choose, the field's default where
    /// they may not.
    pub(crate) audience: FieldAudience,
}

/// The values of `form`'s fields among `cells`, in the form's order. A row
/// that doesn't fit its field's type now (a definition changed under it)
/// is left out.
pub(crate) fn decode<'a>(
    snapshot: &'a Snapshot,
    form: FieldForm,
    cells: &[Cell],
) -> Vec<Stored<'a>> {
    let mut by_field: HashMap<Id, Vec<&Cell>> = HashMap::new();
    for cell in cells {
        by_field.entry(cell.field).or_default().push(cell);
    }
    snapshot
        .fields(form)
        .iter()
        .filter_map(|def| {
            let cells = by_field.get(&def.id)?;
            let first = cells.first()?;
            Some(Stored {
                def,
                value: value_of(def.field_type, cells)?,
                audience: def.audience_of(first.audience),
            })
        })
        .collect()
}

fn value_of(field_type: FieldType, cells: &[&Cell]) -> Option<FieldValue> {
    let first = cells.first()?;
    let text = || first.t.clone();
    Some(match field_type {
        FieldType::Text => FieldValue::Text { value: text()? },
        FieldType::Textarea => FieldValue::Textarea { value: text()? },
        FieldType::RichText => FieldValue::RichText {
            value_html: text()?,
        },
        FieldType::Number => FieldValue::Number { value: first.n? },
        FieldType::Date => FieldValue::Date { value: first.d? },
        FieldType::Datetime => FieldValue::Datetime { value: first.ts? },
        FieldType::Boolean => FieldValue::Boolean { value: first.b? },
        FieldType::Select => FieldValue::Select { value: text()? },
        FieldType::Radio => FieldValue::Radio { value: text()? },
        FieldType::MultiSelect => FieldValue::MultiSelect {
            values: cells.iter().map(|c| c.t.clone()).collect::<Option<_>>()?,
        },
        FieldType::Checkboxes => FieldValue::Checkboxes {
            values: cells.iter().map(|c| c.t.clone()).collect::<Option<_>>()?,
        },
        FieldType::Range => FieldValue::Range {
            min: first.n?,
            max: cells.get(1)?.n?,
        },
    })
}

/// Whether the viewer is told each value's audience, as the owner and
/// staff are.
pub(crate) fn sees_every_field(relation: Relation) -> bool {
    matches!(relation, Relation::Owner | Relation::Staff)
}

/// Whether the viewer, holding `roles`, sees `stored`'s value: the field's
/// role limit and the value's audience both let them. The role limit binds
/// the owner too, as UNA's level masks do (a field for staff isn't its
/// owner's to read); staff with `fields.view_hidden` pass it.
pub(crate) fn sees_value(relation: Relation, roles: &RoleSet, stored: &Stored<'_>) -> bool {
    let limited = relation != Relation::Staff && !stored.def.open_to(roles);
    !limited && relation.sees(stored.audience)
}

/// Who is looking, as field values see them: staff are those with
/// `fields.view_hidden` (admins, as UNA lets only them past field privacy),
/// which isn't who a profile's own privacy lets past.
pub(crate) fn looker(
    state: &AppState,
    account: Option<Id>,
    acting: Option<Id>,
    roles: &RoleSet,
) -> Looker {
    Looker {
        account,
        acting,
        staff: state.ext::<Acl>().allows(roles, permissions::VIEW_HIDDEN),
    }
}

/// What a profile's fields say, to one viewer.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileInfo {
    pub profile_id: Id,
    /// The values the viewer may see of the fields shown in profiles'
    /// information, in the fields' order; fields without a value are left
    /// out. None for a viewer either profile blocks, when the profile is
    /// open to the public.
    pub fields: Vec<InfoField>,
}

/// One field's value in a profile's information.
#[derive(Debug, Serialize, ToSchema)]
pub struct InfoField {
    /// The field's name, as `GET /profiles/fields` lists it.
    pub name: String,
    /// The catalog key of its label, `form.fields.<name>`.
    pub label_key: String,
    /// The value, tagged with the field's type. Rich text is sanitized HTML
    /// in `value_html`; dates are `YYYY-MM-DD`.
    pub value: FieldValue,
    /// For choice fields, the catalog keys of the chosen values' words
    /// (`list.<list>.<value>`), in the value's order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choice_keys: Vec<String>,
    /// Who may see the value: for its owner and staff; `null` for others.
    pub audience: Option<FieldAudience>,
}

/// A profile's information: its fields' values the viewer may see, as
/// UNA's `getProfileInfo`, with typed values and catalog keys for labels
/// instead of translated text. Each value has its own audience (public,
/// members, followers, friends or only its owner); a field may also be
/// limited to some roles. A viewer either profile blocks sees none.
///
/// The profile's own audience comes first: a viewer its `visible_to`
/// doesn't reach, a blocked one included, is answered `403
/// profile_restricted` whatever the values' audiences are.
#[utoipa::path(
    get,
    path = "/profiles/{id}/info",
    tag = "profiles",
    operation_id = "getProfileInfo",
    security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = ProfileInfo),
        (status = 403, description = "`profile_restricted`: the profile isn't visible to the viewer.", body = Problem, content_type = "application/problem+json"),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_profile_info(
    State(state): State<AppState>,
    Ext(definitions): Ext<Definitions>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<ProfileInfo>> {
    let roles = viewer.roles();
    let (profile, form) = viewed_profile(&state, &viewer, &roles, id).await?;
    // One reading of the viewer's ties answers for the profile's audience
    // and for its values'. Staff of either kind skip it only when they pass
    // both: who may see hidden values needn't be who may see any profile.
    let mut fields = looker(
        &state,
        viewer.account_id(),
        viewer.0.as_ref().and_then(|v| v.profile_id),
        &roles,
    );
    // `fields.view_hidden` is sensitive: holding it opens nothing; an
    // elevation open on this session does, and the read is audited.
    let elevation = match &viewer.0 {
        Some(v) if fields.staff => {
            una_acl::elevation::open_for(state.db(), v.session_id, permissions::VIEW_HIDDEN).await?
        }
        _ => None,
    };
    fields.staff = elevation.is_some();
    let profiles = Looker::of(&state, &viewer).await?;
    let open = profile.visible_to == FieldAudience::Public;
    let asked = Looker {
        staff: fields.staff && (open || profiles.staff),
        ..fields
    };
    let relation = una_identity::relation(state.db().ro(), asked, id, profile.account_id).await?;
    // Whether the viewer's own ties show the profile, staff or not.
    let own_sight = open
        || match relation {
            Relation::Staff => {
                let own = una_identity::relation(
                    state.db().ro(),
                    asked.as_themselves(),
                    id,
                    profile.account_id,
                )
                .await?;
                own == Relation::Owner || own.sees(profile.visible_to)
            }
            other => other == Relation::Owner || other.sees(profile.visible_to),
        };
    if !own_sight && !profiles.staff {
        return Err(Error::forbidden("profile_restricted").into());
    }
    if !own_sight {
        // Past the profile's audience under an elevation: recorded first.
        una_identity::record_staff_read(&state, &viewer, id, "profile_info").await?;
    }
    let relation = match relation {
        Relation::Guest | Relation::Owner => relation,
        _ if fields.staff => Relation::Staff,
        other => other,
    };
    if relation == Relation::Blocked {
        return Ok(Json(ProfileInfo {
            profile_id: id,
            fields: Vec::new(),
        }));
    }
    let snapshot = definitions.current();
    let cells = stored(&state, id).await?;
    let fields = decode(&snapshot, form, &cells)
        .into_iter()
        .filter(|s| s.def.shown_in(FieldDisplay::Info))
        .filter(|s| sees_value(relation, &roles, s))
        .map(|s| InfoField {
            name: s.def.name.clone(),
            label_key: format!("form.fields.{}", s.def.name),
            choice_keys: choice_keys(s.def, &s.value),
            audience: sees_every_field(relation).then_some(s.audience),
            value: s.value,
        })
        .collect::<Vec<_>>();
    // Read as staff under the elevation: audited before it is served.
    if let (Relation::Staff, Some(elevation)) = (relation, &elevation) {
        record_hidden_read(&state, &viewer, elevation, id, &fields).await?;
    }
    Ok(Json(ProfileInfo {
        profile_id: id,
        fields,
    }))
}

/// The profile, if the viewer may see that it is there, and its form.
async fn viewed_profile(
    state: &AppState,
    viewer: &MaybeViewer,
    roles: &RoleSet,
    id: Id,
) -> ApiResult<(Profile, FieldForm)> {
    let profile = una_identity::load_profiles_by_ids(state, &[id])
        .await?
        .into_iter()
        .next()
        .filter(|p| p.kind != ProfileKind::Group)
        .ok_or(Error::not_found("profile"))?;
    if !viewer.place().holds(state.db().ro(), &profile).await? {
        return Err(Error::not_found("profile").into());
    }
    // Their own they see whatever their standing, as the profile itself.
    let owner = viewer.account_id() == Some(profile.account_id) && !profile.status.over();
    if !owner {
        state
            .ext::<Acl>()
            .check(roles, una_identity::permissions::PROFILES_VIEW)?;
    }
    if profile.status != ProfileStatus::Active
        && !owner
        && !state
            .ext::<Acl>()
            .allows(roles, una_identity::permissions::PROFILES_VIEW_INACTIVE)
    {
        return Err(Error::not_found("profile").into());
    }
    let Some(form) = FieldForm::of(profile.kind) else {
        return Err(Error::not_found("profile").into());
    };
    Ok((profile, form))
}

async fn record_hidden_read(
    state: &AppState,
    viewer: &MaybeViewer,
    elevation: &Elevation,
    id: Id,
    fields: &[InfoField],
) -> ApiResult<()> {
    let Some(v) = &viewer.0 else {
        return Ok(());
    };
    let mut conn = state.db().rw().acquire().await?;
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    una_acl::elevation::record_read(
        &mut conn,
        state.ids(),
        una_acl::Reader {
            account: v.account_id,
            profile: v.profile_id,
            session: v.session_id,
        },
        elevation,
        id.to_string(),
        una_acl::Subject::profile(id),
        serde_json::json!({ "read": "profile_fields", "fields": names }),
    )
    .await?;
    Ok(())
}

fn choice_keys(def: &FieldDef, value: &FieldValue) -> Vec<String> {
    let Some(list) = &def.list else {
        return Vec::new();
    };
    let chosen: Vec<&String> = match value {
        FieldValue::Select { value } | FieldValue::Radio { value } => vec![value],
        FieldValue::MultiSelect { values } | FieldValue::Checkboxes { values } => {
            values.iter().collect()
        }
        _ => Vec::new(),
    };
    chosen
        .into_iter()
        .map(|value| format!("list.{list}.{value}"))
        .collect()
}
