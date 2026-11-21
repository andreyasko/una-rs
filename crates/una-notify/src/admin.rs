//! The site's defaults for each kind of notification and channel, which
//! admins change in Studio: what a profile gets until it chooses, and
//! whether a channel is allowed for the kind at all (UNA's `active`).

use std::collections::BTreeMap;

use axum::extract::State;
use serde::{Deserialize, Serialize};
use serde_json::json;
use una_core::{Error, Result};
use una_identity::Viewer;
use una_kernel::http::{ApiResult, ClientIp, Json};
use una_kernel::{AppState, Channel, NotificationGroup};
use utoipa::ToSchema;

use crate::prefs::{MAX_CHANGES, read_overrides, spec};

/// A kind of notification with the site's defaults for each channel.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationDefault {
    pub kind: String,
    /// The module that declares it.
    pub module: String,
    pub group: NotificationGroup,
    /// What it's about, in English, for admins.
    pub description: String,
    /// The channels it may go out on, in order.
    pub channels: Vec<ChannelDefault>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelDefault {
    pub channel: Channel,
    /// What the module declares.
    pub declared: bool,
    /// The site's default, for profiles that chose nothing: the admin's
    /// choice, or `declared`.
    pub enabled: bool,
    /// Whether it goes out on this channel at all. When it doesn't, no
    /// profile gets it there, whatever it chose, and none can choose it.
    pub allowed: bool,
}

async fn defaults<'e>(
    state: &AppState,
    db: impl sqlx::PgExecutor<'e>,
) -> Result<Vec<NotificationDefault>> {
    let overrides = read_overrides(db).await?;
    Ok(NotificationGroup::ALL
        .iter()
        .flat_map(|g| state.notifications().iter().filter(move |n| n.group == *g))
        .map(|spec| NotificationDefault {
            kind: spec.kind.to_owned(),
            module: spec.module().to_owned(),
            group: spec.group,
            description: spec.description.to_owned(),
            channels: spec
                .channels()
                .filter_map(|c| {
                    let declared = spec.default_for(c)?;
                    let o = overrides.get(&(spec.kind.to_owned(), c));
                    Some(ChannelDefault {
                        channel: c,
                        declared,
                        enabled: o.map_or(declared, |o| o.enabled),
                        allowed: o.is_none_or(|o| o.allowed),
                    })
                })
                .collect(),
        })
        .collect())
}

/// Every kind of notification with the site's defaults for each channel.
#[utoipa::path(get, path = "/admin/notifications/defaults", tag = "admin", operation_id = "listNotificationDefaults", extensions(("x-una-permission" = json!(["studio.extensions"]))), responses((status = 200, body = Vec<NotificationDefault>)))]
pub(crate) async fn list_defaults(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<NotificationDefault>>> {
    una_admin::require_admin(&state, &viewer, una_admin::permissions::EXTENSIONS).await?;
    Ok(Json(defaults(&state, state.db().ro()).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NotificationDefaultsUpdate {
    /// At most 200.
    pub changes: Vec<NotificationDefaultChange>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NotificationDefaultChange {
    pub kind: String,
    pub channel: Channel,
    /// The default for profiles that chose nothing.
    pub enabled: bool,
    /// `false` switches the channel off for the kind, for everyone.
    pub allowed: bool,
}

/// Changes the site's defaults; answers them all as they are now. A
/// change back to what the module declares, and allowed, removes the
/// override.
#[utoipa::path(put, path = "/admin/notifications/defaults", tag = "admin", operation_id = "updateNotificationDefaults", extensions(("x-una-permission" = json!(["studio.extensions"]))), request_body = NotificationDefaultsUpdate, responses((status = 200, body = Vec<NotificationDefault>)))]
pub(crate) async fn update_defaults(
    State(state): State<AppState>,
    viewer: Viewer,
    ip: ClientIp,
    Json(update): Json<NotificationDefaultsUpdate>,
) -> ApiResult<Json<Vec<NotificationDefault>>> {
    let account =
        una_admin::require_admin_change(&state, &viewer, una_admin::permissions::EXTENSIONS)
            .await?;
    if update.changes.len() > MAX_CHANGES {
        return Err(Error::invalid(
            "changes",
            "too_many",
            format!("at most {MAX_CHANGES} changes"),
        )
        .into());
    }
    let mut declared = Vec::with_capacity(update.changes.len());
    for (i, change) in update.changes.iter().enumerate() {
        let Some(spec) = spec(&state, &change.kind) else {
            return Err(Error::invalid(
                format!("changes[{i}].kind"),
                "unknown_kind",
                "no such kind of notification",
            )
            .into());
        };
        let Some(default) = spec.default_for(change.channel) else {
            return Err(Error::invalid(
                format!("changes[{i}].channel"),
                "not_offered",
                "this kind doesn't go out on this channel",
            )
            .into());
        };
        declared.push(default);
    }
    // The last change of each kind and channel wins. One back to what the
    // module declares, and allowed, removes the override; the rest are
    // written in one statement.
    let last: BTreeMap<(&str, &str), (bool, bool, bool)> = update
        .changes
        .iter()
        .zip(declared)
        .map(|(c, declared)| {
            (
                (c.kind.as_str(), c.channel.as_str()),
                (c.enabled, c.allowed, declared),
            )
        })
        .collect();
    let mut set = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut cleared = (Vec::new(), Vec::new());
    for ((kind, channel), (enabled, allowed, declared)) in last {
        if allowed && enabled == declared {
            cleared.0.push(kind.to_owned());
            cleared.1.push(channel.to_owned());
        } else {
            set.0.push(kind.to_owned());
            set.1.push(channel.to_owned());
            set.2.push(enabled);
            set.3.push(allowed);
        }
    }
    let mut tx = state.db().rw().begin().await.map_err(Error::from)?;
    if !set.0.is_empty() {
        sqlx::query!(
            "INSERT INTO notification_defaults (kind, channel, enabled, allowed)
             SELECT * FROM unnest($1::text[], $2::text[], $3::bool[], $4::bool[])
             ON CONFLICT (kind, channel) DO UPDATE
             SET enabled = EXCLUDED.enabled, allowed = EXCLUDED.allowed, updated_at = now()",
            &set.0,
            &set.1,
            &set.2,
            &set.3,
        )
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
    }
    if !cleared.0.is_empty() {
        sqlx::query!(
            "DELETE FROM notification_defaults
             WHERE (kind, channel) IN (SELECT * FROM unnest($1::text[], $2::text[]))",
            &cleared.0,
            &cleared.1,
        )
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;
    }
    let answer = defaults(&state, &mut *tx).await?;
    let changes: Vec<_> = update
        .changes
        .iter()
        .map(|c| json!({ "kind": c.kind, "channel": c.channel, "enabled": c.enabled, "allowed": c.allowed }))
        .collect();
    una_admin::audit_in(
        &mut tx,
        &state,
        account,
        ip,
        "notify.defaults_changed",
        "notifications",
        json!({ "changes": changes }),
    )
    .await?;
    tx.commit().await.map_err(Error::from)?;
    Ok(Json(answer))
}
