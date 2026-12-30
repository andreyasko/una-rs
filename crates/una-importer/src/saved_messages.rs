//! Messages members saved in UNA's messenger (`bx_messenger_saved_jots`): a
//! jot and the profile that saved it, nothing more (no id, no date).
//!
//! A save comes as the member's save of the message the jot became, dated
//! as the message, since UNA keeps no date; una-rs lists saves the latest
//! saved first, so they come in the order the messages were written. None
//! is brought for a jot that wasn't (`no_message`), a message deleted in
//! UNA or here (`message_deleted`), a profile that wasn't (`no_profile`),
//! or a profile that was never a member of the conversation here
//! (`not_a_member`; one who left keeps it, shown again if they come back,
//! as for a save made here). One a member already made here is theirs
//! (`already_there`).
//!
//! # Following UNA
//!
//! Each save brought is remembered in `import_ids` (`saved_message`, keyed
//! by the jot and the profile) with the message and the time it was
//! written with. A save is the importer's while it is there with that
//! time. The table has no ids to read from, so every run reads it whole,
//! a batch at a time; a full run also takes back the importer's saves UNA
//! no longer has. A save a member took back here stays taken back
//! (`changed_in_una_rs`), one saved again here is theirs, and one made
//! here is never touched. A save goes with its message when the message
//! is deleted or removed, here or by the importer. Nothing is announced.
//!
//! # Volume
//!
//! A batch costs one source statement and a fixed number of una-rs
//! statements however many rows it holds; a full run's sweep one source
//! statement for every 500 remembered rows.

use std::collections::{HashMap, HashSet};

use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_core::Id;

use crate::map::Entity;
use crate::source::{int, missing};
use crate::{BATCH, Import};

/// What saves are counted and remembered as.
pub(crate) const NAME: &str = "saved_message";
/// Records gone through at once when looking for what UNA no longer has.
const SWEEP: i64 = 5_000;
/// Pairs asked of UNA in one query.
const ASKED: usize = 500;

/// The key a save is remembered by: the jot and the profile. `None` for
/// ids too large to share one, which UNA's 32-bit ids aren't.
fn key(jot: i64, profile: i64) -> Option<i64> {
    const LIMIT: i64 = 1 << 31;
    ((0..LIMIT).contains(&jot) && (0..LIMIT).contains(&profile)).then_some(jot << 32 | profile)
}

/// The jot and the profile of a key.
const fn pair(key: i64) -> (i64, i64) {
    (key >> 32, key & ((1 << 32) - 1))
}

/// The saved jots of UNA's messenger, when the site has them. After the
/// messages, which they are of.
pub(crate) async fn saves(import: &mut Import<'_>) -> anyhow::Result<()> {
    match sqlx::query("SELECT 1 FROM bx_messenger_saved_jots LIMIT 1")
        .fetch_optional(&import.source)
        .await
    {
        Ok(_) => {}
        Err(e) if missing(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    import.report.counts(NAME);
    let mut after = (-1_i64, -1_i64);
    loop {
        // Spelled out rather than as a row comparison, which MariaDB reads
        // from the index's start on every batch instead of as a range.
        let rows = sqlx::query(
            "SELECT jot_id, profile_id FROM bx_messenger_saved_jots
             WHERE jot_id > ? OR (jot_id = ? AND profile_id > ?)
             ORDER BY jot_id, profile_id LIMIT ?",
        )
        .bind(after.0)
        .bind(after.0)
        .bind(after.1)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows
            .last()
            .map(|r| (int(r, "jot_id"), int(r, "profile_id")))
        else {
            break;
        };
        batch(import, &rows).await?;
        after = last;
    }
    if import.full {
        sweep(import).await?;
    }
    let source: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bx_messenger_saved_jots")
        .fetch_one(&import.source)
        .await?;
    let remembered = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM import_ids WHERE entity = $1"#,
        NAME,
    )
    .fetch_one(import.state.db().rw())
    .await?;
    let counts = import.report.counts(NAME);
    counts.source_total = source;
    counts.imported_total = remembered;
    Ok(())
}

/// What a row of UNA's is here, or why it isn't brought.
enum Outcome {
    /// Remembered, and still there as written.
    Same,
    /// Remembered, and taken back here.
    Theirs,
    /// To write: the message, its conversation and the profile.
    Write(Id, Id, Id),
    Skip(&'static str),
}

/// What una-rs has of a batch's saves before it writes them.
struct Known {
    /// What was written of each remembered save: its message and time.
    remembered: HashMap<i64, (i64, i64)>,
    /// The messages the jots became, their conversations and whether they
    /// were deleted.
    messages: HashMap<i64, (Id, Id, bool)>,
    /// Who was ever a member of which conversation, of those asked about.
    members: HashSet<(i64, i64)>,
    /// The profiles deleted here, whose saves went with them.
    gone: HashSet<Id>,
}

async fn batch(import: &mut Import<'_>, rows: &[MySqlRow]) -> anyhow::Result<()> {
    let pairs: Vec<(i64, i64)> = rows
        .iter()
        .map(|r| (int(r, "jot_id"), int(r, "profile_id")))
        .collect();
    let known = read_known(import, &pairs).await?;
    let mut tx = import.state.db().rw().begin().await?;
    let there = still_there(import, &mut tx, &pairs, &known.remembered).await?;
    let outcomes = outcomes(import, &pairs, &known, &there);
    let taken = write(&mut tx, &outcomes, &known.remembered).await?;
    tx.commit().await?;

    for (k, outcome) in outcomes {
        match outcome {
            Outcome::Same => import.report.counts(NAME).imported += 1,
            Outcome::Theirs => {
                import.report.counts(NAME).imported += 1;
                import.report.note(NAME, "changed_in_una_rs");
            }
            Outcome::Write(..) if taken.contains(&k) => import.report.counts(NAME).imported += 1,
            // Saved here already, or the message went meanwhile.
            Outcome::Write(..) => import.report.skip(NAME, "already_there"),
            Outcome::Skip(reason) => import.report.skip(NAME, reason),
        }
    }
    Ok(())
}

async fn read_known(import: &Import<'_>, pairs: &[(i64, i64)]) -> anyhow::Result<Known> {
    let keys: Vec<i64> = pairs.iter().filter_map(|(j, p)| key(*j, *p)).collect();
    let remembered: HashMap<i64, (i64, i64)> = sqlx::query!(
        r#"SELECT legacy_id, id, (written ->> 0)::bigint AS "at?" FROM import_ids
           WHERE entity = $1 AND legacy_id = ANY($2)"#,
        NAME,
        &keys,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .filter_map(|r| Some((r.legacy_id, (r.id, r.at?))))
    .collect();
    let jots: Vec<i64> = pairs.iter().map(|p| p.0).collect();
    let messages: HashMap<i64, (Id, Id, bool)> = sqlx::query!(
        r#"SELECT i.legacy_id, m.id AS "id: Id", m.conversation_id AS "conversation_id: Id",
                  m.deleted_at IS NOT NULL AS "deleted!"
           FROM import_ids i JOIN messages m ON m.id = i.id
           WHERE i.entity = $1 AND i.legacy_id = ANY($2)"#,
        Entity::Jot.name(),
        &jots,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| (r.legacy_id, (r.id, r.conversation_id, r.deleted)))
    .collect();
    let mut asked_conversations = Vec::new();
    let mut asked_profiles = Vec::new();
    for (jot, by) in pairs {
        if let (Some((_, conversation, _)), Some(profile)) =
            (messages.get(jot), import.id(Entity::Profile, *by))
        {
            asked_conversations.push(conversation.get());
            asked_profiles.push(profile.get());
        }
    }
    let members: HashSet<(i64, i64)> = sqlx::query!(
        r#"SELECT m.conversation_id, m.profile_id FROM conversation_members m
           JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (c, p) ON m.conversation_id = u.c AND m.profile_id = u.p"#,
        &asked_conversations,
        &asked_profiles,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| (r.conversation_id, r.profile_id))
    .collect();
    let gone = crate::people::gone(import.state.db().rw(), &asked_profiles).await?;
    Ok(Known {
        remembered,
        messages,
        members,
        gone,
    })
}

/// Of the remembered saves, those still there as written.
async fn still_there(
    import: &Import<'_>,
    tx: &mut PgConnection,
    pairs: &[(i64, i64)],
    remembered: &HashMap<i64, (i64, i64)>,
) -> anyhow::Result<HashSet<(i64, i64)>> {
    let mut held_messages = Vec::new();
    let mut held_profiles = Vec::new();
    let mut held_at = Vec::new();
    for (jot, by) in pairs {
        let (Some(k), Some(profile)) = (key(*jot, *by), import.id(Entity::Profile, *by)) else {
            continue;
        };
        if let Some((message, at)) = remembered.get(&k) {
            held_messages.push(*message);
            held_profiles.push(profile.get());
            held_at.push(*at);
        }
    }
    Ok(sqlx::query!(
        r#"SELECT s.message_id, s.profile_id FROM message_saves s
           JOIN UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (m, p, at)
             ON s.message_id = u.m AND s.profile_id = u.p
           WHERE (extract(epoch FROM s.saved_at) * 1000000)::bigint = u.at"#,
        &held_messages,
        &held_profiles,
        &held_at,
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| (r.message_id, r.profile_id))
    .collect())
}

fn outcomes(
    import: &mut Import<'_>,
    pairs: &[(i64, i64)],
    known: &Known,
    there: &HashSet<(i64, i64)>,
) -> Vec<(i64, Outcome)> {
    let Known {
        remembered,
        messages,
        members,
        gone,
    } = known;
    let mut outcomes: Vec<(i64, Outcome)> = Vec::new();
    for (jot, by) in pairs {
        import.report.counts(NAME).read += 1;
        let Some(k) = key(*jot, *by) else {
            import.report.skip(NAME, "no_message");
            continue;
        };
        let profile = import.id(Entity::Profile, *by);
        let message = messages.get(jot).copied();
        if let (Some((message, _)), Some(profile)) = (remembered.get(&k), profile) {
            // Its message deleted since: the save went with it.
            if !message_deleted(messages, *jot) {
                outcomes.push((
                    k,
                    if there.contains(&(*message, profile.get())) {
                        Outcome::Same
                    } else {
                        Outcome::Theirs
                    },
                ));
                continue;
            }
        }
        let outcome = match (profile, message) {
            (None, _) => Outcome::Skip("no_profile"),
            (_, None) => Outcome::Skip("no_message"),
            (_, Some((_, _, true))) => Outcome::Skip("message_deleted"),
            (Some(profile), _) if gone.contains(&profile) => Outcome::Skip("deleted_in_una_rs"),
            (Some(profile), Some((message, conversation, false))) => {
                if members.contains(&(conversation.get(), profile.get())) {
                    Outcome::Write(message, conversation, profile)
                } else {
                    Outcome::Skip("not_a_member")
                }
            }
        };
        outcomes.push((k, outcome));
    }
    outcomes
}

/// Writes the saves to write and remembers them; answers the keys of
/// those written.
async fn write(
    tx: &mut PgConnection,
    outcomes: &[(i64, Outcome)],
    remembered: &HashMap<i64, (i64, i64)>,
) -> anyhow::Result<HashSet<i64>> {
    let writing: Vec<(i64, Id, Id, Id)> = outcomes
        .iter()
        .filter_map(|(k, o)| match o {
            Outcome::Write(m, c, p) => Some((*k, *m, *c, *p)),
            _ => None,
        })
        .collect();
    // Dated as the message; one there already is the member's.
    let inserted: HashMap<(i64, i64), i64> = sqlx::query!(
        r#"INSERT INTO message_saves (profile_id, message_id, conversation_id, saved_at)
           SELECT u.p, u.m, u.c, x.created_at
           FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (m, c, p)
           JOIN messages x ON x.id = u.m AND x.deleted_at IS NULL
           ON CONFLICT DO NOTHING
           RETURNING message_id, profile_id,
                     (extract(epoch FROM saved_at) * 1000000)::bigint AS "at!""#,
        &writing.iter().map(|w| w.1.get()).collect::<Vec<_>>(),
        &writing.iter().map(|w| w.2.get()).collect::<Vec<_>>(),
        &writing.iter().map(|w| w.3.get()).collect::<Vec<_>>(),
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| ((r.message_id, r.profile_id), r.at))
    .collect();
    let mut keys = Vec::new();
    let mut ids = Vec::new();
    let mut records = Vec::new();
    let mut taken: HashSet<i64> = HashSet::new();
    for (k, message, _, profile) in &writing {
        if let Some(at) = inserted.get(&(message.get(), profile.get())) {
            keys.push(*k);
            ids.push(message.get());
            records.push(serde_json::json!([at]));
            taken.insert(*k);
        }
    }
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, written)
         SELECT $1, u.key, u.id, u.written
         FROM UNNEST($2::bigint[], $3::bigint[], $4::jsonb[]) AS u (key, id, written)
         ON CONFLICT (entity, legacy_id) DO UPDATE
             SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
        NAME,
        &keys,
        &ids,
        &records,
    )
    .execute(&mut *tx)
    .await?;
    // A remembered save that isn't the importer's now is forgotten.
    let forget: Vec<i64> = outcomes
        .iter()
        .filter(|(k, o)| {
            remembered.contains_key(k)
                && match o {
                    Outcome::Skip(_) => true,
                    Outcome::Write(..) => !taken.contains(k),
                    _ => false,
                }
        })
        .map(|(k, _)| *k)
        .collect();
    sqlx::query!(
        "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        NAME,
        &forget,
    )
    .execute(&mut *tx)
    .await?;
    Ok(taken)
}

fn message_deleted(messages: &HashMap<i64, (Id, Id, bool)>, jot: i64) -> bool {
    messages.get(&jot).is_none_or(|m| m.2)
}

/// Which of the remembered `keys` UNA still has.
async fn una_has(import: &Import<'_>, keys: &[i64]) -> anyhow::Result<HashSet<i64>> {
    let mut found = HashSet::new();
    for chunk in keys.chunks(ASKED) {
        let sql = format!(
            "SELECT jot_id, profile_id FROM bx_messenger_saved_jots WHERE (jot_id, profile_id) IN ({})",
            vec!["(?, ?)"; chunk.len()].join(", ")
        );
        // The statement is this file's; only placeholders are interpolated.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for k in chunk {
            let (jot, profile) = pair(*k);
            query = query.bind(jot).bind(profile);
        }
        for row in query.fetch_all(&import.source).await? {
            if let Some(k) = key(int(&row, "jot_id"), int(&row, "profile_id")) {
                found.insert(k);
            }
        }
    }
    Ok(found)
}

/// A full run: the importer's saves UNA no longer has are taken back where
/// they are as it wrote them, and forgotten.
async fn sweep(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut after = i64::MIN;
    loop {
        let rows = sqlx::query!(
            r#"SELECT legacy_id, id, (written ->> 0)::bigint AS "at?" FROM import_ids
               WHERE entity = $1 AND legacy_id > $2 ORDER BY legacy_id LIMIT $3"#,
            NAME,
            after,
            SWEEP,
        )
        .fetch_all(import.state.db().rw())
        .await?;
        let Some(last) = rows.last().map(|r| r.legacy_id) else {
            break;
        };
        after = last;
        let keys: Vec<i64> = rows.iter().map(|r| r.legacy_id).collect();
        let una = una_has(import, &keys).await?;
        let gone: Vec<_> = rows
            .iter()
            .filter(|r| !una.contains(&r.legacy_id))
            .collect();
        if gone.is_empty() {
            continue;
        }
        let mut messages = Vec::new();
        let mut profiles = Vec::new();
        let mut at = Vec::new();
        for g in &gone {
            let (_, by) = pair(g.legacy_id);
            if let (Some(profile), Some(written)) = (import.id(Entity::Profile, by), g.at) {
                messages.push(g.id);
                profiles.push(profile.get());
                at.push(written);
            }
        }
        let mut tx = import.state.db().rw().begin().await?;
        let removed = sqlx::query!(
            "DELETE FROM message_saves s
             USING UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (m, p, at)
             WHERE s.message_id = u.m AND s.profile_id = u.p
               AND (extract(epoch FROM s.saved_at) * 1000000)::bigint = u.at",
            &messages,
            &profiles,
            &at,
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        let forgotten: Vec<i64> = gone.iter().map(|g| g.legacy_id).collect();
        sqlx::query!(
            "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
            NAME,
            &forgotten,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        import.report.counts(NAME).removed += removed;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_holds_its_pair() {
        let k = key(2_147_483_647, 2_147_483_646).unwrap();
        assert_eq!(pair(k), (2_147_483_647, 2_147_483_646));
        assert_eq!(pair(key(6, 2).unwrap()), (6, 2));
        assert_eq!(key(1 << 31, 1), None);
        assert_eq!(key(-1, 1), None);
    }
}
