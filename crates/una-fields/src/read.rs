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
use una_acl::{Acl, RoleSet};
use una_core::{Error, Id};
use una_identity::{FieldAudience, FieldValue, MaybeViewer, ProfileKind, ProfileStatus};
use una_kernel::http::{ApiResult, Json, Path, Problem};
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

/// How the viewer stands to a profile's owner, worked out once a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Relation {
    Guest,
    /// Signed in, neither following nor a friend.
    Member,
    Follower,
    Friend,
    /// Either blocks the other: sees none of the values.
    Blocked,
    /// The account the profile belongs to.
    Owner,
    /// Staff with `fields.view_hidden` (admins, as UNA lets only them past
    /// field privacy).
    Staff,
}

impl Relation {
    /// Whether a value with `audience` reaches the viewer. A value for
    /// members never reaches a guest, nor one for followers or friends.
    pub(crate) fn sees(self, audience: FieldAudience) -> bool {
        use FieldAudience as A;
        match self {
            Self::Owner | Self::Staff => true,
            Self::Blocked => false,
            Self::Guest => audience == A::Public,
            Self::Member => matches!(audience, A::Public | A::Members),
            Self::Follower => matches!(audience, A::Public | A::Members | A::Followers),
            Self::Friend => audience != A::Private,
        }
    }

    /// Whether the viewer is told each value's audience, as the owner and
    /// staff are.
    pub(crate) fn sees_every_field(self) -> bool {
        matches!(self, Self::Owner | Self::Staff)
    }

    /// Whether the viewer, holding `roles`, sees `stored`'s value: the
    /// field's role limit and the value's audience both let them. The role
    /// limit binds the owner too, as UNA's level masks do (a field for staff
    /// isn't its owner's to read); staff with `fields.view_hidden` pass it.
    pub(crate) fn sees_value(self, roles: &RoleSet, stored: &Stored<'_>) -> bool {
        let limited = self != Self::Staff && !stored.def.open_to(roles);
        !limited && self.sees(stored.audience)
    }
}

/// Who is looking, as [`relation`] needs it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Looker<'a> {
    /// The signed-in account; `None` for a guest.
    pub(crate) account: Option<Id>,
    /// The profile it acts as.
    pub(crate) acting: Option<Id>,
    pub(crate) roles: &'a RoleSet,
}

/// The viewer's relation to `profile`, owned by `owner`: one query when
/// they act as a profile other than it, none otherwise.
pub(crate) async fn relation(
    state: &AppState,
    looker: Looker<'_>,
    profile: Id,
    owner: Id,
) -> una_core::Result<Relation> {
    let Some(account) = looker.account else {
        return Ok(Relation::Guest);
    };
    if account == owner {
        return Ok(Relation::Owner);
    }
    if state
        .ext::<Acl>()
        .allows(looker.roles, permissions::VIEW_HIDDEN)
    {
        return Ok(Relation::Staff);
    }
    let Some(acting) = looker.acting else {
        return Ok(Relation::Member);
    };
    let ties = sqlx::query!(
        r#"SELECT EXISTS (SELECT 1 FROM blocks
                          WHERE (blocker_id = $1 AND blocked_id = $2) OR (blocker_id = $2 AND blocked_id = $1))
                  AS "blocked!",
                  EXISTS (SELECT 1 FROM friendships WHERE a_id = LEAST($1, $2) AND b_id = GREATEST($1, $2))
                  AS "friends!",
                  EXISTS (SELECT 1 FROM follows WHERE follower_id = $1 AND followee_id = $2)
                  AS "follows!""#,
        acting.get(),
        profile.get(),
    )
    .fetch_one(state.db().ro())
    .await?;
    Ok(if ties.blocked {
        Relation::Blocked
    } else if ties.friends {
        Relation::Friend
    } else if ties.follows {
        Relation::Follower
    } else {
        Relation::Member
    })
}

/// What a profile's fields say, to one viewer.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProfileInfo {
    pub profile_id: Id,
    /// The values the viewer may see of the fields shown in profiles'
    /// information, in the fields' order; fields without a value are left
    /// out. None for a viewer either profile blocks.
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
#[utoipa::path(
    get,
    path = "/profiles/{id}/info",
    tag = "profiles",
    operation_id = "getProfileInfo",
    security((), ("session" = []), ("bearer" = [])),
    params(("id" = Id, Path)),
    responses(
        (status = 200, body = ProfileInfo),
        (status = 404, body = Problem, content_type = "application/problem+json"),
    ),
)]
pub(crate) async fn get_profile_info(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    Path(id): Path<Id>,
) -> ApiResult<Json<ProfileInfo>> {
    let roles = viewer.roles();
    let profile = una_identity::load_profiles_by_ids(&state, &[id])
        .await?
        .into_iter()
        .next()
        .filter(|p| p.kind != ProfileKind::Group)
        .ok_or(Error::not_found("profile"))?;
    state
        .ext::<Acl>()
        .check(&roles, una_identity::permissions::PROFILES_VIEW)?;
    let owner = viewer.account_id() == Some(profile.account_id);
    if profile.status != ProfileStatus::Active && !owner && !roles.is_staff() {
        return Err(Error::not_found("profile").into());
    }
    let Some(form) = FieldForm::of(profile.kind) else {
        return Err(Error::not_found("profile").into());
    };
    let looker = Looker {
        account: viewer.account_id(),
        acting: viewer.0.as_ref().and_then(|v| v.profile_id),
        roles: &roles,
    };
    let relation = relation(&state, looker, id, profile.account_id).await?;
    if relation == Relation::Blocked {
        return Ok(Json(ProfileInfo {
            profile_id: id,
            fields: Vec::new(),
        }));
    }
    let snapshot = state.ext::<Definitions>().current();
    let cells = stored(&state, id).await?;
    let fields = decode(&snapshot, form, &cells)
        .into_iter()
        .filter(|s| s.def.shown_in(FieldDisplay::Info))
        .filter(|s| relation.sees_value(&roles, s))
        .map(|s| InfoField {
            name: s.def.name.clone(),
            label_key: format!("form.fields.{}", s.def.name),
            choice_keys: choice_keys(s.def, &s.value),
            audience: relation.sees_every_field().then_some(s.audience),
            value: s.value,
        })
        .collect();
    Ok(Json(ProfileInfo {
        profile_id: id,
        fields,
    }))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Every audience against every relation: a guest sees only public
    /// values, never members-only ones; a block hides everything.
    #[test]
    fn who_sees_which_audience() {
        use FieldAudience as A;
        use Relation as R;
        let all = [A::Public, A::Members, A::Followers, A::Friends, A::Private];
        let seen =
            |relation: R| -> Vec<A> { all.into_iter().filter(|a| relation.sees(*a)).collect() };
        assert_eq!(seen(R::Guest), [A::Public]);
        assert_eq!(seen(R::Member), [A::Public, A::Members]);
        assert_eq!(seen(R::Follower), [A::Public, A::Members, A::Followers]);
        assert_eq!(
            seen(R::Friend),
            [A::Public, A::Members, A::Followers, A::Friends]
        );
        assert_eq!(seen(R::Blocked), []);
        assert_eq!(seen(R::Owner), all);
        assert_eq!(seen(R::Staff), all);
    }
}
