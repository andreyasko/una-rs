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
//! - A standing row (its kind has a describer, [`crate::outgoing`]) isn't
//!   closed: it stays until what it's about is seen. It goes out again only
//!   for something newer than it last announced (`emailed_mark`), and no
//!   sooner than the kind's quiet time after its last email (`emailed_at`)
//!   unless that one's news was seen since; a row held back so stays due,
//!   and the job runs again when its quiet time ends. One its describer
//!   calls done is deleted.
//! - The job queues what the email is of, not its wording: the rows' ids.
//!   The email is worded when the mail job sends it ([`Compose`]), on each
//!   try, from what is there then, so nothing a describer says (a private
//!   message's text) is ever kept in a job, and what was deleted or seen
//!   while the mail server was down isn't sent.
//! - A notification written while its recipient's job runs, which that run
//!   may not have read, queues another job to run after it ([`hold`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use una_core::{FieldError, Id};
use una_identity::Profile;
use una_kernel::{AppState, Channel, Enqueue, Job, SettingsGroup};
use una_mail::{ComposeWith, Composed, Composer, EmailClass, EmailItem, SendEmail};

use crate::outgoing::{Describers, Said, Waiting, Wording, excerpt, seen_through};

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
pub(crate) async fn hold(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    profile: Id,
) -> una_core::Result<()> {
    hold_until(conn, state, profile, hold_ends(state)).await
}

/// [`hold`] for each of `profiles`, for what a few statements cost however
/// many they are: most have none held yet.
///
/// Their jobs are come to more than once, so two of these for the same
/// people, each with some queued, could wait for each other's. An advisory
/// lock on each person, in one order and before any job, lets the later go
/// on only when the first is done. [`hold`] needs none: it is after one job.
pub(crate) async fn hold_all(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    profiles: &[Id],
) -> una_core::Result<()> {
    if profiles.is_empty() {
        return Ok(());
    }
    let keys: Vec<String> = profiles.iter().copied().map(held_under).collect();
    sqlx::query!(
        "SELECT count(pg_advisory_xact_lock(k)) FROM (
             SELECT DISTINCT hashtextextended(key, 0) AS k FROM unnest($1::text[]) AS key ORDER BY k
         ) AS locks",
        &keys,
    )
    .fetch_one(&mut *conn)
    .await?;
    let run_at = hold_ends(state);
    let mut jobs = Vec::with_capacity(profiles.len());
    for (&profile, key) in profiles.iter().zip(&keys) {
        let job = Enqueue::new(&SendEmails { profile })?;
        jobs.push(job.run_at(run_at).unique_key(key.clone()));
    }
    if Enqueue::send_all(jobs, &mut *conn, state.ids()).await? == profiles.len() as u64 {
        return Ok(());
    }
    // As in `queue_after`: one that waits is locked, so it starts after this
    // commits, and brought forward if it would run later.
    let waiting: HashSet<String> = sqlx::query_scalar!(
        r#"SELECT unique_key AS "key!" FROM jobs
           WHERE unique_key = ANY($1) AND status = 'queued' ORDER BY unique_key FOR UPDATE"#,
        &keys,
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    sqlx::query!(
        "UPDATE jobs SET run_at = $2
         WHERE unique_key = ANY($1) AND status = 'queued' AND run_at > $2",
        &keys,
        run_at,
    )
    .execute(&mut *conn)
    .await?;
    // The others' run already, or are done since.
    for (&profile, key) in profiles.iter().zip(&keys) {
        if !waiting.contains(key) {
            hold_until(&mut *conn, state, profile, run_at).await?;
        }
    }
    Ok(())
}

/// When what is held from now on goes out.
fn hold_ends(state: &AppState) -> DateTime<Utc> {
    let hold = state.settings().get::<NotifySettings>().email_hold_seconds;
    state.clock().database_now() + Duration::seconds(i64::from(hold))
}

/// The key a profile's held email waits under.
fn held_under(profile: Id) -> String {
    format!("{}:{profile}", SendEmails::KIND)
}

/// [`hold`], for a job no later than `run_at`.
async fn hold_until(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    profile: Id,
    run_at: DateTime<Utc>,
) -> una_core::Result<()> {
    let base = held_under(profile);
    queue_after(conn, state, &SendEmails { profile }, &base, run_at).await
}

/// Queues `job` to run at `run_at` under the key `base`, unless one waits
/// under it already; that one is brought forward if it would run later.
///
/// A job already queued under the key is locked until this commits, so it
/// can't start before it and will read what this transaction wrote. One
/// that is running may have read already: then another job is queued to
/// run after it, under a key of its own.
pub(crate) async fn queue_after<J: Job>(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    job: &J,
    base: &str,
    run_at: DateTime<Utc>,
) -> una_core::Result<()> {
    let mut key = base.to_owned();
    // Each turn follows a running job to the one after it; there are as
    // many as runs overlap, which is one or two.
    for _ in 0..FOLLOW_AT_MOST {
        let queued = Enqueue::new(job)?
            .run_at(run_at)
            .unique_key(key.clone())
            .send(conn, state.ids())
            .await?;
        if queued.is_some() {
            return Ok(());
        }
        let taken = sqlx::query!(
            r#"SELECT id AS "id: Id", status = 'running' AS "running!", run_at FROM jobs
               WHERE unique_key = $1 AND status <> 'dead' FOR UPDATE"#,
            key,
        )
        .fetch_optional(&mut *conn)
        .await?;
        match taken {
            // Done since: queue it again.
            None => {}
            Some(waiting) if !waiting.running => {
                if waiting.run_at > run_at {
                    sqlx::query!(
                        "UPDATE jobs SET run_at = $2 WHERE id = $1",
                        waiting.id.get(),
                        run_at,
                    )
                    .execute(&mut *conn)
                    .await?;
                }
                return Ok(());
            }
            Some(running) => key = format!("{base}:after:{}", running.id),
        }
    }
    Err(anyhow::anyhow!("no `{}` job could be queued under `{base}`", J::KIND).into())
}

/// Running jobs [`queue_after`] follows before it gives up.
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
    pub(crate) id: Id,
    pub(crate) kind: String,
    pub(crate) actor_id: Option<Id>,
    pub(crate) actors: i32,
    pub(crate) object_id: Option<Id>,
    pub(crate) data: Value,
    /// Whether the app's list shows it.
    pub(crate) in_app: bool,
    /// What the kind's [`crate::outgoing::Describer`] said of it, once
    /// [`still_wanted`] asked.
    pub(crate) wording: Option<Wording>,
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

/// Who a profile's notification emails go to.
struct Recipient {
    account: Id,
    email: String,
    locale: String,
    /// The account takes notification emails now, and it and the profile
    /// are active.
    reachable: bool,
}

async fn recipient_of(state: &AppState, profile: Id) -> anyhow::Result<Option<Recipient>> {
    Ok(sqlx::query_as!(
        Recipient,
        r#"SELECT a.id AS "account: Id", a.email::text AS "email!", a.locale,
                  (a.email_notifications AND a.email_verified_at IS NOT NULL AND a.status = 'active'
                   AND p.status = 'active') AS "reachable!"
           FROM profiles p JOIN accounts a ON a.id = p.account_id WHERE p.id = $1"#,
        profile.get(),
    )
    .fetch_optional(state.db().rw())
    .await?)
}

/// How far a standing row had gone out by email when the job found it.
struct Emailed {
    /// Its `emailed_actors` before this run marked it.
    was: Option<i32>,
    mark: Option<i64>,
    /// Seconds since its last email.
    ago: Option<f64>,
}

/// Sends what `profile` has waiting, if anything.
async fn send(state: &AppState, profile: Id) -> anyhow::Result<()> {
    for _ in 0..DECIDE_AT_MOST {
        if send_as_decided(state, profile).await? {
            return Ok(());
        }
    }
    anyhow::bail!("what waits for the profile's email kept changing while it was decided")
}

/// Times [`send`] decides anew what goes out, before its job is retried.
const DECIDE_AT_MOST: usize = 5;

/// Decides what goes out, then sends it if that is still what waits;
/// `false` when something came meanwhile, and nothing was done.
///
/// Deciding asks other modules, which take connections of their own, so it
/// holds none: the rows are read, decided on, and only then marked.
async fn send_as_decided(state: &AppState, profile: Id) -> anyhow::Result<bool> {
    let db = state.db().rw();
    let Some(recipient) = recipient_of(state, profile).await? else {
        return Ok(true);
    };
    let describers = state.ext::<Describers>();
    let standing = describers.kinds();
    let mut decided_on: HashMap<Id, i32> = HashMap::new();
    let mut wanted = Wanted::default();
    if recipient.reachable {
        let rows = due(state, profile).await?;
        if rows.is_empty() {
            return Ok(true);
        }
        decided_on = rows.iter().map(|r| (r.id, r.actors)).collect();
        // Decided, and later worded, in the language the site serves the
        // recipient's in.
        let locale = state.wording_locale(&recipient.locale);
        wanted = still_wanted(state, profile, rows, Channel::Email, &locale).await?;
    }
    let mut tx = db.begin().await?;
    let (emailed, rows) = mark_due(&mut tx, profile, &standing).await?;
    if rows.is_empty() {
        tx.commit().await?;
        return Ok(true);
    }
    // An event that makes a row due again raises its `actors`.
    let same = |r: &Row| decided_on.get(&r.id) == Some(&r.actors);
    if recipient.reachable && !rows.iter().all(same) {
        tx.rollback().await?;
        return Ok(false);
    }
    // Gone since: read, forgotten, or taken by a run alongside.
    wanted.rows.retain(|r| emailed.contains_key(&r.id));
    wanted.done.retain(|id| emailed.contains_key(id));
    delete_done(&mut tx, &wanted.done).await?;
    let sorted = sort_wanted(state, &describers, &wanted, &emailed);
    write_sorted(&mut tx, &sorted).await?;
    let Sorted {
        kept,
        queued,
        again_in,
        ..
    } = sorted;
    if !kept.is_empty() {
        queue_email(&mut tx, state, recipient, profile, &kept, queued).await?;
    }
    if let Some(seconds) = again_in {
        let at = state.clock().database_now()
            + Duration::milliseconds((seconds * 1_000.0).ceil() as i64);
        hold_until(&mut tx, state, profile, at).await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// The rows [`mark_due`] would answer now, unmarked.
async fn due(state: &AppState, profile: Id) -> anyhow::Result<Vec<Row>> {
    Ok(sqlx::query!(
        r#"SELECT id AS "id: Id", kind, actor_id AS "actor_id: Id", actors,
                  object_id AS "object_id: Id", data, channels & 1 <> 0 AS "in_app!"
           FROM notifications
           WHERE recipient_id = $1 AND read_at IS NULL AND channels & 2 <> 0
             AND (emailed_actors IS NULL OR actors > emailed_actors)
           ORDER BY last_event DESC, id DESC LIMIT $2"#,
        profile.get(),
        READ_AT_MOST,
    )
    .fetch_all(state.db().rw())
    .await?
    .into_iter()
    .map(|r| Row {
        id: r.id,
        kind: r.kind,
        actor_id: r.actor_id,
        actors: r.actors,
        object_id: r.object_id,
        data: r.data,
        in_app: r.in_app,
        wording: None,
    })
    .collect())
}

/// Marks every due row as gone out and reads the newest, with how far
/// each had gone out before.
async fn mark_due(
    tx: &mut sqlx::PgConnection,
    profile: Id,
    standing: &[String],
) -> anyhow::Result<(HashMap<Id, Emailed>, Vec<Row>)> {
    // Every due row is marked as gone out, the newest read: what isn't
    // wanted now, or is beyond them, is passed over. A run alongside waits
    // on the rows and then finds them no longer due. One not shown in the
    // app is closed, unless it's a standing one.
    let rows = sqlx::query!(
        r#"WITH due AS (
               SELECT id, emailed_actors AS was FROM notifications
               WHERE recipient_id = $1 AND read_at IS NULL AND channels & 2 <> 0
                 AND (emailed_actors IS NULL OR actors > emailed_actors)
               FOR UPDATE),
           marked AS (
               UPDATE notifications n
               SET emailed_actors = n.actors,
                   read_at = CASE WHEN n.channels & 1 = 0 AND n.kind <> ALL($3) THEN now()
                                  ELSE n.read_at END
               FROM due WHERE n.id = due.id
               RETURNING n.id, n.kind, n.actor_id, n.actors, n.object_id, n.data, n.last_event,
                         n.channels, n.emailed_mark, n.emailed_at, due.was)
           SELECT id AS "id!: Id", kind AS "kind!", actor_id AS "actor_id: Id", actors AS "actors!",
                  object_id AS "object_id: Id", data AS "data!", channels & 1 <> 0 AS "in_app!",
                  was, emailed_mark,
                  extract(epoch FROM now() - emailed_at)::float8 AS "emailed_ago"
           FROM marked ORDER BY last_event DESC, id DESC LIMIT $2"#,
        profile.get(),
        READ_AT_MOST,
        standing,
    )
    .fetch_all(&mut *tx)
    .await?;
    let emailed: HashMap<Id, Emailed> = rows
        .iter()
        .map(|r| {
            (
                r.id,
                Emailed {
                    was: r.was,
                    mark: r.emailed_mark,
                    ago: r.emailed_ago,
                },
            )
        })
        .collect();
    let rows: Vec<Row> = rows
        .into_iter()
        .map(|r| Row {
            id: r.id,
            kind: r.kind,
            actor_id: r.actor_id,
            actors: r.actors,
            object_id: r.object_id,
            data: r.data,
            in_app: r.in_app,
            wording: None,
        })
        .collect();
    Ok((emailed, rows))
}

/// What a run does with the rows still wanted.
#[derive(Default)]
struct Sorted {
    kept: Vec<(Id, i32)>,
    queued: Vec<Queued>,
    announced: (Vec<i64>, Vec<Option<i64>>),
    later: (Vec<i64>, Vec<Option<i32>>),
    again_in: Option<f64>,
}

/// Standing rows: nothing that was announced already, and nothing
/// inside its kind's quiet time, which stays due.
fn sort_wanted(
    state: &AppState,
    describers: &Describers,
    wanted: &Wanted,
    emailed: &HashMap<Id, Emailed>,
) -> Sorted {
    let Sorted {
        mut kept,
        mut queued,
        mut announced,
        mut later,
        mut again_in,
    } = Sorted::default();
    for row in &wanted.rows {
        if let (Some(wording), Some(before)) = (&row.wording, emailed.get(&row.id)) {
            if let (Some(mark), Some(sent)) = (wording.mark, before.mark)
                && mark <= sent
            {
                continue;
            }
            let quiet = describers
                .timing(state, &row.kind)
                .email_quiet
                .as_secs_f64();
            if let Some(ago) = before.ago
                && ago < quiet
                && !seen_through(wording.seen, before.mark)
            {
                later.0.push(row.id.get());
                later.1.push(before.was);
                again_in = Some(again_in.map_or(quiet - ago, |s| s.min(quiet - ago)));
                continue;
            }
            announced.0.push(row.id.get());
            announced.1.push(wording.mark);
        }
        kept.push((row.id, row.actors));
        queued.push(Queued {
            id: row.id,
            after: emailed.get(&row.id).and_then(|before| before.mark),
        });
    }
    Sorted {
        kept,
        queued,
        announced,
        later,
        again_in,
    }
}

/// Puts back what waits out its quiet time and records what was announced.
async fn write_sorted(tx: &mut sqlx::PgConnection, sorted: &Sorted) -> anyhow::Result<()> {
    let Sorted {
        later, announced, ..
    } = sorted;
    if !later.0.is_empty() {
        sqlx::query!(
            "UPDATE notifications n SET emailed_actors = l.was
             FROM unnest($1::bigint[], $2::int[]) AS l (id, was) WHERE n.id = l.id",
            &later.0,
            &later.1 as &[Option<i32>],
        )
        .execute(&mut *tx)
        .await?;
    }
    if !announced.0.is_empty() {
        sqlx::query!(
            "UPDATE notifications n SET emailed_at = now(), emailed_mark = coalesce(a.mark, n.emailed_mark)
             FROM unnest($1::bigint[], $2::bigint[]) AS a (id, mark) WHERE n.id = a.id",
            &announced.0,
            &announced.1 as &[Option<i64>],
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

async fn queue_email(
    tx: &mut sqlx::PgConnection,
    state: &AppState,
    recipient: Recipient,
    profile: Id,
    kept: &[(Id, i32)],
    queued: Vec<Queued>,
) -> anyhow::Result<()> {
    let email = SendEmail {
        to: recipient.email,
        locale: recipient.locale,
        class: EmailClass::Notification,
        account: Some(recipient.account),
        compose: Some(ComposeWith {
            by: Compose::NAME.into(),
            data: json!(Composing {
                profile,
                rows: queued,
            }),
        }),
        ..SendEmail::default()
    };
    email
        .queue_once(tx, state.ids(), key(profile, kept))
        .await?;
    Ok(())
}

/// Deletes standing notifications their describer called done. On `conn`,
/// which may be the transaction that holds them.
pub(crate) async fn delete_done(conn: &mut sqlx::PgConnection, done: &[Id]) -> anyhow::Result<()> {
    if done.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = done.iter().map(|id| id.get()).collect();
    sqlx::query!(
        "DELETE FROM notifications WHERE id = ANY($1) AND channels & 1 = 0",
        &ids
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// What an email is of, kept in its job until it's sent.
#[derive(Debug, Serialize, Deserialize)]
struct Composing {
    profile: Id,
    /// The notifications, at most [`READ_AT_MOST`].
    rows: Vec<Queued>,
}

/// One notification of an email that waits to be sent.
#[derive(Debug, Serialize, Deserialize)]
struct Queued {
    id: Id,
    /// The mark a standing one had been emailed through before this email
    /// was queued: if what it was queued for is gone by the time it's sent,
    /// what is left was announced already and isn't again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<i64>,
}

/// Words a notification email when the mail job sends it: the rows that
/// are still there, as the recipient still wants them, as they read now.
pub(crate) struct Compose;

impl Compose {
    const NAME: &'static str = "notify";

    pub(crate) fn install(state: &AppState) {
        state.ext::<una_mail::Composers>().install(Arc::new(Self));
    }
}

impl Composer for Compose {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn compose<'a>(
        &'a self,
        state: &'a AppState,
        data: &'a Value,
        locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Option<Composed>>> {
        Box::pin(async move {
            let Composing { profile, rows } = serde_json::from_value(data.clone())?;
            let ids: Vec<i64> = rows.iter().map(|queued| queued.id.get()).collect();
            let after: HashMap<Id, i64> = rows
                .iter()
                .filter_map(|queued| Some((queued.id, queued.after?)))
                .collect();
            let reachable = recipient_of(state, profile)
                .await?
                .is_some_and(|r| r.reachable);
            if !reachable {
                return Ok(None);
            }
            // Whatever was read in the app meanwhile still goes, as it did
            // when emails were worded before they waited; a standing row
            // that was seen is gone.
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", kind, actor_id AS "actor_id: Id", actors,
                          object_id AS "object_id: Id", data, channels & 1 <> 0 AS "in_app!"
                   FROM notifications WHERE recipient_id = $1 AND id = ANY($2)
                   ORDER BY last_event DESC, id DESC"#,
                profile.get(),
                &ids,
            )
            .fetch_all(state.db().rw())
            .await?;
            let rows: Vec<Row> = rows
                .into_iter()
                .map(|r| Row {
                    id: r.id,
                    kind: r.kind,
                    actor_id: r.actor_id,
                    actors: r.actors,
                    object_id: r.object_id,
                    data: r.data,
                    in_app: r.in_app,
                    wording: None,
                })
                .collect();
            let wanted = still_wanted(state, profile, rows, Channel::Email, locale).await?;
            if !wanted.done.is_empty() {
                let mut conn = state.db().rw().acquire().await?;
                delete_done(&mut conn, &wanted.done).await?;
            }
            let rows: Vec<Row> = wanted
                .rows
                .into_iter()
                .filter(|row| {
                    let mark = row.wording.as_ref().and_then(|wording| wording.mark);
                    !matches!((mark, after.get(&row.id)), (Some(mark), Some(after)) if mark <= *after)
                })
                .collect();
            if rows.is_empty() {
                return Ok(None);
            }
            Ok(Some(compose(state, &rows, locale).await?))
        })
    }
}

/// What [`still_wanted`] found.
#[derive(Default)]
pub(crate) struct Wanted {
    /// The rows that go out, standing ones with their wording.
    pub(crate) rows: Vec<Row>,
    /// Standing rows their describer called done, for the caller to delete
    /// ([`delete_done`]): it may hold them locked.
    pub(crate) done: Vec<Id>,
}

/// The rows the profile still wants on `channel` now: kinds it gets there,
/// about what it may still see, from actors it hasn't blocked (nor been
/// blocked by) since. A standing row is what its kind's describer says of
/// it now, in `locale`: it answers for blocks itself, message by message.
pub(crate) async fn still_wanted(
    state: &AppState,
    profile: Id,
    rows: Vec<Row>,
    channel: Channel,
    locale: &str,
) -> anyhow::Result<Wanted> {
    let describers = state.ext::<Describers>();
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
    let actors: Vec<Id> = rows
        .iter()
        .filter(|r| !describers.has(&r.kind))
        .filter_map(|r| r.actor_id)
        .collect();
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
        let Some(ctx) = crate::recipients::recipient_ctx(state, profile).await? else {
            return Ok(Wanted::default());
        };
        una_content::visible_ids(state.db(), &ctx, &objects)
            .await?
            .into_iter()
            .collect()
    };
    let rows: Vec<Row> = rows
        .into_iter()
        .filter(|r| wanted.contains(&r.kind))
        .filter(|r| describers.has(&r.kind) || r.actor_id.is_none_or(|a| !blocked.contains(&a)))
        .filter(|r| r.object_id.is_none_or(|o| visible.contains(&o)))
        .collect();
    worded(state, profile, rows, locale).await
}

/// `rows`, each standing one worded by its kind's describer (asked once
/// per kind for them all), without those it doesn't word now.
async fn worded(
    state: &AppState,
    profile: Id,
    rows: Vec<Row>,
    locale: &str,
) -> anyhow::Result<Wanted> {
    let describers = state.ext::<Describers>();
    let mut by_kind: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        if describers.has(&row.kind) {
            by_kind.entry(row.kind.clone()).or_default().push(i);
        }
    }
    if by_kind.is_empty() {
        return Ok(Wanted {
            rows,
            done: Vec::new(),
        });
    }
    let mut said: HashMap<usize, Said> = HashMap::new();
    for (kind, at) in by_kind {
        let Some(describer) = describers.get(&kind) else {
            continue;
        };
        let waiting: Vec<Waiting> = at
            .iter()
            .map(|&i| Waiting {
                actor_id: rows[i].actor_id,
                actors: rows[i].actors,
                data: rows[i].data.clone(),
            })
            .collect();
        let answers = describer.describe(state, profile, &waiting, locale).await?;
        if answers.len() != at.len() {
            anyhow::bail!(
                "the describer of `{kind}` said {} things of {} notifications",
                answers.len(),
                at.len()
            );
        }
        said.extend(at.into_iter().zip(answers));
    }
    let mut wanted = Wanted::default();
    for (i, mut row) in rows.into_iter().enumerate() {
        match said.remove(&i) {
            None => wanted.rows.push(row),
            Some(Said::Send(wording)) => {
                row.wording = Some(wording);
                wanted.rows.push(row);
            }
            Some(Said::Wait) => {}
            Some(Said::Done) => wanted.done.push(row.id),
        }
    }
    Ok(wanted)
}

/// What a notification's wording says: the arguments of its catalog
/// strings (`actor`, `others`, `count`, `title` and `link`, and whatever its
/// kind's describer adds; the caller adds `site`), and the path of the page
/// it leads to.
pub(crate) struct Described {
    pub(crate) args: BTreeMap<String, String>,
    /// Under the app's address: `/posts/1`, a profile's page, the path a
    /// describer gave, or `/notifications`.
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
    let profile_types = state.profile_types();
    let i18n = state.i18n();

    let about = |row: &Row| about_profile(state, row);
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
                path = Some(profile_types.path(profile.kind.as_str(), profile.id));
            }
            if path.is_none()
                && let Some(actor) = actor
            {
                path = Some(profile_types.path(actor.kind.as_str(), actor.id));
            }
            if title.trim().is_empty() {
                title = untitled.clone();
            }
            let path = path.unwrap_or_else(|| "/notifications".into());
            let name = actor.map(|a| a.display_name.clone()).unwrap_or_default();
            described(state, locale, &app_url, row, name, title, path)
        })
        .collect())
}

/// The profile a notification's data names, for a kind whose spec says
/// which field holds it.
fn about_profile(state: &AppState, row: &Row) -> Option<Id> {
    let field = crate::prefs::spec(state, &row.kind)?.profile_field()?;
    row.data
        .get(field)?
        .as_str()?
        .parse::<i64>()
        .ok()
        .map(Id::from_raw)
}

/// The arguments one row's wording is filled with, the describer's over
/// the ones made here.
fn described(
    state: &AppState,
    locale: &str,
    app_url: &str,
    row: &Row,
    name: String,
    title: String,
    path: String,
) -> Described {
    let actors = row.actors.max(1);
    // "Ana and 2 others", for a notification that gathered several.
    let others = (actors - 1).to_string();
    let named = match actors {
        1 => name,
        2 => state
            .i18n()
            .translate(locale, "notify.email.actor_and_one", &[("actor", &name)]),
        _ => state.i18n().translate(
            locale,
            "notify.email.actor_and_others",
            &[("actor", &name), ("others", &others)],
        ),
    };
    let mut args = BTreeMap::from([
        ("actor".to_owned(), named),
        ("others".to_owned(), others),
        ("count".to_owned(), actors.to_string()),
        ("title".to_owned(), title),
    ]);
    // What the kind's describer said goes over all of it, but an
    // empty name doesn't take the place of one.
    let path = match &row.wording {
        Some(wording) => {
            for (name, value) in &wording.args {
                if value.trim().is_empty() && matches!(name.as_str(), "actor" | "title") {
                    continue;
                }
                args.insert(name.clone(), value.clone());
            }
            wording.path.clone()
        }
        None => path,
    };
    args.insert("link".to_owned(), format!("{app_url}{path}"));
    Described { args, path }
}

/// The wording of one email for `rows`, newest first, in `locale`.
async fn compose(state: &AppState, rows: &[Row], locale: &str) -> anyhow::Result<Composed> {
    let shown = &rows[..rows.len().min(SHOWN)];
    let app_url = state.config().http.app_url().to_owned();
    let described = describe(state, shown, locale).await?;

    let mut email = Composed::default();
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
            // Where the button leads: the app's list when it has them all;
            // the kind's own place when they're all of one standing kind;
            // else the site, each line having its own link.
            let own = rows
                .first()
                .filter(|first| rows.iter().all(|r| r.kind == first.kind))
                .and_then(|first| state.ext::<Describers>().get(&first.kind))
                .and_then(|describer| describer.digest());
            let (template, path, action) = match own {
                Some(digest) => (
                    digest.template.to_owned(),
                    digest.path,
                    format!("{}.action", digest.template),
                ),
                None if rows.iter().all(|r| r.in_app) => (
                    "notify.email.digest".to_owned(),
                    "/notifications",
                    "notify.email.digest.action".to_owned(),
                ),
                None => (
                    "notify.email.digest".to_owned(),
                    "",
                    "notify.email.action".to_owned(),
                ),
            };
            email.template = template;
            email.args = BTreeMap::from([
                ("count".to_owned(), rows.len().to_string()),
                ("link".to_owned(), format!("{app_url}{path}")),
            ]);
            email.action = Some(action);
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
