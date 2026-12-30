//! Timeline activities: one `posted` per imported post, discussion, photo,
//! video, file, album and event, UNA's own timeline posts, and reposts.
//! Events of modules una-rs doesn't have are counted, not imported.
//!
//! A timeline post brings its photos, videos and files (see
//! `attachments`), and one that is only those, or only a poll, is a post
//! without text, as it was in UNA. Events are read once, by id, so the
//! posts read before their files could be brought (by a version that
//! didn't bring them, or a run without the files directory) are gone over
//! again by the first run that has it.
//!
//! UNA's `description` of a timeline post is a sentence of its own making
//! ("{profile_name} added a post"), never the member's words. It is the
//! text only of a post that has nothing else here: no text, file or poll,
//! which is one whose only content is a link. una-rs has no post of a
//! link alone, so that one keeps the sentence.

use std::collections::{HashMap, HashSet};

use una_content::html::sanitize;
use una_content::{Audience, ContentState, Moderation};
use una_core::Id;
use una_identity::FieldAudience;
use una_kernel::publish;
use una_timeline::TimelineSettings;
use una_timeline::events::ActivityCreated;

use crate::attachments::{self, Held, Refs, Target};
use crate::content::{self, Item, deleted_here, placement, upsert_item};
use crate::map::{self, Entity};
use crate::media::account_of;
use crate::php;
use crate::source::{clip, int, text, time};
use crate::{BATCH, Import};

const POST: &str = "timeline_common_post";
const REPOST: &str = "timeline_common_repost";
/// The last event whose post had its files looked for.
const FILES_MARK: &str = "feed_post_files:id";
const EVENT_COLUMNS: &str =
    "id, owner_id, type, action, object_id, object_privacy_view, content, title, description,
                             date, status, status_admin, pinned, sticked, promoted, views";

/// The text of a timeline post as UNA stored it, empty when it has none.
fn post_text(row: &sqlx::mysql::MySqlRow) -> String {
    php::unserialize(text(row, "content").as_bytes())
        .ok()
        .as_ref()
        .and_then(|c| c.get("text"))
        .and_then(php::Value::as_str)
        .unwrap_or_default()
}

/// What a batch of timeline posts has besides its text.
struct Extras {
    refs: Refs,
    held: Held,
    /// The posts that carry a poll.
    polls: HashSet<i64>,
    /// The posts that stay out: deleted in una-rs, or new and by someone
    /// deleted here.
    deleted: HashSet<Id>,
    /// Of what the batch's reposts are of and who made them, the items and
    /// profiles deleted here.
    gone: HashSet<Id>,
    /// Who may see each timeline the batch's posts are on, by the owner's
    /// legacy profile id.
    owners: HashMap<i64, FieldAudience>,
}

/// What the timeline posts among `rows` refer to, and what una-rs holds of
/// it, read for the batch.
async fn post_extras(
    import: &mut Import<'_>,
    rows: &[sqlx::mysql::MySqlRow],
) -> anyhow::Result<Extras> {
    let posts: Vec<&sqlx::mysql::MySqlRow> =
        rows.iter().filter(|r| text(r, "type") == POST).collect();
    let texts: Vec<(i64, String)> = posts.iter().map(|r| (int(r, "id"), post_text(r))).collect();
    let refs = attachments::feed_refs(import, &texts).await?;
    let ids: Vec<Id> = posts
        .iter()
        .map(|r| Entity::FeedPost.id(int(r, "id"), int(r, "date")))
        .collect();
    let held = Held::load(import, &ids, &refs).await?;
    let known = posts
        .iter()
        .zip(&ids)
        .map(|(r, id)| (int(r, "id"), *id, int(r, "object_id")));
    let deleted = deleted_here(import, Entity::FeedPost, known).await?;
    let gone = gone_of_reposts(import, rows).await?;
    let mut polls = HashSet::new();
    if !posts.is_empty() {
        let sql = format!(
            "SELECT CAST(content_id AS SIGNED) FROM bx_timeline_polls WHERE content_id IN ({})",
            vec!["?"; posts.len()].join(", ")
        );
        // Only placeholders are interpolated; the ids are bound.
        let mut query = sqlx::query_scalar::<_, i64>(sqlx::AssertSqlSafe(sql));
        for (id, _) in &texts {
            query = query.bind(id);
        }
        match query.fetch_all(&import.source).await {
            Ok(with) => polls.extend(with),
            Err(e) if crate::source::missing_table(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    let owners: HashMap<Id, i64> = posts
        .iter()
        .map(|r| int(r, "owner_id"))
        .filter_map(|owner| Some((import.id(Entity::Profile, owner)?, owner)))
        .collect();
    let ids: Vec<i64> = owners.keys().map(|id| id.get()).collect();
    let owners = sqlx::query!(
        r#"SELECT id AS "id: Id", visible_to AS "visible_to: FieldAudience" FROM profiles WHERE id = ANY($1)"#,
        &ids,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .filter_map(|r| Some((*owners.get(&r.id)?, r.visible_to)))
    .collect();
    Ok(Extras {
        refs,
        held,
        polls,
        deleted,
        gone,
        owners,
    })
}

/// Of the items reposted among `rows` and the profiles that reposted them,
/// those deleted here.
async fn gone_of_reposts(
    import: &Import<'_>,
    rows: &[sqlx::mysql::MySqlRow],
) -> anyhow::Result<HashSet<Id>> {
    let reposts = || rows.iter().filter(|r| text(r, "type") == REPOST);
    let items: Vec<i64> = reposts()
        .filter_map(|r| reposted(import, r).ok())
        .map(Id::get)
        .collect();
    let actors: Vec<i64> = reposts()
        .filter_map(|r| import.id(Entity::Profile, int(r, "object_id")))
        .map(Id::get)
        .collect();
    let mut gone = content::gone(import, &items).await?;
    gone.extend(crate::people::gone(import.state.db().rw(), &actors).await?);
    Ok(gone)
}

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
         WHERE type IN ('bx_posts', 'bx_forum', 'bx_photos', 'bx_videos', 'bx_files', 'bx_albums', 'bx_events')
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
        (Entity::Event, "bx_events", Entity::EventActivity),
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
    if import.files.is_some() {
        earlier_posts_files(import, after).await?;
    }
    // The columns are this file's; the values are bound.
    let sql =
        format!("SELECT {EVENT_COLUMNS} FROM bx_timeline_events WHERE id > ? ORDER BY id LIMIT ?");
    loop {
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut extras = post_extras(import, &rows).await?;
        for row in &rows {
            let kind = text(row, "type");
            match kind.as_str() {
                POST => feed_post(import, row, &mut extras).await?,
                REPOST => repost(import, row, &extras.gone).await?,
                // These items came with their own rows.
                "bx_posts" | "bx_forum" | "bx_photos" | "bx_videos" | "bx_files" | "bx_albums"
                | "bx_events" => {}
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
    import.set_mark("timeline_event:id", after).await?;
    if import.files.is_some() {
        import.set_mark(FILES_MARK, after).await?;
    }
    Ok(())
}

/// The files of timeline posts read by earlier runs that couldn't bring
/// them: events up to `upto` and past the last one a run with the files
/// directory got to. A post imported then gets its files, unless it was
/// deleted here since. One that was only files was imported by an earlier
/// version with UNA's description of it for a text, and left out by this
/// one while the files couldn't be read: the first loses that text if it
/// still has it, the second is imported now.
async fn earlier_posts_files(import: &mut Import<'_>, upto: i64) -> anyhow::Result<()> {
    let state = import.state;
    let pool = state.db().rw();
    let mut after = import.mark(FILES_MARK).await?;
    // The columns are this file's; the values are bound.
    let sql = format!(
        "SELECT {EVENT_COLUMNS} FROM bx_timeline_events
         WHERE type = '{POST}' AND id > ? AND id <= ? ORDER BY id LIMIT ?"
    );
    while after < upto {
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(after)
            .bind(upto)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut extras = post_extras(import, &rows).await?;
        if extras.refs.is_empty() {
            continue;
        }
        let ids: Vec<Id> = rows
            .iter()
            .filter_map(|r| import.id(Entity::FeedPost, int(r, "id")))
            .collect();
        let items = attachments::items(import, &ids).await?;
        // The texts of the posts UNA has none for, as they are here.
        let wordless: Vec<i64> = rows
            .iter()
            .filter(|r| sanitize(&post_text(r)).text.is_empty())
            .filter_map(|r| import.id(Entity::FeedPost, int(r, "id")))
            .map(Id::get)
            .collect();
        let texts: HashMap<Id, String> = sqlx::query!(
            r#"SELECT id AS "id: Id", body_text FROM feed_posts WHERE id = ANY($1)"#,
            &wordless,
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.body_text))
        .collect();
        for row in &rows {
            let legacy = int(row, "id");
            if !extras.refs.has(legacy) {
                continue;
            }
            let Some(id) = import.id(Entity::FeedPost, legacy) else {
                feed_post(import, row, &mut extras).await?;
                continue;
            };
            // Deleted in una-rs: its files stay as they are.
            let Some(item) = items.get(&id) else {
                extras.refs.keep(import, legacy, id);
                extras.refs.skip_item(import, legacy, "deleted_in_una_rs");
                continue;
            };
            let target = Target {
                legacy,
                id,
                account: item.account,
                owner: item.owner,
                author: int(row, "object_id").abs(),
                max: una_timeline::MAX_MEDIA,
            };
            let plan =
                attachments::prepare(import, &target, &extras.refs, &mut extras.held).await?;
            // UNA's sentence about a post of files, where it still is the
            // text and the post now shows its files.
            let placeholder = clip(&sanitize(&text(row, "description")).text, 10_000);
            let clear = plan.holds > 0
                && !placeholder.is_empty()
                && texts.get(&id).is_some_and(|text| *text == placeholder);
            if plan.is_empty() && !clear {
                continue;
            }
            let mut tx = pool.begin().await?;
            attachments::record(import, &mut tx, &target, &plan).await?;
            if clear {
                sqlx::query!(
                    "UPDATE feed_posts SET body_html = '', body_text = '' WHERE id = $1",
                    id.get(),
                )
                .execute(&mut *tx)
                .await?;
                una_social::index_imported_text(&mut tx, state, id, "").await?;
            }
            tx.commit().await?;
        }
        import.flush().await?;
    }
    Ok(())
}

async fn feed_post(
    import: &mut Import<'_>,
    row: &sqlx::mysql::MySqlRow,
    extras: &mut Extras,
) -> anyhow::Result<()> {
    let name = Entity::FeedPost.name();
    import.report.counts(name).read += 1;
    let legacy = int(row, "id");
    let at = int(row, "date");
    let id = Entity::FeedPost.id(legacy, at);
    // Deleted in una-rs: it stays so, with its files as they are.
    if extras.deleted.contains(&id) {
        import.report.skip(name, "deleted_in_una_rs");
        extras.refs.keep(import, legacy, id);
        extras.refs.skip_item(import, legacy, "deleted_in_una_rs");
        return Ok(());
    }
    let author = int(row, "object_id");
    let owner = int(row, "owner_id");
    let (privacy, context_owner) = post_privacy(import, row, author, owner);
    let Some((author_id, _, context, mut audience)) = placement(import, name, author, &privacy)
    else {
        extras.refs.keep(import, legacy, id);
        extras.refs.skip_item(import, legacy, "no_item");
        return Ok(());
    };
    // A post of files or of a poll has no text. One of neither (a link
    // alone) keeps UNA's description of it, having nothing else to show.
    let has_files = extras.refs.has(legacy);
    let has_poll = extras.polls.contains(&legacy);
    let body = Some(post_text(row))
        .filter(|t| has_files || has_poll || !t.trim().is_empty())
        .unwrap_or_else(|| text(row, "description"));
    let body = sanitize(&body);
    if body.text.is_empty() && !has_files && !has_poll {
        import.report.skip(name, "empty");
        return Ok(());
    }
    let mut roles = true;
    if owner > 0 && !context_owner && context.is_none() {
        (audience, roles) = under_owner(import, extras, owner, author, audience);
    }
    let (state, _) = map::content_state(&text(row, "status"), at, import.now);
    let moderation = map::moderation(&text(row, "status_admin"));
    let item = Item {
        id,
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
        selected_roles: Vec::new(),
    };
    // Its files are read and stored before the transaction, which is the
    // rows'.
    let target = account_of(import, author).map(|account| Target {
        legacy,
        id: item.id,
        account,
        owner: author_id,
        author: author.abs(),
        max: una_timeline::MAX_MEDIA,
    });
    let plan = match &target {
        Some(target) => {
            attachments::prepare(import, target, &extras.refs, &mut extras.held).await?
        }
        None => {
            extras.refs.skip_item(import, legacy, "no_account");
            attachments::Plan::default()
        }
    };
    // Its files couldn't be brought and it has no text: nothing to show.
    if body.text.is_empty() && plan.holds == 0 && !has_poll {
        import.report.skip(name, "empty");
        return Ok(());
    }
    let post = Post {
        item,
        privacy,
        owner,
        roles,
        body,
        target,
        plan,
    };
    write_post(import, row, post).await
}

/// Who UNA shows a post to, and whether it is on a group's or an event's
/// timeline.
fn post_privacy(
    import: &mut Import<'_>,
    row: &sqlx::mysql::MySqlRow,
    author: i64,
    owner: i64,
) -> (String, bool) {
    let mut privacy = text(row, "object_privacy_view");
    // Written on a group's timeline: it belongs to the group. One on an
    // event's is in the event's context, which no item holds: its
    // author's alone (`placement`).
    let context_owner =
        import.groups.contains_key(&owner) || import.event_profiles.contains_key(&owner);
    if context_owner && !privacy.starts_with('-') {
        privacy = format!("-{owner}");
    } else if owner != author && owner > 0 && !privacy.starts_with('-') {
        import
            .report
            .note(Entity::FeedPost.name(), "other_timeline_moved_to_author");
    }
    (privacy, context_owner)
}

/// On a person's or an organization's timeline, UNA shows a post only to
/// whoever may see that profile: the audience narrowed so, and whether
/// roles may pick it.
fn under_owner(
    import: &mut Import<'_>,
    extras: &Extras,
    owner: i64,
    author: i64,
    audience: Audience,
) -> (Audience, bool) {
    let visible = extras
        .owners
        .get(&owner)
        .copied()
        .unwrap_or(FieldAudience::Private);
    let roles = matches!(visible, FieldAudience::Public | FieldAudience::Members);
    let narrowed = map::under_owner(audience, visible, owner == author.abs());
    if narrowed != audience {
        import
            .report
            .note(Entity::FeedPost.name(), "owner_profile_narrowed");
    }
    (narrowed, roles)
}

/// A feed post to write, with its files read and stored.
struct Post {
    item: Item,
    privacy: String,
    owner: i64,
    roles: bool,
    body: una_content::html::RichText,
    target: Option<Target>,
    plan: attachments::Plan,
}

async fn write_post(
    import: &mut Import<'_>,
    row: &sqlx::mysql::MySqlRow,
    post: Post,
) -> anyhow::Result<()> {
    let name = Entity::FeedPost.name();
    let Post {
        mut item,
        privacy,
        owner,
        roles,
        body,
        target,
        plan,
    } = post;
    let legacy = int(row, "id");
    let (author_id, context, state, moderation) =
        (item.author, item.context, item.state, item.moderation);
    let mut tx = import.state.db().rw().begin().await?;
    let settled = crate::picks::settle(
        import,
        &mut tx,
        name,
        &mut item,
        crate::picks::Source {
            object: "bx_timeline_privacy_view",
            legacy,
            owner,
            privacy: &privacy,
            roles,
        },
    )
    .await?;
    upsert_item(&mut tx, &item).await?;
    crate::picks::write(&mut tx, item.id, &settled).await?;
    sqlx::query!(
        "INSERT INTO feed_posts (id, body_html, body_text) VALUES ($1, $2, $3)
         ON CONFLICT (id) DO UPDATE SET body_html = EXCLUDED.body_html, body_text = EXCLUDED.body_text
             WHERE (feed_posts.body_html, feed_posts.body_text)
                   IS DISTINCT FROM (EXCLUDED.body_html, EXCLUDED.body_text)",
        item.id.get(),
        clip(&body.html, 40_000),
        clip(&body.text, 10_000),
    )
    .execute(&mut *tx)
    .await?;
    if let Some(target) = &target {
        attachments::record(import, &mut tx, target, &plan).await?;
    }
    sqlx::query!(
        "UPDATE content_stats SET views = $2 WHERE content_id = $1 AND views < $2",
        item.id.get(),
        int(row, "views"),
    )
    .execute(&mut *tx)
    .await?;
    una_social::index_imported_text(&mut tx, import.state, item.id, &body.text).await?;
    if state == ContentState::Published && moderation == Moderation::Approved {
        let posted = Posted {
            object: item.id,
            actor: author_id,
            context,
        };
        posted_activity(import, &mut tx, row, &posted).await?;
    }
    tx.commit().await?;
    import.remember(Entity::FeedPost, legacy, item.id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// A post whose `posted` activity to write.
struct Posted {
    object: Id,
    actor: Id,
    context: Option<Id>,
}

async fn posted_activity(
    import: &mut Import<'_>,
    tx: &mut sqlx::PgConnection,
    row: &sqlx::mysql::MySqlRow,
    posted: &Posted,
) -> anyhow::Result<()> {
    let Posted {
        object,
        actor: author_id,
        context,
    } = *posted;
    let legacy = int(row, "id");
    let at = int(row, "date");
    let activity = Entity::FeedPostActivity.id(legacy, at);
    let inserted = sqlx::query!(
            r#"INSERT INTO activities (id, verb, actor_id, object_id, owner_id, context_id, pinned_at, sticky_at, promoted_at, created_at)
               VALUES ($1, 'posted', $2, $3, $4, $5, $6, $7, $8, COALESCE($9, now()))
               ON CONFLICT (object_id) WHERE verb = 'posted' DO NOTHING
               RETURNING id"#,
            activity.get(),
            author_id.get(),
            object.get(),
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
    Ok(())
}

/// The item a repost is of, or why there is none.
fn reposted(import: &Import<'_>, row: &sqlx::mysql::MySqlRow) -> Result<Id, &'static str> {
    let content = php::unserialize(text(row, "content").as_bytes()).map_err(|_| "unreadable")?;
    let original = content
        .get("object_id")
        .and_then(php::Value::as_i64)
        .unwrap_or(0);
    let kind = content
        .get("type")
        .and_then(php::Value::as_str)
        .unwrap_or_default();
    match kind.as_str() {
        "bx_posts" => import.id(Entity::Post, original),
        "bx_forum" => import.id(Entity::Discussion, original),
        "bx_events" => import.id(Entity::Event, original),
        POST => import.id(Entity::FeedPost, original),
        _ => None,
    }
    .ok_or("object_not_imported")
}

/// `gone` are the items and profiles deleted here.
async fn repost(
    import: &mut Import<'_>,
    row: &sqlx::mysql::MySqlRow,
    gone: &HashSet<Id>,
) -> anyhow::Result<()> {
    let name = Entity::Repost.name();
    import.report.counts(name).read += 1;
    let legacy = int(row, "id");
    let Some(actor) = import.id(Entity::Profile, int(row, "object_id")) else {
        import.report.skip(name, "no_actor");
        return Ok(());
    };
    let object = match reposted(import, row) {
        Ok(object) => object,
        Err(reason) => {
            import.report.skip(name, reason);
            return Ok(());
        }
    };
    if gone.contains(&object) || gone.contains(&actor) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(());
    }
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
