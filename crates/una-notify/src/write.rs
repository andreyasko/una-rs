//! Writing notifications, and in the same transaction what goes out with
//! them: the realtime message, the held email and the push.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};
use una_core::{Id, Result};
use una_kernel::{AppState, Channel, Enqueue};

use crate::{Note, email, push};

/// Writes `notes`, each on its channels, to those of their recipients
/// `event` hasn't told yet, in one transaction. Nothing goes to one that
/// blocks the actor or is blocked by it, nor to one deleted since its
/// channels were read, which in a long fan-out is a while: what erases a
/// profile's notifications may be over, and nothing would take this one.
///
/// The recipients are gone through in the order of their ids at every
/// step, so fan-outs that overlap wait for each other and never both ways.
pub(crate) async fn once(
    state: &AppState,
    event: Id,
    mut notes: Vec<(Note, i16)>,
) -> anyhow::Result<()> {
    // An event tells a recipient once: of several notes, the first.
    notes.sort_by_key(|(note, _)| note.recipient);
    notes.dedup_by_key(|(note, _)| note.recipient);
    if notes.is_empty() {
        return Ok(());
    }
    let mut tx = state.db().rw().begin().await?;
    let first = record(&mut tx, event, &notes).await?;
    notes.retain(|(note, _)| first.contains(&note.recipient));
    let pairs: Vec<(Id, Id)> = notes
        .iter()
        .filter_map(|(note, _)| Some((note.actor?, note.recipient)))
        .collect();
    let blocked = una_graph::blocked_pairs(&mut tx, &pairs).await?;
    // The record of one that's blocked stays: it isn't told later either.
    notes.retain(|(note, _)| {
        note.actor
            .is_none_or(|actor| !blocked.contains(&(actor, note.recipient)))
    });
    if notes.is_empty() {
        tx.commit().await?;
        return Ok(());
    }
    let recipients: Vec<i64> = notes.iter().map(|(n, _)| n.recipient.get()).collect();
    hold(&mut tx, &recipients).await?;
    let written = insert(&mut tx, state, event, &notes).await?;
    let gone: Vec<i64> = notes
        .iter()
        .filter(|(note, _)| !written.contains_key(&note.recipient))
        .map(|(note, _)| note.recipient.get())
        .collect();
    if !gone.is_empty() {
        sqlx::query!(
            "DELETE FROM notification_deliveries WHERE event_id = $1 AND recipient_id = ANY($2)",
            event.get(),
            &gone,
        )
        .execute(&mut *tx)
        .await?;
    }
    let mut emails = Vec::new();
    let mut pushes = Vec::new();
    let mut in_app = Vec::new();
    for (note, channels) in &notes {
        let Some(row) = written.get(&note.recipient) else {
            continue;
        };
        if channels & Channel::Email.bit() != 0 {
            emails.push(note.recipient);
        }
        if channels & Channel::Push.bit() != 0 {
            pushes.push(push::send::at_once(row.id, row.last_event)?);
        }
        if channels & Channel::InApp.bit() != 0 {
            in_app.push((note.recipient, row.id));
        }
    }
    email::hold_all(&mut tx, state, &emails).await?;
    Enqueue::send_all(pushes, &mut tx, state.ids()).await?;
    announce(&mut tx, &in_app).await?;
    tx.commit().await?;
    Ok(())
}

/// Records that `event` reaches the recipients of `notes`, and answers whom
/// it hadn't reached before.
async fn record(
    conn: &mut sqlx::PgConnection,
    event: Id,
    notes: &[(Note, i16)],
) -> Result<HashSet<Id>> {
    let recipients: Vec<i64> = notes.iter().map(|(n, _)| n.recipient.get()).collect();
    Ok(sqlx::query_scalar!(
        r#"INSERT INTO notification_deliveries (event_id, recipient_id)
           SELECT $1, r FROM unnest($2::bigint[]) AS r ORDER BY r
           ON CONFLICT DO NOTHING
           RETURNING recipient_id AS "id: Id""#,
        event.get(),
        &recipients,
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect())
}

/// Holds the recipients' profiles, as the reference to them holds them once
/// their notifications are in, but before their status is read: what erases
/// a deleted one's notifications waits for these, or these see it deleted.
/// A statement of its own, since one that waits goes on with what it read of
/// the accounts before.
async fn hold(conn: &mut sqlx::PgConnection, recipients: &[i64]) -> Result<()> {
    sqlx::query!(
        "SELECT 1 AS one FROM profiles WHERE id = ANY($1) ORDER BY id FOR KEY SHARE",
        recipients,
    )
    .fetch_all(conn)
    .await?;
    Ok(())
}

/// A notification as it is once written.
struct Written {
    id: Id,
    last_event: Id,
}

/// Writes the rows of `notes`, whose recipients are held, or adds to the
/// unread one each has under its group key; by recipient, without those
/// deleted.
async fn insert(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    event: Id,
    notes: &[(Note, i16)],
) -> Result<HashMap<Id, Written>> {
    let mut ids = Vec::with_capacity(notes.len());
    for _ in notes {
        ids.push(state.new_id()?.get());
    }
    let recipients: Vec<i64> = notes.iter().map(|(n, _)| n.recipient.get()).collect();
    let kinds: Vec<&str> = notes.iter().map(|(n, _)| n.kind).collect();
    let actors: Vec<Option<i64>> = notes.iter().map(|(n, _)| n.actor.map(Id::get)).collect();
    let objects: Vec<Option<i64>> = notes
        .iter()
        .map(|(n, _)| n.object_id.map(Id::get))
        .collect();
    let data: Vec<Value> = notes.iter().map(|(n, _)| n.data.clone()).collect();
    let groups: Vec<&str> = notes.iter().map(|(n, _)| n.group_key.as_str()).collect();
    let channels: Vec<i16> = notes.iter().map(|(_, bits)| *bits).collect();
    let rows = sqlx::query!(
        r#"INSERT INTO notifications (id, recipient_id, kind, actor_id, object_id, data, group_key, last_event, channels)
           SELECT n.id, p.id, n.kind, n.actor, n.object, n.data, n.group_key, $8, n.channels
           FROM unnest($1::bigint[], $2::bigint[], $3::text[], $4::bigint[], $5::bigint[], $6::jsonb[],
                       $7::text[], $9::smallint[])
                    AS n (id, recipient, kind, actor, object, data, group_key, channels)
           JOIN profiles p ON p.id = n.recipient JOIN accounts a ON a.id = p.account_id
           WHERE p.status NOT IN ('deleted', 'left') AND a.status <> 'deleted'
           ORDER BY n.recipient
           ON CONFLICT (recipient_id, group_key, (channels & 1)) WHERE read_at IS NULL DO UPDATE SET
               actors = notifications.actors + 1,
               channels = notifications.channels | EXCLUDED.channels,
               actor_id = CASE WHEN EXCLUDED.last_event > notifications.last_event
                               THEN EXCLUDED.actor_id ELSE notifications.actor_id END,
               data = CASE WHEN EXCLUDED.last_event > notifications.last_event
                           THEN EXCLUDED.data ELSE notifications.data END,
               last_event = GREATEST(notifications.last_event, EXCLUDED.last_event),
               updated_at = now()
           RETURNING id AS "id: Id", recipient_id AS "recipient: Id", last_event AS "last_event: Id""#,
        &ids,
        &recipients,
        &kinds as &[&str],
        &actors as &[Option<i64>],
        &objects as &[Option<i64>],
        &data,
        &groups as &[&str],
        event.get(),
        &channels,
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let written = Written {
                id: r.id,
                last_event: r.last_event,
            };
            (r.recipient, written)
        })
        .collect())
}

/// Tells each recipient's connections of its notification, with what it now
/// has unread.
async fn announce(conn: &mut sqlx::PgConnection, told: &[(Id, Id)]) -> Result<()> {
    if told.is_empty() {
        return Ok(());
    }
    let recipients: Vec<i64> = told.iter().map(|(recipient, _)| recipient.get()).collect();
    let unread: HashMap<Id, i64> = sqlx::query!(
        r#"SELECT recipient_id AS "recipient: Id", count(*) AS "count!" FROM notifications
           WHERE recipient_id = ANY($1) AND read_at IS NULL AND channels & 1 <> 0
           GROUP BY recipient_id"#,
        &recipients,
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|r| (r.recipient, r.count))
    .collect();
    let messages = told
        .iter()
        .map(|(recipient, id)| {
            let unread = unread.get(recipient).copied().unwrap_or(0);
            (*recipient, json!({ "id": id, "unread": unread }))
        })
        .collect();
    una_realtime::publish_each(conn, "notification", messages).await
}

/// Writes one note of a standing kind on `channels`, unless the recipient
/// has been deleted since they were read. A standing row has no delivery
/// record: its `last_event` makes an event that comes again a no-op, and its
/// module chose the recipient, blocks and all.
pub(crate) async fn standing(
    state: &AppState,
    event: Id,
    note: Note,
    channels: i16,
) -> anyhow::Result<()> {
    let mut tx = state.db().rw().begin().await?;
    hold(&mut tx, &[note.recipient.get()]).await?;
    let written = sqlx::query!(
        r#"INSERT INTO notifications (id, recipient_id, kind, actor_id, object_id, data, group_key, last_event, channels)
           SELECT $1, p.id, $3, $4, $5, $6, $7, $8, $9
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = $2 AND p.status NOT IN ('deleted', 'left') AND a.status <> 'deleted'
           ON CONFLICT (recipient_id, group_key, (channels & 1)) WHERE read_at IS NULL DO UPDATE SET
               actors = notifications.actors
                   + CASE WHEN EXCLUDED.last_event <= notifications.last_event THEN 0 ELSE 1 END,
               channels = notifications.channels | EXCLUDED.channels,
               actor_id = CASE WHEN EXCLUDED.last_event > notifications.last_event
                               THEN EXCLUDED.actor_id ELSE notifications.actor_id END,
               data = CASE WHEN EXCLUDED.last_event > notifications.last_event
                           THEN EXCLUDED.data ELSE notifications.data END,
               last_event = GREATEST(notifications.last_event, EXCLUDED.last_event),
               updated_at = now()
           RETURNING id AS "id: Id", last_event AS "last_event: Id""#,
        state.new_id()?.get(),
        note.recipient.get(),
        note.kind,
        note.actor.map(Id::get),
        note.object_id.map(Id::get),
        note.data,
        note.group_key,
        event.get(),
        channels,
    )
    .fetch_optional(&mut *tx)
    .await?;
    let Some(written) = written else {
        return Ok(());
    };
    if channels & Channel::Email.bit() != 0 {
        email::hold(&mut tx, state, note.recipient).await?;
    }
    if channels & Channel::Push.bit() != 0 {
        push::send::queue(&mut tx, state, written.id, written.last_event, &note).await?;
    }
    if channels & Channel::InApp.bit() != 0 {
        announce(&mut tx, &[(note.recipient, written.id)]).await?;
    }
    tx.commit().await?;
    Ok(())
}
