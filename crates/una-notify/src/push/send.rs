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
//!   profiles, and what each describer adds to it (unread conversations).
//! - A standing notification (its kind has a describer,
//!   [`crate::outgoing`]) is pushed by what its describer says when the
//!   fan-out runs: only for something newer than it last pushed
//!   (`pushed_mark`), and not within the kind's quiet time of its last push
//!   (`pushed_at`) unless what that one announced was seen since. When the
//!   kind delays its pushes, the fan-out is one job per notification,
//!   queued by the first event of a burst and run that long after it, so
//!   messages that keep coming don't put it off; each device's job then
//!   words what is there when it runs.
//! - A device is sent `push.per_minute` pushes a minute at most; more are
//!   dropped. A provider that asks to be tried later is, by another job, up
//!   to [`RETRIES`] times. A token the provider no longer knows removes the
//!   device, and so do [`DROP_AFTER`] refusals of it in a row; a refusal
//!   that is about us (credentials, configuration) or the provider failing
//!   is an error, which the job framework tries again, and the device isn't
//!   blamed.

use std::collections::BTreeMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use una_core::Id;
use una_kernel::{AppState, Channel, Enqueue, Job, PushService};

use super::{Device, Outcome, PushMessage, Pusher};
use crate::email::{Row, delete_done, describe, queue_after, still_wanted};
use crate::outgoing::{Describers, Said, Waiting, seen_through};

/// Times a push is tried again when its provider asks.
pub(crate) const RETRIES: u32 = 5;
/// Refusals in a row that remove a device.
pub(crate) const DROP_AFTER: i32 = 3;

/// Queues the pushes of `recipient`'s notification `id` as of event
/// `last_event`: one job, which queues one for each device of the
/// recipient's account ([`FanOut`]). On `conn`, the transaction that writes
/// the notification, which so does one write however many devices there
/// are.
///
/// A kind whose describer delays its pushes
/// ([`crate::outgoing::Timing::push_delay`]) gets one job per recipient and
/// `group_key` rather than per event, that long after the first event that
/// finds none waiting: a burst is pushed once, one that keeps coming
/// doesn't put its push off, and messages read as they come (each ending
/// the notification and the next starting another) queue nothing more.
pub(crate) async fn queue(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    id: Id,
    last_event: Id,
    note: &crate::Note,
) -> una_core::Result<()> {
    let delay = state
        .ext::<Describers>()
        .timing(state, note.kind)
        .push_delay;
    if delay.is_zero() {
        at_once(id, last_event)?.send(conn, state.ids()).await?;
        return Ok(());
    }
    let job = FanOut {
        notification: id,
        last_event: None,
        standing: Some(Standing {
            recipient: note.recipient,
            group_key: note.group_key.clone(),
        }),
    };
    let run_at = state.clock().database_now()
        + chrono::Duration::from_std(delay).map_err(anyhow::Error::from)?;
    let key = format!("{}:{}:{}", FanOut::KIND, note.recipient, note.group_key);
    queue_after(conn, state, &job, &key, run_at).await
}

/// The job that pushes notification `id` as of `last_event` without delay.
/// Every kind without a describer goes out so.
pub(crate) fn at_once(id: Id, last_event: Id) -> una_core::Result<Enqueue> {
    let job = FanOut {
        notification: id,
        last_event: Some(last_event),
        standing: None,
    };
    Ok(Enqueue::new(&job)?.unique_key(format!("{}:{id}:{last_event}", FanOut::KIND)))
}

/// Queues a [`SendPush`] for each device of the account a notification
/// went to, as of one of its events. Each is keyed, and each push is
/// recorded once done with, so running this again sends nothing twice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FanOut {
    pub(crate) notification: Id,
    /// The event it's as of; the notification's latest when it runs, for
    /// the one job a delayed burst has.
    #[serde(default)]
    pub(crate) last_event: Option<Id>,
    /// For that one job: whose standing notification it's for, found when
    /// it runs, whichever row that is by then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) standing: Option<Standing>,
}

/// A recipient's standing notification, by what it's about.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Standing {
    recipient: Id,
    group_key: String,
}

/// The notification a fan-out is for, as it is when it runs.
struct Pushing {
    id: Id,
    kind: String,
    recipient: Id,
    actor_id: Option<Id>,
    actors: i32,
    data: serde_json::Value,
    last_event: Id,
    pushed_mark: Option<i64>,
    /// Seconds since its last push.
    pushed_ago: Option<f64>,
    locale: String,
}

impl Job for FanOut {
    const KIND: &'static str = "notify.push_fan_out";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        for _ in 0..DESCRIBE_AT_MOST {
            if self.fan_out(&state).await? {
                return Ok(());
            }
        }
        anyhow::bail!("the notification kept changing while it was described")
    }
}

/// Times a [`FanOut`] has a notification described anew, before its job is
/// retried.
const DESCRIBE_AT_MOST: usize = 5;

impl FanOut {
    /// `false` when the notification changed while it was described, and
    /// nothing was done. Describing asks another module, which takes
    /// connections of its own, so it is done with none held.
    async fn fan_out(&self, state: &AppState) -> anyhow::Result<bool> {
        let services = state.ext::<Pusher>().service_names();
        let db = state.db().rw();
        let Some(read) = self.locked(&mut *db.acquire().await?).await? else {
            return Ok(true);
        };
        let notification = read.id;
        let devices = sqlx::query!(
            r#"SELECT d.id AS "id: Id", d.provider FROM notifications n
               JOIN profiles p ON p.id = n.recipient_id
               JOIN push_devices d ON d.account_id = p.account_id
               JOIN sessions s ON s.id = d.session_id
               WHERE n.id = $1 AND d.provider = ANY($2)
                 AND s.revoked_at IS NULL AND s.expires_at > now()"#,
            notification.get(),
            &services,
        )
        .fetch_all(db)
        .await?;
        // No device to push to: nothing goes out, so nothing is noted as
        // having gone out.
        if devices.is_empty() {
            return Ok(true);
        }
        let said = standing_says(state, &read).await?;
        let mut tx = db.begin().await?;
        let Some(row) = self.locked(&mut tx).await? else {
            return Ok(true);
        };
        if row.id != read.id || (said.is_some() && row.last_event != read.last_event) {
            return Ok(false);
        }
        let last_event = self.last_event.unwrap_or(row.last_event);
        let providers: Vec<&str> = devices.iter().map(|d| d.provider.as_str()).collect();
        let Some(after) = standing_push(state, &mut tx, &row, said, &providers).await? else {
            tx.commit().await?;
            return Ok(true);
        };
        for device in devices {
            let job = SendPush {
                notification,
                last_event,
                device: device.id,
                attempt: 0,
                after,
            };
            Enqueue::new(&job)?
                .unique_key(job.key_name())
                .send(&mut tx, state.ids())
                .await?;
        }
        tx.commit().await?;
        Ok(true)
    }

    /// The notification it's for, locked, so one fan-out at a time
    /// decides what a standing notification has pushed.
    async fn locked(&self, tx: &mut sqlx::PgConnection) -> anyhow::Result<Option<Pushing>> {
        Ok(match &self.standing {
            None => {
                sqlx::query_as!(
                    Pushing,
                    r#"SELECT n.id AS "id: Id", n.kind, n.recipient_id AS "recipient: Id",
                              n.actor_id AS "actor_id: Id", n.actors, n.data,
                              n.last_event AS "last_event: Id", n.pushed_mark,
                              extract(epoch FROM now() - n.pushed_at)::float8 AS "pushed_ago",
                              a.locale
                       FROM notifications n
                       JOIN profiles p ON p.id = n.recipient_id
                       JOIN accounts a ON a.id = p.account_id
                       WHERE n.id = $1 FOR UPDATE OF n"#,
                    self.notification.get(),
                )
                .fetch_optional(&mut *tx)
                .await?
            }
            Some(standing) => {
                sqlx::query_as!(
                    Pushing,
                    r#"SELECT n.id AS "id: Id", n.kind, n.recipient_id AS "recipient: Id",
                              n.actor_id AS "actor_id: Id", n.actors, n.data,
                              n.last_event AS "last_event: Id", n.pushed_mark,
                              extract(epoch FROM now() - n.pushed_at)::float8 AS "pushed_ago",
                              a.locale
                       FROM notifications n
                       JOIN profiles p ON p.id = n.recipient_id
                       JOIN accounts a ON a.id = p.account_id
                       WHERE n.recipient_id = $1 AND n.group_key = $2
                         AND n.read_at IS NULL AND n.channels & 1 = 0
                       FOR UPDATE OF n"#,
                    standing.recipient.get(),
                    standing.group_key,
                )
                .fetch_optional(&mut *tx)
                .await?
            }
        })
    }
}

/// What a standing notification's describer says of it now; `None` for any
/// other.
async fn standing_says(state: &AppState, row: &Pushing) -> anyhow::Result<Option<Said>> {
    let describers = state.ext::<Describers>();
    let Some(describer) = describers.get(&row.kind) else {
        return Ok(None);
    };
    let waiting = [Waiting {
        actor_id: row.actor_id,
        actors: row.actors,
        data: row.data.clone(),
    }];
    // In the language the site serves the recipient's in.
    let locale = state.wording_locale(&row.locale);
    let said = describer
        .describe(state, row.recipient, &waiting, &locale)
        .await?
        .pop();
    Ok(Some(said.unwrap_or(Said::Done)))
}

/// For a standing notification, by what its describer `said`: whether it
/// is pushed, and the mark it had been pushed through before (`None` when
/// it isn't, after ending it if the describer called it done). Any other
/// notification is pushed.
async fn standing_push(
    state: &AppState,
    tx: &mut sqlx::PgConnection,
    row: &Pushing,
    said: Option<Said>,
    providers: &[&str],
) -> anyhow::Result<Option<Option<i64>>> {
    let mut after = None;
    if let Some(said) = said {
        after = row.pushed_mark;
        match said {
            Said::Send(wording) => {
                // Pushed already: an event that announces nothing new
                // (its message is gone).
                if let (Some(mark), Some(pushed)) = (wording.mark, row.pushed_mark)
                    && mark <= pushed
                {
                    return Ok(None);
                }
                let quiet = state
                    .ext::<Describers>()
                    .timing(state, &row.kind)
                    .push_quiet;
                if let Some(ago) = row.pushed_ago
                    && ago < quiet.as_secs_f64()
                    && !seen_through(wording.seen, row.pushed_mark)
                {
                    for provider in providers {
                        if let Some(provider) = PushService::parse(provider) {
                            count(provider, "quiet");
                        }
                    }
                    return Ok(None);
                }
                sqlx::query!(
                    "UPDATE notifications
                         SET pushed_at = now(), pushed_mark = coalesce($2, pushed_mark) WHERE id = $1",
                    row.id.get(),
                    wording.mark,
                )
                .execute(&mut *tx)
                .await?;
            }
            Said::Wait => return Ok(None),
            Said::Done => {
                delete_done(tx, &[row.id]).await?;
                return Ok(None);
            }
        }
    }
    Ok(Some(after))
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
    /// The mark a standing notification had been pushed through before
    /// this push was queued: if what it was queued for is gone by the time
    /// it's sent, what is left was pushed already and isn't again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) after: Option<i64>,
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
                      n.channels & 1 <> 0 AS "in_app!",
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
        // sends it as it is now). A standing notification is deleted once
        // it's seen, and whichever job runs words what is newest then.
        let standing = state.ext::<Describers>().has(&target.kind);
        if !target.active || target.read || (!standing && target.last_event > self.last_event) {
            return self.done(state).await;
        }
        let recipient = target.recipient;
        // Worded in the language the site serves the device's in (else
        // the account's, read the same way): the tag itself, its base
        // language, or the site's default. Never one switched off.
        let locale = state.wording_locale(&target.locale);
        let row = Row {
            id: self.notification,
            kind: target.kind,
            actor_id: target.actor_id,
            actors: target.actors,
            object_id: target.object_id,
            data: target.data,
            in_app: target.in_app,
            wording: None,
        };
        let Some(row) = self.still_due(state, recipient, row, &locale).await? else {
            return self.done(state).await;
        };
        let pusher = state.ext::<Pusher>();
        if self.capped(state, &pusher, provider).await? {
            return self.done(state).await;
        }

        let message = self.word(state, recipient, &row, &locale).await?;
        // The provider is told the device's own tag, which it files the
        // text under; the text is in the language resolved above.
        let device = Device {
            provider,
            token: target.token,
            app: target.app,
            locale: target.locale,
        };
        let outcome = match pusher.send(&device, &message).await {
            Ok(outcome) => outcome,
            Err(e) => {
                count(provider, "error");
                return Err(e);
            }
        };
        count(provider, label(outcome));
        self.settle(state, outcome).await?;
        // Recorded after sending: a crash in between can send it twice,
        // which beats losing it.
        self.done(state).await
    }

    /// `row`, if the recipient still wants it pushed and it isn't what was
    /// pushed already. Standing rows their describer called done are ended.
    async fn still_due(
        &self,
        state: &AppState,
        recipient: Id,
        row: Row,
        locale: &str,
    ) -> anyhow::Result<Option<Row>> {
        let db = state.db().rw();
        let wanted = still_wanted(state, recipient, vec![row], Channel::Push, locale).await?;
        if !wanted.done.is_empty() {
            let mut conn = db.acquire().await?;
            delete_done(&mut conn, &wanted.done).await?;
        }
        let Some(row) = wanted.rows.into_iter().next() else {
            return Ok(None);
        };
        let mark = row.wording.as_ref().and_then(|wording| wording.mark);
        if let (Some(mark), Some(after)) = (mark, self.after)
            && mark <= after
        {
            return Ok(None);
        }
        Ok(Some(row))
    }

    /// Whether the device has had its pushes this minute, counted when it has.
    async fn capped(
        &self,
        state: &AppState,
        pusher: &Pusher,
        provider: PushService,
    ) -> anyhow::Result<bool> {
        let capped = una_kernel::rate::hit(
            state.db(),
            &format!("{}:device:{}", Self::KIND, self.device),
            pusher.per_minute(),
            Duration::from_mins(1),
        )
        .await;
        if let Err(una_core::Error::RateLimited { .. }) = capped {
            count(provider, "capped");
            return Ok(true);
        }
        capped?;
        Ok(false)
    }

    /// Keeps the device, removes it, or tries again later, as the provider
    /// answered.
    async fn settle(&self, state: &AppState, outcome: Outcome) -> anyhow::Result<()> {
        let db = state.db().rw();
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
                        ..*self
                    };
                    // At least what the provider asked, growing with each try.
                    let backoff = Duration::from_secs(30 << self.attempt.min(6));
                    let wait = chrono::Duration::from_std(after.max(backoff))?;
                    let mut conn = db.acquire().await?;
                    Enqueue::new(&next)?
                        .run_at(state.clock().database_now() + wait)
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
        Ok(())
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
        // And what the list of notifications doesn't count.
        let mut badge = badge;
        for describer in state.ext::<Describers>().all() {
            badge += describer.badge(state, recipient).await?;
        }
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
