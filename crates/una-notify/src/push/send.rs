//! Push delivery: a job per notification and device, without a hold. The
//! transaction that writes the notification queues one job for it
//! ([`FanOut`]), which queues those.
//!
//! - The job is keyed on the notification, its latest event, the device and
//!   the attempt, and each key is recorded once it's done with
//!   (`push_deliveries`), so a job that runs twice sends once, and an older
//!   event coalescing into the notification later doesn't send it again.
//! - When it runs, it checks again what the email does: the device's session
//!   is live, the account and profile are active, the profile still wants
//!   the kind by push, hasn't blocked the actor (nor been blocked), and may
//!   still see what it's about; and that the notification wasn't read in the
//!   app meanwhile or overtaken by a newer event, which has its own job.
//! - Its title and body are the kind's `push.title` and `push.body`, in the
//!   device's language, else the account's. The collapse id is the
//!   notification's id, so one that gathers more actors replaces itself on
//!   the device; the badge is the unread count of all the account's
//!   profiles.
//! - A device is sent `push.per_minute` pushes a minute at most; more are
//!   dropped. A provider that asks to be tried later is, by another job, up
//!   to [`RETRIES`] times. A token the provider no longer knows removes the
//!   device, and so do [`DROP_AFTER`] refusals of it in a row; a refusal
//!   that is about us (credentials, configuration) or the provider failing
//!   is an error, which the job framework tries again, and the device isn't
//!   blamed.

use std::collections::BTreeMap;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use una_core::Id;
use una_kernel::{AppState, Channel, Enqueue, Job, PushService};

use super::{Device, Outcome, PushMessage, Pusher};
use crate::email::{Row, describe, still_wanted};

/// Times a push is tried again when its provider asks.
pub(crate) const RETRIES: u32 = 5;
/// Refusals in a row that remove a device.
pub(crate) const DROP_AFTER: i32 = 3;

/// Queues the pushes of notification `id` as of event `last_event`: one
/// job, which queues one for each device of the recipient's account
/// ([`FanOut`]). On `conn`, the transaction that writes the notification,
/// which so does one write however many devices there are.
pub(crate) async fn queue(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Id,
    last_event: Id,
) -> una_core::Result<()> {
    let job = FanOut {
        notification: id,
        last_event,
    };
    Enqueue::new(&job)?
        .unique_key(format!("{}:{id}:{last_event}", FanOut::KIND))
        .send(conn, state.ids())
        .await?;
    Ok(())
}

/// Queues a [`SendPush`] for each device of the account a notification
/// went to, as of one of its events. Each is keyed, and each push is
/// recorded once done with, so running this again sends nothing twice.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct FanOut {
    pub(crate) notification: Id,
    pub(crate) last_event: Id,
}

impl Job for FanOut {
    const KIND: &'static str = "notify.push_fan_out";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let services = state.ext::<Pusher>().service_names();
        let mut tx = state.db().rw().begin().await?;
        let devices = sqlx::query_scalar!(
            r#"SELECT d.id AS "id: Id" FROM notifications n
               JOIN profiles p ON p.id = n.recipient_id
               JOIN push_devices d ON d.account_id = p.account_id
               JOIN sessions s ON s.id = d.session_id
               WHERE n.id = $1 AND d.provider = ANY($2)
                 AND s.revoked_at IS NULL AND s.expires_at > now()"#,
            self.notification.get(),
            &services,
        )
        .fetch_all(&mut *tx)
        .await?;
        for device in devices {
            let job = SendPush {
                notification: self.notification,
                last_event: self.last_event,
                device,
                attempt: 0,
            };
            Enqueue::new(&job)?
                .unique_key(job.key_name())
                .send(&mut tx, state.ids())
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Sends one notification to one device.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct SendPush {
    pub(crate) notification: Id,
    pub(crate) last_event: Id,
    pub(crate) device: Id,
    /// 0, then one more each time the provider asks to be tried later.
    #[serde(default)]
    pub(crate) attempt: u32,
}

impl Job for SendPush {
    const KIND: &'static str = "notify.push";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        self.send(&state).await
    }
}

/// How a push ended, for the metric.
fn label(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Delivered => "delivered",
        Outcome::InvalidToken => "invalid_token",
        Outcome::Retry(_) => "retry",
        Outcome::Failed => "failed",
        Outcome::Dropped => "dropped",
    }
}

fn count(provider: PushService, outcome: &'static str) {
    metrics::counter!("una_push_sent_total", "provider" => provider.as_str(), "outcome" => outcome)
        .increment(1);
}

impl SendPush {
    fn key_name(&self) -> String {
        format!(
            "{}:{}:{}:{}:{}",
            Self::KIND,
            self.notification,
            self.last_event,
            self.device,
            self.attempt
        )
    }

    /// The key it's recorded under once done with: 63 bits of a digest,
    /// which a generated id matches by chance only.
    fn key(&self) -> Id {
        let mut hasher = Sha256::new();
        hasher.update(self.key_name().as_bytes());
        let digest = hasher.finalize();
        let mut bytes = [0_u8; 8];
        bytes.copy_from_slice(&digest[..8]);
        Id::from_raw(i64::from_be_bytes(bytes) & i64::MAX)
    }

    async fn done(&self, state: &AppState) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO push_deliveries (key) VALUES ($1) ON CONFLICT DO NOTHING",
            self.key().get()
        )
        .execute(state.db().rw())
        .await?;
        Ok(())
    }

    async fn send(self, state: &AppState) -> anyhow::Result<()> {
        let db = state.db().rw();
        let sent = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM push_deliveries WHERE key = $1) AS "sent!""#,
            self.key().get()
        )
        .fetch_one(db)
        .await?;
        if sent {
            return Ok(());
        }
        // The device, while its session is live, with the notification it's
        // for if that went to a profile of its account, both active.
        let Some(target) = sqlx::query!(
            r#"SELECT d.provider, d.token, d.app, COALESCE(d.locale, a.locale) AS "locale!",
                      n.recipient_id AS "recipient: Id", n.kind, n.actor_id AS "actor_id: Id",
                      n.actors, n.object_id AS "object_id: Id", n.data,
                      n.last_event AS "last_event: Id",
                      (n.read_at IS NOT NULL AND n.channels & 1 <> 0) AS "read!",
                      (a.status = 'active' AND p.status = 'active') AS "active!"
               FROM push_devices d
               JOIN sessions s ON s.id = d.session_id
               JOIN accounts a ON a.id = d.account_id
               JOIN notifications n ON n.id = $2
               JOIN profiles p ON p.id = n.recipient_id AND p.account_id = d.account_id
               WHERE d.id = $1 AND s.revoked_at IS NULL AND s.expires_at > now()"#,
            self.device.get(),
            self.notification.get(),
        )
        .fetch_optional(db)
        .await?
        else {
            return Ok(());
        };
        let Some(provider) = PushService::parse(&target.provider) else {
            return Ok(());
        };
        // Read in the app since, or overtaken by a newer event (whose job
        // sends it as it is now).
        if !target.active || target.read || target.last_event > self.last_event {
            return self.done(state).await;
        }
        let recipient = target.recipient;
        let row = Row {
            kind: target.kind,
            actor_id: target.actor_id,
            actors: target.actors,
            object_id: target.object_id,
            data: target.data,
        };
        let Some(row) = still_wanted(state, recipient, vec![row], Channel::Push)
            .await?
            .pop()
        else {
            return self.done(state).await;
        };
        let pusher = state.ext::<Pusher>();
        let capped = una_kernel::rate::hit(
            state.db(),
            &format!("{}:device:{}", Self::KIND, self.device),
            pusher.per_minute(),
            Duration::from_secs(60),
        )
        .await;
        if let Err(una_core::Error::RateLimited { .. }) = capped {
            count(provider, "capped");
            return self.done(state).await;
        }
        capped?;

        let message = self.word(state, recipient, &row, &target.locale).await?;
        let device = Device {
            provider,
            token: target.token,
            app: target.app,
            locale: target.locale.clone(),
        };
        let outcome = match pusher.send(&device, &message).await {
            Ok(outcome) => outcome,
            Err(e) => {
                count(provider, "error");
                return Err(e);
            }
        };
        count(provider, label(outcome));
        match outcome {
            Outcome::Delivered => {
                sqlx::query!(
                    "UPDATE push_devices SET failures = 0, last_used_at = now() WHERE id = $1",
                    self.device.get()
                )
                .execute(db)
                .await?;
            }
            Outcome::InvalidToken => {
                sqlx::query!("DELETE FROM push_devices WHERE id = $1", self.device.get())
                    .execute(db)
                    .await?;
            }
            Outcome::Retry(after) => {
                if self.attempt < RETRIES {
                    let next = Self {
                        attempt: self.attempt + 1,
                        ..self
                    };
                    // At least what the provider asked, growing with each try.
                    let backoff = Duration::from_secs(30 << self.attempt.min(6));
                    let wait = chrono::Duration::from_std(after.max(backoff))?;
                    let mut conn = db.acquire().await?;
                    Enqueue::new(&next)?
                        .run_at(Utc::now() + wait)
                        .unique_key(next.key_name())
                        .send(&mut conn, state.ids())
                        .await?;
                }
            }
            Outcome::Dropped => {}
            Outcome::Failed => {
                // The last refusal of enough in a row removes it; one before
                // that counts.
                let dropped = sqlx::query!(
                    "DELETE FROM push_devices WHERE id = $1 AND failures + 1 >= $2",
                    self.device.get(),
                    DROP_AFTER,
                )
                .execute(db)
                .await?;
                if dropped.rows_affected() == 0 {
                    sqlx::query!(
                        "UPDATE push_devices SET failures = failures + 1 WHERE id = $1",
                        self.device.get(),
                    )
                    .execute(db)
                    .await?;
                }
            }
        }
        // Recorded after sending: a crash in between can send it twice,
        // which beats losing it.
        self.done(state).await
    }

    /// The push for `row`, in `locale`.
    async fn word(
        &self,
        state: &AppState,
        recipient: Id,
        row: &Row,
        locale: &str,
    ) -> anyhow::Result<PushMessage> {
        let spec = crate::prefs::spec(state, &row.kind)
            .ok_or_else(|| anyhow::anyhow!("notification kind `{}` isn't registered", row.kind))?;
        let described = describe(state, std::slice::from_ref(row), locale)
            .await?
            .pop()
            .ok_or_else(|| anyhow::anyhow!("nothing described"))?;
        let site = state.ext::<una_mail::Branding>().brand(state).await?.name;
        let mut args: Vec<(&str, &str)> = described
            .args
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        args.push(("site", &site));
        let i18n = state.i18n();
        // The app's icon counts every profile of the account.
        let badge = sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM notifications n
               JOIN profiles p ON p.id = n.recipient_id
               WHERE p.account_id = (SELECT account_id FROM profiles WHERE id = $1)
                 AND n.read_at IS NULL AND n.channels & 1 <> 0"#,
            recipient.get(),
        )
        .fetch_one(state.db().rw())
        .await?;
        let mut data = BTreeMap::from([
            ("notification_id".to_owned(), self.notification.to_string()),
            ("kind".to_owned(), row.kind.clone()),
            ("profile_id".to_owned(), recipient.to_string()),
            ("path".to_owned(), described.path),
        ]);
        if let Some(object) = row.object_id {
            data.insert("object_id".to_owned(), object.to_string());
        }
        Ok(PushMessage {
            title: i18n.translate(locale, &spec.string_key("push.title"), &args),
            body: i18n.translate(locale, &spec.string_key("push.body"), &args),
            badge: Some(badge),
            collapse_id: self.notification.to_string(),
            data,
        })
    }
}
