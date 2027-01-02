//! Who gets which notification where.
//!
//! Each kind declares its channels and whether each is on by default
//! ([`una_kernel::NotificationSpec`]). Admins override those defaults and
//! may switch a kind's channel off for everyone (`notification_defaults`,
//! kept in memory by every server and read again when the database says it
//! changed); a profile overrides them for itself (`notification_prefs`,
//! sparse). What goes out on a channel is
//!
//! ```text
//! allowed AND coalesce(profile, admin, code) AND what the channel needs
//! ```
//!
//! where email needs the account's notification emails switched on, a
//! confirmed address and an active account, and push an active account
//! with a device registered by a live session, through a service this
//! server sends with ([`crate::push`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use arc_swap::ArcSwap;
use axum::extract::State;
use serde::{Deserialize, Serialize};
use una_core::validate::Checks;
use una_core::{Error, FieldError, Id, Result, Validate};
use una_db::Db;
use una_identity::Viewer;
use una_kernel::http::{ApiResult, Ext, Json, Valid};
use una_kernel::{AppState, Channel, NotificationGroup, NotificationSpec};
use utoipa::ToSchema;

pub(crate) const CHANGE_TOPIC: &str = "notify.defaults";

/// Changes one request may make.
pub const MAX_CHANGES: usize = 200;

/// The cap on how many changes one request makes.
pub(crate) fn check_changes<T>(changes: &[T]) -> std::result::Result<(), Vec<FieldError>> {
    let mut checks = Checks::default();
    checks.fail_if(
        changes.len() > MAX_CHANGES,
        "changes",
        "too_many",
        format!("at most {MAX_CHANGES} changes"),
    );
    checks.finish(())
}

/// An admin's override of a kind's channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Override {
    pub(crate) enabled: bool,
    pub(crate) allowed: bool,
}

/// The admin's overrides, by kind and channel, as every server keeps them.
pub struct AdminDefaults(ArcSwap<HashMap<(String, Channel), Override>>);

impl AdminDefaults {
    pub(crate) async fn load(db: &Db) -> anyhow::Result<Self> {
        let defaults = Self(ArcSwap::from_pointee(HashMap::new()));
        defaults.reload(db).await?;
        Ok(defaults)
    }

    /// Reads them again, from the primary.
    pub(crate) async fn reload(&self, db: &Db) -> anyhow::Result<()> {
        self.0.store(Arc::new(read_overrides(db.rw()).await?));
        Ok(())
    }

    /// Whether `kind` goes out on `channel` for a profile that chose
    /// nothing, and whether it may go out on it at all. `None` when the
    /// kind doesn't offer the channel.
    pub fn base(&self, spec: &NotificationSpec, channel: Channel) -> Option<(bool, bool)> {
        let declared = spec.default_for(channel)?;
        Some(match self.0.load().get(&(spec.kind.to_owned(), channel)) {
            Some(o) => (o.enabled, o.allowed),
            None => (declared, true),
        })
    }
}

pub(crate) async fn read_overrides<'e>(
    db: impl sqlx::PgExecutor<'e>,
) -> Result<HashMap<(String, Channel), Override>> {
    let rows = sqlx::query!("SELECT kind, channel, enabled, allowed FROM notification_defaults")
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let channel = Channel::parse(&r.channel)?;
            Some((
                (r.kind, channel),
                Override {
                    enabled: r.enabled,
                    allowed: r.allowed,
                },
            ))
        })
        .collect())
}

/// What one profile chose for a kind, and what its account allows.
struct Recipient {
    email_ok: bool,
    push_ok: bool,
    chosen: [Option<bool>; 3],
}

fn index(channel: Channel) -> usize {
    match channel {
        Channel::InApp => 0,
        Channel::Email => 1,
        Channel::Push => 2,
    }
}

/// Whatever a channel needs besides the choice: an email address that
/// takes notifications, a device.
fn reachable(channel: Channel, recipient: &Recipient) -> bool {
    match channel {
        Channel::InApp => true,
        Channel::Email => recipient.email_ok,
        Channel::Push => recipient.push_ok,
    }
}

/// The kinds this site sends, in group order, as settings list them.
pub(crate) fn listed(state: &AppState) -> Vec<&NotificationSpec> {
    NotificationGroup::ALL
        .iter()
        .flat_map(|g| state.notifications().iter().filter(move |n| n.group == *g))
        .filter(|n| n.sent_here(state))
        .collect()
}

pub(crate) fn spec<'a>(state: &'a AppState, kind: &str) -> Option<&'a NotificationSpec> {
    state.notifications().iter().find(|n| n.kind == kind)
}

/// The channels each of `recipients` gets `kind` on, as the bits
/// `notifications.channels` keeps ([`Channel::bit`]); 0 for none. One
/// query, whatever the number of recipients; profiles that don't exist
/// or are deleted are left out: nobody would read what they got.
pub async fn resolve(state: &AppState, kind: &str, recipients: &[Id]) -> Result<HashMap<Id, i16>> {
    let Some(spec) = spec(state, kind) else {
        return Err(anyhow::anyhow!("notification kind `{kind}` isn't registered").into());
    };
    let defaults = state.ext::<AdminDefaults>();
    let services = state.ext::<crate::push::Pusher>().service_names();
    let rows = read_recipients(state.db().ro(), kind, recipients, &services).await?;
    Ok(rows
        .into_iter()
        .map(|(id, recipient)| {
            let bits = spec
                .channels()
                .filter(|c| {
                    let Some((enabled, allowed)) = defaults.base(spec, *c) else {
                        return false;
                    };
                    allowed
                        && recipient.chosen[index(*c)].unwrap_or(enabled)
                        && reachable(*c, &recipient)
                })
                .fold(0, |bits, c| bits | c.bit());
            (id, bits)
        })
        .collect())
}

async fn read_recipients<'e>(
    db: impl sqlx::PgExecutor<'e>,
    kind: &str,
    recipients: &[Id],
    services: &[String],
) -> Result<Vec<(Id, Recipient)>> {
    let ids: Vec<i64> = recipients.iter().map(|id| id.get()).collect();
    let rows = sqlx::query!(
        r#"SELECT p.id AS "id: Id",
                  (a.email_notifications AND a.email_verified_at IS NOT NULL AND a.status = 'active') AS "email_ok!",
                  (a.status = 'active' AND EXISTS (
                      SELECT 1 FROM push_devices d JOIN sessions s ON s.id = d.session_id
                      WHERE d.account_id = a.id AND d.provider = ANY($3)
                        AND s.revoked_at IS NULL AND s.expires_at > now())) AS "push_ok!",
                  i.enabled AS "in_app?", e.enabled AS "email?", u.enabled AS "push?"
           FROM profiles p
           JOIN accounts a ON a.id = p.account_id
           LEFT JOIN notification_prefs i ON i.profile_id = p.id AND i.kind = $2 AND i.channel = 'in_app'
           LEFT JOIN notification_prefs e ON e.profile_id = p.id AND e.kind = $2 AND e.channel = 'email'
           LEFT JOIN notification_prefs u ON u.profile_id = p.id AND u.kind = $2 AND u.channel = 'push'
           WHERE p.id = ANY($1) AND p.status NOT IN ('deleted', 'left') AND a.status <> 'deleted'"#,
        &ids,
        kind,
        services,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            (
                r.id,
                Recipient {
                    email_ok: r.email_ok,
                    push_ok: r.push_ok,
                    chosen: [r.in_app, r.email, r.push],
                },
            )
        })
        .collect())
}

/// A kind of notification as one profile gets it.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationSetting {
    /// For example `social.comment`. Its label is the catalog's
    /// `<module>.notification.<name>.label` (`social.notification.comment.label`).
    pub kind: String,
    /// Which of UNA's groups it's shown in; each group's label is the
    /// catalog's `notify.group.<group>`.
    pub group: NotificationGroup,
    /// The channels it may go out on that the site allows, in order.
    pub channels: Vec<ChannelSetting>,
}

/// One channel of a kind of notification, for one profile.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChannelSetting {
    pub channel: Channel,
    /// On for this profile: its own choice, or the site's default.
    pub enabled: bool,
    /// The site's default, which `enabled` follows until the profile chooses.
    pub site_default: bool,
    /// Whether `enabled` is the profile's own choice.
    pub chosen: bool,
    /// Whether what the channel needs besides the choice is there, so that
    /// it goes out when `enabled`. Email needs the account's notification
    /// emails on (`email_notifications` on `/me`), a confirmed address and
    /// an active account; push needs a device of the account's that takes
    /// it (`POST /me/push-devices`).
    pub reachable: bool,
    /// Whether notifications go out on it now: `enabled` and `reachable`.
    pub delivered: bool,
}

/// The rows of the settings page for `profile`: every kind in group order,
/// each with the channels the site allows; a kind with none, or that this
/// site doesn't send, is left out.
async fn settings_of(state: &AppState, profile: Id) -> Result<Vec<NotificationSetting>> {
    let defaults = state.ext::<AdminDefaults>();
    // One query for every kind: the account and the profile's choices.
    let services = state.ext::<crate::push::Pusher>().service_names();
    let account = sqlx::query!(
        r#"SELECT (a.email_notifications AND a.email_verified_at IS NOT NULL AND a.status = 'active') AS "email_ok!",
                  (a.status = 'active' AND EXISTS (
                      SELECT 1 FROM push_devices d JOIN sessions s ON s.id = d.session_id
                      WHERE d.account_id = a.id AND d.provider = ANY($2)
                        AND s.revoked_at IS NULL AND s.expires_at > now())) AS "push_ok!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1"#,
        profile.get(),
        &services,
    )
    .fetch_optional(state.db().ro())
    .await?
    .ok_or(Error::not_found("profile"))?;
    let chosen: HashMap<(String, String), bool> = sqlx::query!(
        "SELECT kind, channel, enabled FROM notification_prefs WHERE profile_id = $1",
        profile.get(),
    )
    .fetch_all(state.db().ro())
    .await?
    .into_iter()
    .map(|r| ((r.kind, r.channel), r.enabled))
    .collect();
    let mut out = Vec::new();
    for spec in listed(state) {
        let mut recipient = Recipient {
            email_ok: account.email_ok,
            push_ok: account.push_ok,
            chosen: [None; 3],
        };
        for c in Channel::ALL {
            recipient.chosen[index(c)] = chosen
                .get(&(spec.kind.to_owned(), c.as_str().to_owned()))
                .copied();
        }
        let channels: Vec<ChannelSetting> = spec
            .channels()
            .filter_map(|c| {
                let (site_default, allowed) = defaults.base(spec, c)?;
                if !allowed {
                    return None;
                }
                let own = recipient.chosen[index(c)];
                let enabled = own.unwrap_or(site_default);
                let reachable = reachable(c, &recipient);
                Some(ChannelSetting {
                    channel: c,
                    enabled,
                    site_default,
                    chosen: own.is_some(),
                    reachable,
                    delivered: enabled && reachable,
                })
            })
            .collect();
        if !channels.is_empty() {
            out.push(NotificationSetting {
                kind: spec.kind.to_owned(),
                group: spec.group,
                channels,
            });
        }
    }
    Ok(out)
}

/// How the acting profile gets each kind of notification: in the app, by
/// email and by push. A short list: one row per kind the site declares.
#[utoipa::path(get, path = "/me/notification-settings", tag = "notifications", operation_id = "getNotificationSettings", responses((status = 200, body = Vec<NotificationSetting>)))]
pub(crate) async fn get_settings(
    State(state): State<AppState>,
    viewer: Viewer,
) -> ApiResult<Json<Vec<NotificationSetting>>> {
    let profile = viewer.require_profile()?;
    Ok(Json(settings_of(&state, profile).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NotificationSettingsUpdate {
    /// At most 200.
    pub changes: Vec<NotificationSettingChange>,
}

impl Validate for NotificationSettingsUpdate {
    type Checked = Self;

    fn validate(self) -> std::result::Result<Self, Vec<FieldError>> {
        check_changes(&self.changes)?;
        Ok(self)
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct NotificationSettingChange {
    pub kind: String,
    pub channel: Channel,
    /// On or off for this profile; `null` goes back to the site's default.
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Turns kinds of notification on or off for the acting profile, channel
/// by channel; answers the settings as they are now. A channel the kind
/// doesn't offer, or the site switched off, can't be chosen.
#[utoipa::path(put, path = "/me/notification-settings", tag = "notifications", operation_id = "updateNotificationSettings", request_body = NotificationSettingsUpdate, responses((status = 200, body = Vec<NotificationSetting>)))]
pub(crate) async fn update_settings(
    State(state): State<AppState>,
    Ext(defaults): Ext<AdminDefaults>,
    viewer: Viewer,
    Valid(update): Valid<NotificationSettingsUpdate>,
) -> ApiResult<Json<Vec<NotificationSetting>>> {
    let profile = viewer.require_profile()?;
    for (i, change) in update.changes.iter().enumerate() {
        let Some(spec) = spec(&state, &change.kind) else {
            return Err(Error::invalid(
                format!("changes[{i}].kind"),
                "unknown_kind",
                "no such kind of notification",
            )
            .into());
        };
        if !matches!(defaults.base(spec, change.channel), Some((_, true))) {
            return Err(Error::invalid(
                format!("changes[{i}].channel"),
                "not_offered",
                "this kind doesn't go out on this channel",
            )
            .into());
        }
    }
    // The last change of each kind and channel wins; then one statement
    // for what's chosen and one for what goes back to the default.
    let last: BTreeMap<(&str, &str), Option<bool>> = update
        .changes
        .iter()
        .map(|c| ((c.kind.as_str(), c.channel.as_str()), c.enabled))
        .collect();
    let mut set = (Vec::new(), Vec::new(), Vec::new());
    let mut cleared = (Vec::new(), Vec::new());
    for ((kind, channel), enabled) in last {
        match enabled {
            Some(enabled) => {
                set.0.push(kind.to_owned());
                set.1.push(channel.to_owned());
                set.2.push(enabled);
            }
            None => {
                cleared.0.push(kind.to_owned());
                cleared.1.push(channel.to_owned());
            }
        }
    }
    let mut tx = state.db().rw().begin().await?;
    if !set.0.is_empty() {
        sqlx::query!(
            "INSERT INTO notification_prefs (profile_id, kind, channel, enabled)
             SELECT $1, kind, channel, enabled FROM unnest($2::text[], $3::text[], $4::bool[]) AS c (kind, channel, enabled)
             ON CONFLICT (profile_id, kind, channel) DO UPDATE SET enabled = EXCLUDED.enabled",
            profile.get(),
            &set.0,
            &set.1,
            &set.2,
        )
        .execute(&mut *tx)
        .await?;
    }
    if !cleared.0.is_empty() {
        sqlx::query!(
            "DELETE FROM notification_prefs
             WHERE profile_id = $1
               AND (kind, channel) IN (SELECT * FROM unnest($2::text[], $3::text[]))",
            profile.get(),
            &cleared.0,
            &cleared.1,
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(settings_of(&state, profile).await?))
}
