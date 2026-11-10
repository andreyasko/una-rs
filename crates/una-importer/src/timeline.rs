//! Timeline activities: one `posted` per imported post and discussion,
//! UNA's own timeline posts, and reposts. Events of modules una-rs doesn't
//! have are counted, not imported.

use std::collections::HashMap;

use una_content::html::sanitize;
use una_content::{ContentState, Moderation};
use una_core::Id;
use una_kernel::publish;
use una_timeline::TimelineSettings;
use una_timeline::events::ActivityCreated;

use crate::content::{Item, placement, upsert_item};
use crate::map::{self, Entity};
use crate::php;
use crate::source::{clip, int, text, time};
use crate::{BATCH, Import};

const POST: &str = "timeline_common_post";
const REPOST: &str = "timeline_common_repost";

/// Pinned, sticky and promoted times of an event.
struct Marks {
    pinned: i64,
    sticky: i64,
    promoted: i64,
}

pub(crate) async fn activities(import: &mut Import<'_>) -> anyhow::Result<()> {
    // Flags UNA kept on the event of each post and discussion.
    let mut marks: HashMap<(String, i64), Marks> = HashMap::new();
    for row in sqlx::query(
        "SELECT type, object_id, pinned, sticked, promoted FROM bx_timeline_events
         WHERE type IN ('bx_posts', 'bx_forum', 'bx_photos', 'bx_videos', 'bx_files', 'bx_albums')
           AND action = 'added' AND (pinned > 0 OR sticked > 0 OR promoted > 0)",
    )
    .fetch_all(&import.source)
    .await?
    {
        marks.insert(
            (text(&row, "type"), int(&row, "object_id")),
            Marks {
                pinned: int(&row, "pinned"),
                sticky: int(&row, "sticked"),
                promoted: int(&row, "promoted"),
            },
        );
    }
    for (source, kind, activity) in [
        (Entity::Post, "bx_posts", Entity::PostActivity),
        (Entity::Discussion, "bx_forum", Entity::DiscussionActivity),
        (Entity::Photo, "bx_photos", Entity::PhotoActivity),
        (Entity::Video, "bx_videos", Entity::VideoActivity),
        (Entity::File, "bx_files", Entity::FileActivity),
        (Entity::Album, "bx_albums", Entity::AlbumActivity),
    ] {
        let items = import.legacy_ids(source);
        for chunk in items.chunks(BATCH as usize) {
            let ids: Vec<i64> = chunk.iter().map(|(_, id)| id.get()).collect();
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", author_id AS "author_id: Id", anonymous, context_id AS "context_id: Id",
                          EXTRACT(EPOCH FROM COALESCE(published_at, created_at))::bigint AS "at!"
                   FROM content WHERE id = ANY($1) AND state = 'published' AND moderation = 'approved'"#,
                &ids,
            )
            .fetch_all(import.state.db().rw())
            .await?;
            let legacy_of: HashMap<Id, i64> = chunk.iter().map(|(l, id)| (*id, *l)).collect();
            let mut tx = import.state.db().rw().begin().await?;
            for row in rows {
                let legacy = legacy_of.get(&row.id).copied().unwrap_or(0);
                let id = activity.id(legacy, row.at);
                let owner = row.context_id.or((!row.anonymous).then_some(row.author_id));
                let flags = marks.get(&(kind.to_owned(), legacy));
                let inserted = sqlx::query!(
                    r#"INSERT INTO activities (id, verb, actor_id, actor_hidden, object_id, owner_id, context_id,
                                             pinned_at, sticky_at, promoted_at, created_at)
                     VALUES ($1, 'posted', $2, $3, $4, $5, $6, $7, $8, $9, to_timestamp($10))
                     ON CONFLICT (object_id) WHERE verb = 'posted' DO UPDATE SET
                         pinned_at = EXCLUDED.pinned_at, sticky_at = EXCLUDED.sticky_at, promoted_at = EXCLUDED.promoted_at
                     RETURNING (xmax = 0) AS "inserted!""#,
                    id.get(),
                    row.author_id.get(),
                    row.anonymous,
                    row.id.get(),
                    owner.map(Id::get),
                    row.context_id.map(Id::get),
                    flags.and_then(|m| time(m.pinned)),
                    flags.and_then(|m| time(m.sticky)),
                    flags.and_then(|m| time(m.promoted)),
                    row.at as f64,
                )
                .fetch_one(&mut *tx)
                .await?;
                if inserted.inserted {
                    import.new_activities.push(id);
                    import.report.counts(activity.name()).imported += 1;
                }
                import.remember(activity, legacy, id);
            }
            tx.commit().await?;
            import.flush().await?;
        }
    }
    events(import).await
}

/// UNA's own timeline posts and reposts; other events are counted.
async fn events(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut after = import.mark("timeline_event:id").await?;
    loop {
        let rows = sqlx::query(
            "SELECT id, owner_id, type, action, object_id, object_privacy_view, content, title, description,
                    date, status, status_admin, pinned, sticked, promoted
             FROM bx_timeline_events WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        for row in &rows {
            let kind = text(row, "type");
            match kind.as_str() {
                POST => feed_post(import, row).await?,
                REPOST => repost(import, row).await?,
                // These items came with their own rows.
                "bx_posts" | "bx_forum" | "bx_photos" | "bx_videos" | "bx_files" | "bx_albums" => {}
                other => {
                    *import
                        .report
                        .skipped_events
                        .entry(other.to_owned())
                        .or_default() += 1;
                }
            }
        }
        import.flush().await?;
    }
    import.set_mark("timeline_event:id", after).await
}

async fn feed_post(import: &mut Import<'_>, row: &sqlx::mysql::MySqlRow) -> anyhow::Result<()> {
    let name = Entity::FeedPost.name();
    import.report.counts(name).read += 1;
    let legacy = int(row, "id");
    let author = int(row, "object_id");
    let owner = int(row, "owner_id");
    let mut privacy = text(row, "object_privacy_view");
    // Written on a group's timeline: it belongs to the group.
    if import.groups.contains_key(&owner) && !privacy.starts_with('-') {
        privacy = format!("-{owner}");
    } else if owner != author && owner > 0 && !privacy.starts_with('-') {
        import.report.note(name, "other_timeline_moved_to_author");
    }
    let Some((author_id, _, context, audience)) = placement(import, name, author, &privacy) else {
        return Ok(());
    };
    let content = php::unserialize(text(row, "content").as_bytes()).ok();
    let body = content
        .as_ref()
        .and_then(|c| c.get("text"))
        .and_then(php::Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| text(row, "description"));
    let body = sanitize(&body);
    if body.text.is_empty() {
        import.report.skip(name, "empty");
        return Ok(());
    }
    let at = int(row, "date");
    let (state, _) = map::content_state(&text(row, "status"), at, import.now);
    let moderation = map::moderation(&text(row, "status_admin"));
    let item = Item {
        id: Entity::FeedPost.id(legacy, at),
        kind: "feed_post",
        author: author_id,
        anonymous: false,
        context,
        audience,
        state,
        moderation,
        publish_at: None,
        published: at,
        featured: 0,
        comments_enabled: true,
        added: at,
        changed: at,
        allowed_roles: None,
    };
    let mut tx = import.state.db().rw().begin().await?;
    upsert_item(&mut tx, &item).await?;
    sqlx::query!(
        "INSERT INTO feed_posts (id, body_html, body_text) VALUES ($1, $2, $3)
         ON CONFLICT (id) DO UPDATE SET body_html = EXCLUDED.body_html, body_text = EXCLUDED.body_text",
        item.id.get(),
        clip(&body.html, 40_000),
        clip(&body.text, 10_000),
    )
    .execute(&mut *tx)
    .await?;
    una_social::index_imported_text(&mut tx, import.state, item.id, &body.text).await?;
    if state == ContentState::Published && moderation == Moderation::Approved {
        let activity = Entity::FeedPostActivity.id(legacy, at);
        let inserted = sqlx::query!(
            r#"INSERT INTO activities (id, verb, actor_id, object_id, owner_id, context_id, pinned_at, sticky_at, promoted_at, created_at)
               VALUES ($1, 'posted', $2, $3, $4, $5, $6, $7, $8, COALESCE($9, now()))
               ON CONFLICT (object_id) WHERE verb = 'posted' DO NOTHING
               RETURNING id"#,
            activity.get(),
            author_id.get(),
            item.id.get(),
            context.unwrap_or(author_id).get(),
            context.map(Id::get),
            time(int(row, "pinned")),
            time(int(row, "sticked")),
            time(int(row, "promoted")),
            time(at),
        )
        .fetch_optional(&mut *tx)
        .await?;
        if inserted.is_some() {
            import.new_activities.push(activity);
            import
                .report
                .counts(Entity::FeedPostActivity.name())
                .imported += 1;
        }
        import.remember(Entity::FeedPostActivity, legacy, activity);
    }
    tx.commit().await?;
    import.remember(Entity::FeedPost, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

async fn repost(import: &mut Import<'_>, row: &sqlx::mysql::MySqlRow) -> anyhow::Result<()> {
    let name = Entity::Repost.name();
    import.report.counts(name).read += 1;
    let legacy = int(row, "id");
    let Some(actor) = import.id(Entity::Profile, int(row, "object_id")) else {
        import.report.skip(name, "no_actor");
        return Ok(());
    };
    let Ok(content) = php::unserialize(text(row, "content").as_bytes()) else {
        import.report.skip(name, "unreadable");
        return Ok(());
    };
    let original = content
        .get("object_id")
        .and_then(php::Value::as_i64)
        .unwrap_or(0);
    let kind = content
        .get("type")
        .and_then(php::Value::as_str)
        .unwrap_or_default();
    let object = match kind.as_str() {
        "bx_posts" => import.id(Entity::Post, original),
        "bx_forum" => import.id(Entity::Discussion, original),
        POST => import.id(Entity::FeedPost, original),
        _ => None,
    };
    let Some(object) = object else {
        import.report.skip(name, "object_not_imported");
        return Ok(());
    };
    let at = int(row, "date");
    let id = Entity::Repost.id(legacy, at);
    let mut tx = import.state.db().rw().begin().await?;
    let inserted = sqlx::query!(
        "INSERT INTO activities (id, verb, actor_id, object_id, owner_id, created_at)
         VALUES ($1, 'reposted', $2, $3, $2, COALESCE($4, now()))
         ON CONFLICT (actor_id, object_id) WHERE verb = 'reposted' DO NOTHING RETURNING id",
        id.get(),
        actor.get(),
        object.get(),
        time(at),
    )
    .fetch_optional(&mut *tx)
    .await?;
    if inserted.is_some() {
        sqlx::query!(
            "UPDATE content_stats SET reposts = reposts + 1 WHERE content_id = $1",
            object.get()
        )
        .execute(&mut *tx)
        .await?;
        import.new_activities.push(id);
    }
    tx.commit().await?;
    import.remember(Entity::Repost, legacy, id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// Queues new activities within the home feed window for fan-out, so
/// home feeds hold recent posts as soon as a worker runs.
pub(crate) async fn fan_out(import: &mut Import<'_>) -> anyhow::Result<()> {
    let days = import.state.settings().get::<TimelineSettings>().inbox_days;
    let since = chrono::Utc::now() - chrono::Duration::days(i64::from(days));
    let horizon = Id::min_at(since.timestamp_millis());
    let recent: Vec<Id> = import
        .new_activities
        .iter()
        .copied()
        .filter(|id| *id >= horizon)
        .collect();
    for chunk in recent.chunks(BATCH as usize) {
        let mut tx = import.state.db().rw().begin().await?;
        for id in chunk {
            publish(
                &mut tx,
                import.state.ids(),
                &ActivityCreated { activity_id: *id },
            )
            .await?;
        }
        tx.commit().await?;
    }
    import.report.queued_fan_outs = recent.len() as u64;
    Ok(())
}
