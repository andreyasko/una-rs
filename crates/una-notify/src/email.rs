//! Notifications by email.
//!
//! A notification that goes out by email ([`crate::prefs`]) queues a job
//! for its recipient in the transaction that writes it, held for
//! `email_hold_seconds`; the recipient's job is queued once, so whatever
//! else comes during the hold waits with it. When the hold is over the job
//! sends one email: the notification, or "N new" with the newest ten.
//!
//! - What the recipient read during the hold (in the app, which marks it
//!   read) isn't sent, as UNA's queue was emptied by reading.
//! - The recipient's choices are read again when it's sent: a row's
//!   channels only ever gain bits (it coalesces), and a profile may have
//!   switched a kind, or all notification emails, off while it waited, or
//!   blocked the actor.
//! - Each row says how far it has gone out (`emailed_actors`, its `actors`
//!   when it was last emailed), set in the transaction that queues the
//!   email: a row is due until then, and again when more actors coalesce
//!   into it, in whatever order their events come. The email's key is made
//!   from the rows and their `actors`, so a job that runs twice sends it
//!   once. A row that isn't shown in the app is closed when it's emailed
//!   (as reading closes one that is), so the next event starts a new one
//!   rather than sending the running total again.
//! - A notification written while its recipient's job runs, which that run
//!   may not have read, queues another job to run after it ([`hold`]).

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use una_core::{FieldError, Id};
use una_identity::Profile;
use una_kernel::{AppState, Channel, Enqueue, Job, SettingsGroup};
use una_mail::{EmailClass, EmailItem, SendEmail};

/// Notifications one email names at most; "N new" counts the rest.
const SHOWN: usize = 10;
/// Due notifications read per run, newest first; the ones beyond them are
/// marked as gone out with them and passed over.
const READ_AT_MOST: i64 = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct NotifySettings {
    /// Seconds a notification waits before it goes out by email, gathering
    /// the ones that come after it into the same email; one read in the
    /// meantime isn't sent. 0 to 3600.
    pub email_hold_seconds: u32,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            email_hold_seconds: 120,
        }
    }
}

impl SettingsGroup for NotifySettings {
    const KEY: &'static str = "notify";

    fn validate(&self) -> Result<(), Vec<FieldError>> {
        if self.email_hold_seconds > 3_600 {
            return Err(vec![FieldError::new(
                "email_hold_seconds",
                "out_of_range",
                "Must be 0 to 3600.",
            )]);
        }
        Ok(())
    }
}

/// Holds `profile`'s next notification email, unless one is held already.
/// On `conn`, the transaction that writes the notification.
///
/// A job already queued under the key is locked until this commits, so it
/// can't start before it and will read the notification. One that is
/// running may have read already: then another job is queued to run after
/// it, under a key of its own.
pub(crate) async fn hold(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    profile: Id,
) -> una_core::Result<()> {
    let hold = state.settings().get::<NotifySettings>().email_hold_seconds;
    let run_at = Utc::now() + Duration::seconds(i64::from(hold));
    let base = format!("{}:{profile}", SendEmails::KIND);
    let mut key = base.clone();
    // Each turn follows a running job to the one after it; there are as
    // many as runs overlap, which is one or two.
    for _ in 0..FOLLOW_AT_MOST {
        let queued = Enqueue::new(&SendEmails { profile })?
            .run_at(run_at)
            .unique_key(key.clone())
            .send(conn, state.ids())
            .await?;
        if queued.is_some() {
            return Ok(());
        }
        let taken = sqlx::query!(
            r#"SELECT id AS "id: Id", status = 'running' AS "running!" FROM jobs
               WHERE unique_key = $1 AND status <> 'dead' FOR UPDATE"#,
            key,
        )
        .fetch_optional(&mut *conn)
        .await?;
        match taken {
            // Done since: queue it again.
            None => {}
            Some(job) if !job.running => return Ok(()),
            Some(job) => key = format!("{base}:after:{}", job.id),
        }
    }
    Err(anyhow::anyhow!("no email job for profile {profile} could be held").into())
}

/// Running jobs [`hold`] follows before it gives up.
const FOLLOW_AT_MOST: usize = 8;

/// Sends a profile's notifications that waited out the hold.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct SendEmails {
    pub(crate) profile: Id,
}

impl Job for SendEmails {
    const KIND: &'static str = "notify.email";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        send(&state, self.profile).await
    }
}

/// A notification as email and push word it.
pub(crate) struct Row {
    pub(crate) kind: String,
    pub(crate) actor_id: Option<Id>,
    pub(crate) actors: i32,
    pub(crate) object_id: Option<Id>,
    pub(crate) data: Value,
}

/// The email's key, from the rows it is of and how far each had come
/// (`actors`): 63 bits of a digest, which a generated id (the key of other
/// emails) matches by chance only.
fn key(profile: Id, rows: &[(Id, i32)]) -> Id {
    let mut rows = rows.to_vec();
    rows.sort_unstable();
    let mut hasher = Sha256::new();
    hasher.update(b"notify.email");
    hasher.update(profile.get().to_be_bytes());
    for (id, actors) in rows {
        hasher.update(id.get().to_be_bytes());
        hasher.update(actors.to_be_bytes());
    }
    let digest = hasher.finalize();
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    Id::from_raw(i64::from_be_bytes(bytes) & i64::MAX)
}

fn excerpt(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        return text;
    }
    let mut cut: String = text.chars().take(chars).collect();
    if let Some(at) = cut.rfind(' ') {
        cut.truncate(at);
    }
    format!("{cut}…")
}

fn profile_kind(profile: &Profile) -> String {
    serde_json::to_value(profile.kind)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Sends what `profile` has waiting, if anything.
async fn send(state: &AppState, profile: Id) -> anyhow::Result<()> {
    let db = state.db().rw();
    let Some(recipient) = sqlx::query!(
        r#"SELECT a.id AS "account: Id", a.email::text AS "email!", a.locale,
                  (a.email_notifications AND a.email_verified_at IS NOT NULL AND a.status = 'active'
                   AND p.status = 'active') AS "reachable!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1"#,
        profile.get(),
    )
    .fetch_optional(db)
    .await?
    else {
        return Ok(());
    };
    let mut tx = db.begin().await?;
    // Every due row is marked as gone out, the newest read: what isn't
    // wanted now, or is beyond them, is passed over. A run alongside waits
    // on the rows and then finds them no longer due. One not shown in the
    // app is closed.
    let rows = sqlx::query!(
        r#"WITH marked AS (
               UPDATE notifications
               SET emailed_actors = actors,
                   read_at = CASE WHEN channels & 1 = 0 THEN now() ELSE read_at END
               WHERE recipient_id = $1 AND read_at IS NULL AND channels & 2 <> 0
                 AND (emailed_actors IS NULL OR actors > emailed_actors)
               RETURNING id, kind, actor_id, actors, object_id, data, last_event)
           SELECT id AS "id!: Id", kind AS "kind!", actor_id AS "actor_id: Id", actors AS "actors!",
                  object_id AS "object_id: Id", data AS "data!"
           FROM marked ORDER BY last_event DESC, id DESC LIMIT $2"#,
        profile.get(),
        READ_AT_MOST,
    )
    .fetch_all(&mut *tx)
    .await?;
    if rows.is_empty() {
        tx.commit().await?;
        return Ok(());
    }
    let email_key = key(
        profile,
        &rows.iter().map(|r| (r.id, r.actors)).collect::<Vec<_>>(),
    );
    let rows: Vec<Row> = rows
        .into_iter()
        .map(|r| Row {
            kind: r.kind,
            actor_id: r.actor_id,
            actors: r.actors,
            object_id: r.object_id,
            data: r.data,
        })
        .collect();
    let kept = if recipient.reachable {
        still_wanted(state, profile, rows, Channel::Email).await?
    } else {
        Vec::new()
    };
    if !kept.is_empty() {
        let email = compose(
            state,
            &kept,
            recipient.email,
            recipient.locale,
            recipient.account,
        )
        .await?;
        email.queue_once(&mut tx, state.ids(), email_key).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The rows the profile still wants on `channel` now: kinds it gets there,
/// about what it may still see, from actors it hasn't blocked (nor been
/// blocked by) since.
pub(crate) async fn still_wanted(
    state: &AppState,
    profile: Id,
    rows: Vec<Row>,
    channel: Channel,
) -> anyhow::Result<Vec<Row>> {
    let kinds: HashSet<&str> = rows.iter().map(|r| r.kind.as_str()).collect();
    let mut wanted: HashSet<String> = HashSet::new();
    for kind in kinds {
        if crate::prefs::spec(state, kind).is_none() {
            continue;
        }
        let bits = crate::prefs::resolve(state, kind, &[profile]).await?;
        if bits.get(&profile).is_some_and(|b| b & channel.bit() != 0) {
            wanted.insert(kind.to_owned());
        }
    }
    let actors: Vec<Id> = rows.iter().filter_map(|r| r.actor_id).collect();
    let blocked: HashSet<Id> = if actors.is_empty() {
        HashSet::new()
    } else {
        let mut conn = state.db().rw().acquire().await?;
        una_graph::blocked_among(&mut conn, profile, &actors)
            .await?
            .into_iter()
            .collect()
    };
    let objects: Vec<Id> = rows.iter().filter_map(|r| r.object_id).collect();
    let visible: HashSet<Id> = if objects.is_empty() {
        HashSet::new()
    } else {
        let Some(ctx) = crate::recipient_ctx(state, profile).await? else {
            return Ok(Vec::new());
        };
        una_content::visible_ids(state.db(), &ctx, &objects)
            .await?
            .into_iter()
            .collect()
    };
    Ok(rows
        .into_iter()
        .filter(|r| wanted.contains(&r.kind))
        .filter(|r| r.actor_id.is_none_or(|a| !blocked.contains(&a)))
        .filter(|r| r.object_id.is_none_or(|o| visible.contains(&o)))
        .collect())
}

/// What a notification's wording says: the arguments of its catalog
/// strings (`actor`, `others`, `count`, `title` and `link`; the caller
/// adds `site`), and the path of the page it leads to.
pub(crate) struct Described {
    pub(crate) args: BTreeMap<String, String>,
    /// Under the app's address: `/posts/1`, a profile's page, or
    /// `/notifications`.
    pub(crate) path: String,
}

/// The wording of each of `rows`, in `locale`: what each names (actors,
/// profiles it's about, items) read once for them all.
pub(crate) async fn describe(
    state: &AppState,
    rows: &[Row],
    locale: &str,
) -> anyhow::Result<Vec<Described>> {
    let app_url = state.config().http.app_url().to_owned();
    let paths = state.ext::<una_social::kind::Paths>();
    let i18n = state.i18n();

    let about = |row: &Row| -> Option<Id> {
        let field = crate::prefs::spec(state, &row.kind)?.profile_field()?;
        row.data
            .get(field)?
            .as_str()?
            .parse::<i64>()
            .ok()
            .map(Id::from_raw)
    };
    let mut profile_ids: Vec<Id> = rows.iter().filter_map(|r| r.actor_id).collect();
    profile_ids.extend(rows.iter().filter_map(about));
    let profiles: HashMap<Id, Profile> = una_identity::load_profiles_by_ids(state, &profile_ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let objects: Vec<Id> = rows.iter().filter_map(|r| r.object_id).collect();
    let items: Vec<(Id, String)> = if objects.is_empty() {
        Vec::new()
    } else {
        let mut conn = state.db().rw().acquire().await?;
        una_content::load_all(&mut conn, &objects)
            .await?
            .into_iter()
            .map(|meta| (meta.id, meta.kind))
            .collect()
    };
    let kinds: HashMap<Id, String> = items.iter().cloned().collect();
    let cards = state
        .ext::<una_content::Cards>()
        .load(state, &items)
        .await?;

    let untitled = i18n.translate(locale, "notify.email.untitled", &[]);
    Ok(rows
        .iter()
        .map(|row| {
            let actor = row.actor_id.and_then(|a| profiles.get(&a));
            let mut title = String::new();
            let mut path = None;
            if let Some(object) = row.object_id {
                if let Some(card) = cards.get(&object) {
                    title = card
                        .title
                        .clone()
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| excerpt(&card.text, 60));
                }
                path = kinds.get(&object).and_then(|k| paths.item(k, object));
            } else if let Some(profile) = about(row).and_then(|p| profiles.get(&p)) {
                title = profile.display_name.clone();
                path = Some(paths.profile(&profile_kind(profile), profile.id));
            }
            if path.is_none()
                && let Some(actor) = actor
            {
                path = Some(paths.profile(&profile_kind(actor), actor.id));
            }
            if title.trim().is_empty() {
                title = untitled.clone();
            }
            let path = path.unwrap_or_else(|| "/notifications".into());
            let actors = row.actors.max(1);
            let name = actor.map(|a| a.display_name.clone()).unwrap_or_default();
            // "Ana and 2 others", for a notification that gathered several.
            let others = (actors - 1).to_string();
            let named = match actors {
                1 => name,
                2 => i18n.translate(locale, "notify.email.actor_and_one", &[("actor", &name)]),
                _ => i18n.translate(
                    locale,
                    "notify.email.actor_and_others",
                    &[("actor", &name), ("others", &others)],
                ),
            };
            let args = BTreeMap::from([
                ("actor".to_owned(), named),
                ("others".to_owned(), others),
                ("count".to_owned(), actors.to_string()),
                ("title".to_owned(), title),
                ("link".to_owned(), format!("{app_url}{path}")),
            ]);
            Described { args, path }
        })
        .collect())
}

/// One email for `rows`, newest first.
async fn compose(
    state: &AppState,
    rows: &[Row],
    to: String,
    locale: String,
    account: Id,
) -> anyhow::Result<SendEmail> {
    let shown = &rows[..rows.len().min(SHOWN)];
    let app_url = state.config().http.app_url().to_owned();
    let described = describe(state, shown, &locale).await?;

    let mut email = SendEmail {
        to,
        locale: locale.clone(),
        class: EmailClass::Notification,
        account: Some(account),
        ..SendEmail::default()
    };
    match (rows, described.as_slice()) {
        ([row], [described]) => {
            let spec = crate::prefs::spec(state, &row.kind).ok_or_else(|| {
                anyhow::anyhow!("notification kind `{}` isn't registered", row.kind)
            })?;
            email.template = spec.string_key("email");
            email.args = described.args.clone();
            email.action = Some("notify.email.action".into());
        }
        _ => {
            email.template = "notify.email.digest".into();
            email.args = BTreeMap::from([
                ("count".to_owned(), rows.len().to_string()),
                ("link".to_owned(), format!("{app_url}/notifications")),
            ]);
            email.action = Some("notify.email.digest.action".into());
            for (row, described) in shown.iter().zip(described) {
                let Some(spec) = crate::prefs::spec(state, &row.kind) else {
                    continue;
                };
                let link = described.args.get("link").cloned();
                email.items.push(EmailItem {
                    template: spec.string_key("email.subject"),
                    args: described.args,
                    link,
                });
            }
            if rows.len() > SHOWN {
                email.items.push(EmailItem {
                    template: "notify.email.digest.more".into(),
                    args: BTreeMap::from([("more".to_owned(), (rows.len() - SHOWN).to_string())]),
                    link: None,
                });
            }
        }
    }
    Ok(email)
}

/// Notifications waiting out their hold, for the gauge: those due of each
/// profile with a job queued, once however many it has.
pub(crate) async fn gauges(state: AppState) -> anyhow::Result<()> {
    let waiting = sqlx::query_scalar!(
        r#"SELECT count(*) AS "waiting!" FROM (
               SELECT 1 FROM (SELECT DISTINCT (payload->>'profile')::bigint AS profile_id FROM jobs
                              WHERE kind = 'notify.email' AND status = 'queued') j
               JOIN notifications n ON n.recipient_id = j.profile_id
               WHERE n.read_at IS NULL AND n.channels & 2 <> 0
                 AND (n.emailed_actors IS NULL OR n.actors > n.emailed_actors)
               LIMIT $1) w"#,
        una_kernel::telemetry::COUNT_CAP,
    )
    .fetch_one(state.db().rw())
    .await?;
    metrics::gauge!("una_notify_email_waiting").set(waiting as f64);
    Ok(())
}
