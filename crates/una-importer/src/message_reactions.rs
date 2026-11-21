//! Reactions to messages of UNA's messenger (`bx_messenger_jot_reactions`):
//! an emoji of a member on a jot, at most one of each (UNA's key is the
//! jot, the emoji's name and the member).
//!
//! A reaction comes as the member's reaction to the message the jot
//! became, with UNA's date, when the emoji is one the site offers
//! (`messages.reactions`; UNA's `native`, a variation selector not telling
//! two apart, as for a reaction made here). One the site doesn't offer is
//! counted (`reaction_not_allowed`): UNA lets members pick any emoji, and
//! the site's list is short. Nor is one brought on a jot that wasn't
//! (`no_message`), on a message deleted in UNA or here (`message_deleted`),
//! or by a profile that wasn't (`no_profile`); one a member already gave
//! here is theirs (`already_there`).
//!
//! # Following UNA
//!
//! Each reaction brought is remembered in `import_ids`
//! (`message_reaction`, by UNA's row id) with the message, and what it was
//! written with: who, which emoji and when. A reaction is the importer's
//! while a row with all of them is there. Runs read the rows added since
//! the last one; a full run reads them all and takes back the importer's
//! reactions UNA no longer has. A reaction a member took back here stays
//! taken back (`changed_in_una_rs`), and one made here is never touched.
//! A reaction goes with its message when the message is deleted or
//! removed, here or by the importer. Nothing is announced.
//!
//! An older MySQL gives the ids of deleted rows out again after a restart:
//! a reaction whose id was given out again is told from the one before by
//! what it says, and the one before is taken back. One added under an id
//! at or below the last read waits for a full run.
//!
//! # Volume
//!
//! A batch costs one source statement and a fixed number of una-rs
//! statements however many rows it holds; a full run's sweep one source
//! statement for every 500 remembered rows.

use std::collections::{HashMap, HashSet};

use serde_json::json;
use sqlx::mysql::MySqlRow;
use una_core::Id;

use crate::map::Entity;
use crate::source::{int, missing, text};
use crate::{BATCH, Import};

/// What reactions are counted and remembered as.
pub(crate) const NAME: &str = "message_reaction";
const MARK: &str = "message_reaction:id";
/// Records gone through at once when looking for what UNA no longer has.
const SWEEP: i64 = 5_000;
/// Ids asked of UNA in one query.
const ASKED: usize = 500;

/// A reaction as the importer writes and remembers it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Written {
    message: Id,
    /// UNA's profile id, which `import_ids` keeps.
    by: i64,
    emoji: String,
    at: i64,
}

impl Written {
    fn record(&self) -> serde_json::Value {
        json!([self.by, self.emoji, self.at])
    }

    fn read(message: i64, record: Option<&serde_json::Value>) -> Option<Self> {
        let record = record?.as_array()?;
        Some(Self {
            message: Id::from_raw(message),
            by: record.first()?.as_i64()?,
            emoji: record.get(1)?.as_str()?.to_owned(),
            at: record.get(2)?.as_i64()?,
        })
    }
}

/// The reactions of UNA's messenger, when the site has them. After the
/// messages, which they are on.
pub(crate) async fn reactions(import: &mut Import<'_>) -> anyhow::Result<()> {
    match sqlx::query("SELECT 1 FROM bx_messenger_jot_reactions LIMIT 1")
        .fetch_optional(&import.source)
        .await
    {
        Ok(_) => {}
        Err(e) if missing(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    import.report.counts(NAME);
    let mut after = import.mark(MARK).await?;
    loop {
        let rows = sqlx::query(
            "SELECT id, jot_id, native, user_id, added FROM bx_messenger_jot_reactions
             WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        batch(import, &rows).await?;
        after = last;
        import.set_mark(MARK, after).await?;
    }
    if import.full {
        sweep(import).await?;
    }
    let source: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM bx_messenger_jot_reactions")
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

/// The reactions of those `written` that are still as the importer wrote
/// them.
async fn still_there(
    conn: &mut sqlx::PgConnection,
    import: &Import<'_>,
    written: &[&Written],
) -> anyhow::Result<HashSet<(i64, i64, String)>> {
    let mut messages = Vec::new();
    let mut profiles = Vec::new();
    let mut emoji = Vec::new();
    let mut at = Vec::new();
    for w in written {
        let Some(profile) = import.id(Entity::Profile, w.by) else {
            continue;
        };
        messages.push(w.message.get());
        profiles.push(profile.get());
        emoji.push(w.emoji.clone());
        at.push(w.at);
    }
    Ok(sqlx::query!(
        r#"SELECT r.message_id, r.profile_id, r.emoji
           FROM message_reactions r
           JOIN UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[]) AS u (m, p, e, at)
             ON r.message_id = u.m AND r.profile_id = u.p AND r.emoji = u.e
           WHERE r.created_at = to_timestamp(u.at)"#,
        &messages,
        &profiles,
        &emoji,
        &at,
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .map(|r| (r.message_id, r.profile_id, r.emoji))
    .collect())
}

/// Takes back those of `written` that are still as the importer wrote
/// them. Answers how many went.
async fn take_back(
    conn: &mut sqlx::PgConnection,
    import: &Import<'_>,
    written: &[&Written],
) -> anyhow::Result<u64> {
    let mut messages = Vec::new();
    let mut profiles = Vec::new();
    let mut emoji = Vec::new();
    let mut at = Vec::new();
    for w in written {
        let Some(profile) = import.id(Entity::Profile, w.by) else {
            continue;
        };
        messages.push(w.message.get());
        profiles.push(profile.get());
        emoji.push(w.emoji.clone());
        at.push(w.at);
    }
    Ok(sqlx::query!(
        "DELETE FROM message_reactions r
         USING UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[]) AS u (m, p, e, at)
         WHERE r.message_id = u.m AND r.profile_id = u.p AND r.emoji = u.e
           AND r.created_at = to_timestamp(u.at)",
        &messages,
        &profiles,
        &emoji,
        &at,
    )
    .execute(conn)
    .await?
    .rows_affected())
}

/// What a row of UNA's is here, or why it isn't brought.
enum Outcome {
    /// Remembered as it is, and still there.
    Same,
    /// Remembered as it is, and taken back or deleted with its message
    /// here.
    Theirs,
    Write(Written),
    Skip(&'static str),
}

async fn batch(import: &mut Import<'_>, rows: &[MySqlRow]) -> anyhow::Result<()> {
    let settings = import
        .state
        .settings()
        .get::<una_messages::MessagesSettings>();
    let keys: Vec<i64> = rows.iter().map(|r| int(r, "id")).collect();
    let remembered: HashMap<i64, Written> = sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        NAME,
        &keys,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .filter_map(|r| Some((r.legacy_id, Written::read(r.id, r.written.as_ref())?)))
    .collect();
    // The messages the jots became: jots aren't held in memory.
    let jots: Vec<i64> = rows.iter().map(|r| int(r, "jot_id")).collect();
    let messages: HashMap<i64, (Id, bool)> = sqlx::query!(
        r#"SELECT i.legacy_id, m.id AS "id: Id", m.deleted_at IS NOT NULL AS "deleted!"
           FROM import_ids i JOIN messages m ON m.id = i.id
           WHERE i.entity = $1 AND i.legacy_id = ANY($2)"#,
        Entity::Jot.name(),
        &jots,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| (r.legacy_id, (r.id, r.deleted)))
    .collect();

    let mut tx = import.state.db().rw().begin().await?;
    let held: Vec<&Written> = remembered.values().collect();
    let there = still_there(&mut tx, import, &held).await?;
    let mut outcomes: Vec<(i64, Outcome)> = Vec::new();
    // Remembered rows that say something else now: their ids were given
    // to other reactions.
    let mut replaced: Vec<&Written> = Vec::new();
    for row in rows {
        import.report.counts(NAME).read += 1;
        let key = int(row, "id");
        let by = int(row, "user_id");
        let at = int(row, "added");
        let message = messages.get(&int(row, "jot_id")).copied();
        let native = text(row, "native");
        let native = native.trim();
        let written = match (
            message,
            una_messages::reaction_of(&settings.reactions, native),
        ) {
            (Some((message, _)), Some(emoji)) => Some(Written {
                message,
                by,
                emoji: emoji.to_owned(),
                at,
            }),
            _ => None,
        };
        if let Some(before) = remembered.get(&key) {
            // What UNA's row says, compared with what was written of it:
            // not with the site's list, which may have changed since.
            let same = message.is_some_and(|(m, _)| m == before.message)
                && before.by == by
                && before.at == at
                && una_messages::reaction_of(std::slice::from_ref(&before.emoji), native).is_some();
            if same {
                let profile = import.id(Entity::Profile, by).map(Id::get);
                let still = profile.is_some_and(|p| {
                    there.contains(&(before.message.get(), p, before.emoji.clone()))
                });
                outcomes.push((
                    key,
                    if still {
                        Outcome::Same
                    } else {
                        Outcome::Theirs
                    },
                ));
                continue;
            }
            replaced.push(before);
        }
        let outcome = if import.id(Entity::Profile, by).is_none() {
            Outcome::Skip("no_profile")
        } else {
            match (message, written) {
                (None, _) => Outcome::Skip("no_message"),
                (Some((_, true)), _) => Outcome::Skip("message_deleted"),
                (Some(_), None) => Outcome::Skip("reaction_not_allowed"),
                (Some(_), Some(written)) => Outcome::Write(written),
            }
        };
        outcomes.push((key, outcome));
    }
    take_back(&mut tx, import, &replaced).await?;

    let writing: Vec<(i64, &Written)> = outcomes
        .iter()
        .filter_map(|(key, o)| match o {
            Outcome::Write(w) => Some((*key, w)),
            _ => None,
        })
        .collect();
    let mut profiles = Vec::new();
    for (_, w) in &writing {
        profiles.push(import.id(Entity::Profile, w.by).map_or(0, Id::get));
    }
    let inserted: HashSet<(i64, i64, String)> = sqlx::query!(
        "INSERT INTO message_reactions (message_id, profile_id, emoji, created_at)
         SELECT u.m, u.p, u.e, to_timestamp(u.at)
         FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bigint[]) AS u (m, p, e, at)
         JOIN messages x ON x.id = u.m AND x.deleted_at IS NULL
         ON CONFLICT DO NOTHING
         RETURNING message_id, profile_id, emoji",
        &writing
            .iter()
            .map(|w| w.1.message.get())
            .collect::<Vec<_>>(),
        &profiles,
        &writing
            .iter()
            .map(|w| w.1.emoji.clone())
            .collect::<Vec<_>>(),
        &writing.iter().map(|w| w.1.at).collect::<Vec<_>>(),
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| (r.message_id, r.profile_id, r.emoji))
    .collect();
    let mut keys = Vec::new();
    let mut ids = Vec::new();
    let mut records = Vec::new();
    let mut forget = Vec::new();
    let mut taken: HashSet<i64> = HashSet::new();
    for ((key, w), profile) in writing.iter().zip(&profiles) {
        if inserted.contains(&(w.message.get(), *profile, w.emoji.clone())) {
            keys.push(*key);
            ids.push(w.message.get());
            records.push(w.record());
            taken.insert(*key);
        } else if remembered.contains_key(key) {
            forget.push(*key);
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
    // A replaced row that isn't brought now isn't the importer's any more.
    for (key, outcome) in &outcomes {
        if matches!(outcome, Outcome::Skip(_)) && remembered.contains_key(key) {
            forget.push(*key);
        }
    }
    sqlx::query!(
        "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        NAME,
        &forget,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    for (key, outcome) in outcomes {
        match outcome {
            Outcome::Same => import.report.counts(NAME).imported += 1,
            Outcome::Theirs => {
                import.report.counts(NAME).imported += 1;
                import.report.note(NAME, "changed_in_una_rs");
            }
            Outcome::Write(_) if taken.contains(&key) => {
                import.report.counts(NAME).imported += 1;
            }
            // Given here already, or the message went meanwhile.
            Outcome::Write(_) => import.report.skip(NAME, "already_there"),
            Outcome::Skip(reason) => import.report.skip(NAME, reason),
        }
    }
    Ok(())
}

/// What UNA has of the remembered rows `keys`: who, which emoji and when,
/// by id.
async fn una_has(
    import: &Import<'_>,
    keys: &[i64],
) -> anyhow::Result<HashMap<i64, (i64, String, i64)>> {
    let mut found = HashMap::new();
    for chunk in keys.chunks(ASKED) {
        let sql = format!(
            "SELECT id, native, user_id, added FROM bx_messenger_jot_reactions WHERE id IN ({})",
            vec!["?"; chunk.len()].join(", ")
        );
        // The statement is this file's; only placeholders are interpolated.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for key in chunk {
            query = query.bind(key);
        }
        for row in query.fetch_all(&import.source).await? {
            found.insert(
                int(&row, "id"),
                (
                    int(&row, "user_id"),
                    text(&row, "native").trim().to_owned(),
                    int(&row, "added"),
                ),
            );
        }
    }
    Ok(found)
}

/// A full run: the importer's reactions UNA no longer has are taken back
/// where they are as it wrote them, and forgotten.
async fn sweep(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut after = i64::MIN;
    loop {
        let rows = sqlx::query!(
            "SELECT legacy_id, id, written FROM import_ids
             WHERE entity = $1 AND legacy_id > $2 ORDER BY legacy_id LIMIT $3",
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
        let records: Vec<(i64, Option<Written>)> = rows
            .iter()
            .map(|r| (r.legacy_id, Written::read(r.id, r.written.as_ref())))
            .collect();
        let keys: Vec<i64> = records.iter().map(|r| r.0).collect();
        let una = una_has(import, &keys).await?;
        // Gone, or under its id another reaction now.
        let gone: Vec<&(i64, Option<Written>)> = records
            .iter()
            .filter(|(key, w)| {
                let Some(w) = w else {
                    return true;
                };
                !una.get(key).is_some_and(|(by, native, at)| {
                    *by == w.by
                        && *at == w.at
                        && una_messages::reaction_of(std::slice::from_ref(&w.emoji), native)
                            .is_some()
                })
            })
            .collect();
        if gone.is_empty() {
            continue;
        }
        let mut tx = import.state.db().rw().begin().await?;
        let written: Vec<&Written> = gone.iter().filter_map(|g| g.1.as_ref()).collect();
        let removed = take_back(&mut tx, import, &written).await?;
        let forgotten: Vec<i64> = gone.iter().map(|g| g.0).collect();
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
    fn what_was_written_reads_back() {
        let written = Written {
            message: Id::from_raw(42),
            by: 2,
            emoji: "❤️".into(),
            at: 1_751_500_150,
        };
        assert_eq!(
            Written::read(42, Some(&written.record())),
            Some(written.clone())
        );
        assert_eq!(Written::read(42, None), None);
        assert_eq!(Written::read(42, Some(&json!([2, "❤️"]))), None);
    }
}
