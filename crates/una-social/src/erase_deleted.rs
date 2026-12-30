//! Erasing deleted items and comments for good once the site has kept them
//! for `social.deleted_items_days`.
//!
//! Deleting one only takes it out of sight: its row, its words and its files
//! stay, for a moderator's or an operator's second look. Counted from
//! `content.deleted_at`, which the database sets, it then goes with all that
//! hangs on it, the way what a profile wrote goes ([`crate::erase`]); its
//! uploads expire (a trigger on `media`) and `media.prune_uploads` deletes
//! them with their files, but for one something else still shows.
//!
//! An open report on an item, or on a comment on it, keeps the item until
//! the report is closed, and an album stays while one of its photos does.
//! What was erased is gone from later imports too: the importer remembers
//! what it brought.

use std::time::Instant;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::{AppState, Job};

use crate::SocialSettings;
use crate::erase::{BUDGET, ErasureHolds, ITEM_BATCH, delete_for_good, erase_comment};

/// Items deleted before the database said when, dated per statement.
const DATE_BATCH: i64 = 1_000;

/// Hourly. What a run has no time for waits for the next.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub(crate) struct EraseDeleted;

/// A deleted item or comment whose time is over.
struct Due {
    id: Id,
    kind: String,
    deleted_at: DateTime<Utc>,
}

impl Job for EraseDeleted {
    const KIND: &'static str = "social.erase_deleted";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let started = Instant::now();
        date_earlier(&state).await?;
        let reported = reported(&state).await?;
        let holds = state.ext::<ErasureHolds>();
        let mut after = (DateTime::UNIX_EPOCH, Id::from_raw(0));
        while started.elapsed() < BUDGET {
            let due = due(&state, after, &reported).await?;
            let Some(last) = due.last() else {
                break;
            };
            after = (last.deleted_at, last.id);
            let (comments, items): (Vec<&Due>, Vec<&Due>) =
                due.iter().partition(|d| d.kind == "comment");
            let mut items: Vec<Id> = items.iter().map(|d| d.id).collect();
            let stay = holds.stay_for_parts(&state, &items, &reported).await?;
            items.retain(|id| !stay.contains(id));
            let held = holds.held(&state, &items).await?;
            let going: Vec<i64> = items
                .iter()
                .filter(|id| !held.contains(id))
                .map(|id| id.get())
                .collect();
            if !delete_for_good(&state, &going, started).await? {
                break;
            }
            for comment in comments {
                erase_comment(&state, comment.id, &reported).await?;
            }
            if (due.len() as i64) < ITEM_BATCH {
                break;
            }
        }
        Ok(())
    }
}

/// Dates what was deleted before the database did, as if it was deleted now.
/// One something else holds is left to the next run.
async fn date_earlier(state: &AppState) -> anyhow::Result<()> {
    una_kernel::jobs::in_batches(DATE_BATCH as u64, BUDGET, || async {
        let dated = sqlx::query!(
            "WITH held AS MATERIALIZED (
                 SELECT id FROM content WHERE state = 'deleted' AND deleted_at IS NULL
                 ORDER BY id LIMIT $1 FOR NO KEY UPDATE SKIP LOCKED
             )
             UPDATE content SET deleted_at = now() WHERE id IN (SELECT id FROM held)",
            DATE_BATCH,
        )
        .execute(state.db().rw())
        .await?;
        Ok(dated.rows_affected())
    })
    .await?;
    Ok(())
}

/// What an open report keeps: the item or comment it is about, and the item
/// a comment it is about is on. No report is made of something deleted, so
/// one opened during the run is about nothing the run erases.
async fn reported(state: &AppState) -> anyhow::Result<Vec<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT target_id AS "id!: Id" FROM reports WHERE status = 'open' AND subject_type = 'content'
           UNION
           SELECT cm.target_id FROM reports r JOIN comments cm ON cm.id = r.target_id
           WHERE r.status = 'open' AND r.subject_type = 'content'"#,
    )
    .fetch_all(state.db().rw())
    .await?)
}

/// The next batch whose time is over, the longest deleted first. A comment
/// that stays as a placeholder for its replies has no words left to erase.
async fn due(
    state: &AppState,
    after: (DateTime<Utc>, Id),
    reported: &[Id],
) -> anyhow::Result<Vec<Due>> {
    let days = state.settings().get::<SocialSettings>().deleted_items_days;
    let reported: Vec<i64> = reported.iter().map(|id| id.get()).collect();
    Ok(sqlx::query_as!(
        Due,
        r#"SELECT c.id AS "id: Id", c.kind, c.deleted_at AS "deleted_at!"
           FROM content c LEFT JOIN comments cm ON cm.id = c.id
           WHERE c.state = 'deleted' AND (c.deleted_at, c.id) > ($1, $2)
             AND c.deleted_at < now() - make_interval(days => $3)
             AND cm.erased_at IS NULL AND c.id <> ALL($4)
           ORDER BY c.deleted_at, c.id LIMIT $5"#,
        after.0,
        after.1.get(),
        i32::try_from(days)?,
        &reported,
        ITEM_BATCH,
    )
    .fetch_all(state.db().rw())
    .await?)
}
