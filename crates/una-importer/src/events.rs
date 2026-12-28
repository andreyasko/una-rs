//! Events. UNA's event is a profile (`sys_profiles` of type `bx_events`,
//! its row in `bx_events_data`) with fans, a feed and members' roles;
//! una-rs's is an item, as a post is, with answers. So:
//!
//! - **The item.** `event_name`, `event_desc` (sanitized, its pictures
//!   brought as attachments, see `attachments`), `date_start` and
//!   `date_end` (UTC seconds; UNA writes an end equal to the start when
//!   none was given, which is none here) and `timezone` (an IANA name; UTC
//!   when empty, as UNA reads it). The place is UNA's location, as
//!   `bx_events_meta_locations` (or the `location` column) has it, in one
//!   line. UNA has no all-day flag, no online link and no capacity
//!   (`threshold` is a radius for checking in): none are set.
//! - **Who sees it.** `allow_view_to` as content's: public, members,
//!   friends, the author alone, or the group it was posted in (`-` and the
//!   group's profile id), never wider. A closed event (`c`) shows its card
//!   to all and the rest to its fans, a secret one (`s`) nothing to anyone
//!   but its fans; una-rs has no audience of an item's answerers, so both
//!   are the author's alone (`closed_made_private`, `secret_made_private`).
//! - **Its state.** `status` and `status_admin` as other content's, and the
//!   event profile's own status: a pending profile waits for a moderator,
//!   a suspended one is hidden.
//! - **Its pictures.** `cover` is the event's cover and `picture` its first
//!   attachment (both files of `bx_events_pics`, see `attachments`).
//! - **Fans** are answers: `going` (see `marks`, kind `event_rsvp`). One
//!   who asked to join an event that approves its members and wasn't let
//!   in is left out (`pending_in_una`); roles, invitations, questionnaires,
//!   sessions, tickets, check-ins and repeats are counted
//!   (`Report::not_imported`): an event repeating comes as its first time.
//! - **Comments, likes, reactions, scores, favorites and reports** come as
//!   every module's do (`content::comments`, `marks`); the event's `added`
//!   activity is its `posted` one (`timeline`).
//!
//! What names an event as a profile has no profile to name here: a follow
//! of it or a ban by it is counted (`event_profile`, `not_imported_module`),
//! and content posted in its context is kept to its author
//! (`event_context_made_private`), never shown wider than UNA showed it.
//!
//! An event follows UNA while it is as the importer wrote it: its time of
//! change (`content.updated_at`) is UNA's `changed` the importer wrote,
//! which it remembers. One someone edited, moderated or deleted here stays
//! as they left it, but never wider than UNA has it: what UNA narrows
//! since (who sees it, hidden, held back, rejected) is applied to it.
//!
//! `date_start` and `date_end` are UTC instants, which UNA shows in the
//! event's zone; its form made them with the zone's offset at the moment of
//! saving, so one saved in winter for summer is an hour off what was typed,
//! as UNA shows it too. They are brought as the instants UNA has.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_content::html::sanitize;
use una_content::{Audience, ContentState, Moderation};
use una_core::Id;

use crate::content::{Item, deleted_here, placement, read_row, remove_missing, upsert_item};
use crate::map::{self, Entity};
use crate::php;
use crate::source::{clip, int, missing_table, text, time};
use crate::{BATCH, Import};

/// An IANA zone name as una-rs's events take one.
fn timezone(raw: &str) -> Option<&str> {
    let zone = raw.trim();
    ((1..=64).contains(&zone.len())
        && zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-' | b'/')))
    .then_some(zone)
}

/// A place in one line from UNA's parts of it, the street first.
fn place(parts: [&str; 6]) -> Option<String> {
    let [street, number, city, state, zip, country] = parts.map(str::trim);
    let street = [street, number]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let region = [state, zip]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let line = [street.as_str(), city, region.as_str(), country]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let line = clip(&line, 300);
    (!line.is_empty()).then_some(line)
}

/// The places of a batch's events, from UNA's table of locations.
async fn locations(import: &Import<'_>, ids: &[i64]) -> anyhow::Result<HashMap<i64, String>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "SELECT object_id, street, street_number, city, state, zip, country
         FROM bx_events_meta_locations WHERE object_id IN ({})",
        vec!["?"; ids.len()].join(", ")
    );
    // Only placeholders are interpolated; the ids are bound.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in ids {
        query = query.bind(id);
    }
    let rows = match query.fetch_all(&import.source).await {
        Ok(rows) => rows,
        Err(e) if crate::source::missing(&e) => return Ok(HashMap::new()),
        Err(e) => return Err(e.into()),
    };
    Ok(rows
        .iter()
        .filter_map(|r| {
            let parts =
                ["street", "street_number", "city", "state", "zip", "country"].map(|c| text(r, c));
            Some((
                int(r, "object_id"),
                place(parts.each_ref().map(String::as_str))?,
            ))
        })
        .collect())
}

/// The place in the event's own `location` column: PHP's serialized parts.
fn serialized_place(raw: &str) -> Option<String> {
    let value = php::unserialize(raw.as_bytes()).ok()?;
    let part = |key: &str| {
        value
            .get(&format!("location_{key}"))
            .and_then(php::Value::as_str)
            .unwrap_or_default()
    };
    let parts = ["street", "street_number", "city", "state", "zip", "country"].map(part);
    place(parts.each_ref().map(String::as_str))
}

/// What the importer remembers of an event it wrote: UNA's time of change,
/// which the event's `updated_at` holds while nobody here changed it, and
/// who UNA let see it, in what state, as the importer last read them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct Written {
    changed: i64,
    #[serde(default)]
    audience: Option<Audience>,
    #[serde(default)]
    state: Option<ContentState>,
    #[serde(default)]
    moderation: Option<Moderation>,
}

async fn remembered(import: &Import<'_>, legacy: &[i64]) -> anyhow::Result<HashMap<i64, Written>> {
    Ok(sqlx::query!(
        "SELECT legacy_id, written FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        Entity::Event.name(),
        legacy,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .filter_map(|r| Some((r.legacy_id, serde_json::from_value(r.written?).ok()?)))
    .collect())
}

/// An event as una-rs holds it now: who sees it and its state.
type Now = (Audience, ContentState, Moderation);

/// The events among `ids` someone changed here, as they are: their time of
/// change isn't the one the importer wrote.
async fn changed_here(
    import: &Import<'_>,
    written: &HashMap<i64, Written>,
    ids: &[(i64, Id)],
) -> anyhow::Result<HashMap<Id, Now>> {
    let mine: Vec<(i64, i64)> = ids
        .iter()
        .filter_map(|(legacy, id)| Some((id.get(), written.get(legacy)?.changed)))
        .collect();
    if mine.is_empty() {
        return Ok(HashMap::new());
    }
    let (ids, at): (Vec<i64>, Vec<i64>) = mine.into_iter().unzip();
    Ok(sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.audience AS "audience: Audience", c.state AS "state: ContentState",
                  c.moderation AS "moderation: Moderation"
           FROM content c JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (id, at) ON c.id = u.id
           WHERE c.updated_at IS DISTINCT FROM COALESCE(to_timestamp(NULLIF(u.at, 0)), c.created_at)"#,
        &ids,
        &at,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| (r.id, (r.audience, r.state, r.moderation)))
    .collect())
}

/// What of UNA's narrowing to apply to an event changed here: where UNA
/// made it narrower since the importer last read it (`was`), and that is
/// narrower than it is here. Its text and times stay the member's; who
/// sees it, whether it is shown and whether it waits for a moderator never
/// stay wider than UNA has them.
fn narrowing(now: Now, una: Now, was: &Written) -> Option<Now> {
    let (audience, state, moderation) = now;
    let audience = if was.audience != Some(una.0) {
        map::narrower(audience, una.0)
    } else {
        audience
    };
    let state = if was.state != Some(una.1)
        && una.1 == ContentState::Hidden
        && !matches!(state, ContentState::Deleted | ContentState::Hidden)
    {
        ContentState::Hidden
    } else {
        state
    };
    let moderation = match una.2 {
        _ if was.moderation == Some(una.2) => moderation,
        Moderation::Rejected => Moderation::Rejected,
        Moderation::Pending if moderation == Moderation::Approved => Moderation::Pending,
        _ => moderation,
    };
    let narrowed = (audience, state, moderation);
    (narrowed != now).then_some(narrowed)
}

/// What a batch of events reads of una-rs before it writes.
struct Known {
    deleted: HashSet<Id>,
    written: HashMap<i64, Written>,
    changed: HashMap<Id, Now>,
    places: HashMap<i64, String>,
}

/// What a batch writes after its events.
#[derive(Default)]
struct Pending {
    remember: Vec<(i64, Id, Written)>,
    narrowed: Vec<(Id, Now)>,
    picked: Vec<(Id, una_content::Picks)>,
}

/// An event placed: whose it is, who sees it and in what state.
struct Placed {
    legacy: i64,
    id: Id,
    added: i64,
    author: Id,
    anonymous: bool,
    context: Option<Id>,
    privacy: String,
    audience: Audience,
    state: ContentState,
    moderation: Moderation,
    publish_at: Option<i64>,
    was: Option<Written>,
    now: Written,
}

pub(crate) async fn events(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Event.name();
    let since = import.mark("event:changed").await?;
    let mut newest = since;
    let mut after = 0_i64;
    loop {
        // A site without the events module.
        let Some(rows) = batch_rows(import, since, after).await? else {
            return Ok(());
        };
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let known = read_known(import, &rows).await?;
        let mut tx = import.state.db().rw().begin().await?;
        let mut pending = Pending::default();
        for row in &rows {
            import.report.counts(name).read += 1;
            newest = newest.max(int(row, "changed"));
            event(import, &mut tx, &known, &mut pending, row).await?;
        }
        write_pending(&mut tx, &pending).await?;
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("event:changed", newest).await?;
    remove_missing(import, Entity::Event, "SELECT id FROM bx_events_data").await
}

/// A batch of UNA's events changed since `since`; `None` when UNA has no
/// events module.
async fn batch_rows(
    import: &Import<'_>,
    since: i64,
    after: i64,
) -> anyhow::Result<Option<Vec<MySqlRow>>> {
    // The data row whole: an older UNA lacks some of its columns.
    match sqlx::query(
        "SELECT d.*, p.status AS una_profile_status
             FROM bx_events_data d LEFT JOIN sys_profiles p ON p.type = 'bx_events' AND p.content_id = d.id
             WHERE d.changed >= ? AND d.id > ? ORDER BY d.id LIMIT ?",
    )
    .bind(since)
    .bind(after)
    .bind(BATCH)
    .fetch_all(&import.source)
    .await
    {
        Ok(rows) => Ok(Some(rows)),
        Err(e) if missing_table(&e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

async fn read_known(import: &Import<'_>, rows: &[MySqlRow]) -> anyhow::Result<Known> {
    let known: Vec<(i64, Id)> = rows
        .iter()
        .map(|r| {
            (
                int(r, "id"),
                Entity::Event.id(int(r, "id"), int(r, "added")),
            )
        })
        .collect();
    let ids = rows.iter().map(|r| read_row(r, Entity::Event));
    let deleted = deleted_here(import, Entity::Event, ids).await?;
    let legacy: Vec<i64> = known.iter().map(|k| k.0).collect();
    let written = remembered(import, &legacy).await?;
    let changed = changed_here(import, &written, &known).await?;
    let places = locations(import, &legacy).await?;
    Ok(Known {
        deleted,
        written,
        changed,
        places,
    })
}

async fn event(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    known: &Known,
    pending: &mut Pending,
    row: &MySqlRow,
) -> anyhow::Result<()> {
    let Some(placed) = place_event(import, known, row) else {
        return Ok(());
    };
    if let Some(held) = known.changed.get(&placed.id) {
        return keep_changed(import, tx, pending, row, &placed, held).await;
    }
    write_event(import, tx, known, pending, row, placed).await
}

/// The event placed as UNA has it, or `None` when it is skipped.
fn place_event(import: &mut Import<'_>, known: &Known, row: &MySqlRow) -> Option<Placed> {
    let name = Entity::Event.name();
    let legacy = int(row, "id");
    let added = int(row, "added");
    let at_change = int(row, "changed");
    let id = Entity::Event.id(legacy, added);
    if known.deleted.contains(&id) {
        import.report.skip(name, "deleted_in_una_rs");
        return None;
    }
    let start = int(row, "date_start");
    if start <= 0 {
        import.report.skip(name, "no_date");
        return None;
    }
    let privacy = privacy(import, row);
    let (author, anonymous, context, audience) =
        placement(import, name, int(row, "author"), &privacy)?;
    let (state, publish_at, moderation) = una_state(import, row);
    let was = known.written.get(&legacy).copied();
    let now = Written {
        changed: at_change,
        audience: Some(audience),
        state: Some(state),
        moderation: Some(moderation),
    };
    Some(Placed {
        legacy,
        id,
        added,
        author,
        anonymous,
        context,
        privacy,
        audience,
        state,
        moderation,
        publish_at,
        was,
        now,
    })
}

/// Closed and secret events show themselves whole to their fans alone,
/// whom una-rs has no audience for.
fn privacy(import: &mut Import<'_>, row: &MySqlRow) -> String {
    let name = Entity::Event.name();
    let raw = text(row, "allow_view_to");
    match raw.trim() {
        "c" => {
            import.report.note(name, "closed_made_private");
            "2".to_owned()
        }
        "s" => {
            import.report.note(name, "secret_made_private");
            "2".to_owned()
        }
        _ => raw,
    }
}

/// The event's state, its time to publish and its moderation, with its
/// profile's status.
fn una_state(import: &mut Import<'_>, row: &MySqlRow) -> (ContentState, Option<i64>, Moderation) {
    let name = Entity::Event.name();
    let (mut state, publish_at) =
        map::content_state(&text(row, "status"), int(row, "published"), import.now);
    let mut moderation = map::moderation(&text(row, "status_admin"));
    match text(row, "una_profile_status").as_str() {
        "pending" if moderation == Moderation::Approved => {
            moderation = Moderation::Pending;
            import.report.note(name, "profile_pending");
        }
        "suspended" => {
            state = ContentState::Hidden;
            import.report.note(name, "profile_suspended");
        }
        _ => {}
    }
    (state, publish_at, moderation)
}

/// An event changed here: theirs now, but never wider than UNA has it.
async fn keep_changed(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    pending: &mut Pending,
    row: &MySqlRow,
    placed: &Placed,
    held: &Now,
) -> anyhow::Result<()> {
    let name = Entity::Event.name();
    let Placed { legacy, id, .. } = *placed;
    let mut now = placed.now;
    let was = placed.was.unwrap_or(now);
    let una = (placed.audience, placed.state, placed.moderation);
    if let Some(mut to) = narrowing(*held, una, &was) {
        // Members or anyone here, UNA's picks there: UNA's
        // picks, written with it; none left, its author's.
        if to.0 == Audience::Selected && held.0 != Audience::Selected {
            let source = crate::picks::Source {
                object: "bx_events_allow_view_to",
                legacy,
                owner: int(row, "author"),
                privacy: &placed.privacy,
                roles: true,
            };
            let (picks, _) = crate::picks::una_picks(import, tx, placed.author, source).await?;
            if picks.is_empty() {
                to.0 = Audience::Private;
            } else {
                pending.picked.push((id, picks));
            }
        }
        pending.narrowed.push((id, to));
        import.report.note(name, "narrowed_as_in_una");
    }
    now.changed = was.changed;
    if Some(now) != Some(was) {
        pending.remember.push((legacy, id, now));
    }
    import.report.counts(name).imported += 1;
    import.report.note(name, "changed_in_una_rs");
    Ok(())
}

async fn write_event(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    known: &Known,
    pending: &mut Pending,
    row: &MySqlRow,
    placed: Placed,
) -> anyhow::Result<()> {
    let name = Entity::Event.name();
    let Placed {
        legacy, id, now, ..
    } = placed;
    let item = Item {
        id,
        kind: "event",
        author: placed.author,
        anonymous: placed.anonymous,
        context: placed.context,
        audience: placed.audience,
        state: placed.state,
        moderation: placed.moderation,
        publish_at: placed.publish_at,
        published: int(row, "published"),
        featured: int(row, "featured"),
        comments_enabled: true,
        added: placed.added,
        changed: now.changed,
        allowed_roles: None,
        selected_roles: Vec::new(),
    };
    let mut item = item;
    let settled = crate::picks::settle(
        import,
        tx,
        name,
        &mut item,
        crate::picks::Source {
            object: "bx_events_allow_view_to",
            legacy,
            owner: int(row, "author"),
            privacy: &placed.privacy,
            roles: true,
        },
    )
    .await?;
    upsert_item(tx, &item).await?;
    crate::picks::write(tx, item.id, &settled).await?;
    write_details(import, tx, known, row, legacy, id).await?;
    if placed.was != Some(now) {
        pending.remember.push((legacy, id, now));
    }
    import.remember(Entity::Event, legacy, id);
    import.report.counts(name).imported += 1;
    Ok(())
}

/// The event's own row, its views and its text for search.
async fn write_details(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    known: &Known,
    row: &MySqlRow,
    legacy: i64,
    id: Id,
) -> anyhow::Result<()> {
    let name = Entity::Event.name();
    let start = int(row, "date_start");
    let body = sanitize(&text(row, "event_desc"));
    let title = clip(text(row, "event_name").trim(), 200);
    let title = if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title
    };
    let summary = body.excerpt(280);
    let end = int(row, "date_end");
    let zone = text(row, "timezone");
    let tz = match timezone(&zone) {
        Some(zone) => zone.to_owned(),
        None => {
            if !zone.trim().is_empty() {
                import.report.note(name, "timezone_made_utc");
            }
            "UTC".to_owned()
        }
    };
    let location = known
        .places
        .get(&legacy)
        .cloned()
        .or_else(|| serialized_place(&text(row, "location")));
    sqlx::query!(
                "INSERT INTO events (id, title, summary, body_html, body_text, starts_at, ends_at, timezone, location)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                 ON CONFLICT (id) DO UPDATE SET title = EXCLUDED.title, summary = EXCLUDED.summary,
                     body_html = EXCLUDED.body_html, body_text = EXCLUDED.body_text,
                     starts_at = EXCLUDED.starts_at, ends_at = EXCLUDED.ends_at,
                     timezone = EXCLUDED.timezone, location = EXCLUDED.location
                 WHERE (events.title, events.summary, events.body_html, events.body_text, events.starts_at,
                        events.ends_at, events.timezone, events.location)
                       IS DISTINCT FROM
                       (EXCLUDED.title, EXCLUDED.summary, EXCLUDED.body_html, EXCLUDED.body_text,
                        EXCLUDED.starts_at, EXCLUDED.ends_at, EXCLUDED.timezone, EXCLUDED.location)",
                id.get(),
                title,
                summary,
                clip(&body.html, 200_000),
                body.text,
                time(start),
                (end > start).then(|| time(end)).flatten(),
                tz,
                location,
            )
            .execute(&mut *tx)
            .await?;
    sqlx::query!(
        "UPDATE content_stats SET views = $2 WHERE content_id = $1 AND views < $2",
        id.get(),
        int(row, "views"),
    )
    .execute(&mut *tx)
    .await?;
    let mut document = format!("{title}\n{summary}");
    if let Some(location) = &location {
        document.push('\n');
        document.push_str(location);
    }
    document.push('\n');
    document.push_str(&body.text);
    una_social::index_imported_text(tx, import.state, id, &document).await?;
    Ok(())
}

async fn write_pending(tx: &mut PgConnection, pending: &Pending) -> anyhow::Result<()> {
    let name = Entity::Event.name();
    let Pending {
        remember,
        narrowed,
        picked,
    } = pending;
    // What UNA narrowed of events changed here, leaving their time of
    // change: they stay their members'.
    if !narrowed.is_empty() {
        let ids: Vec<i64> = narrowed.iter().map(|n| n.0.get()).collect();
        let audiences: Vec<Audience> = narrowed.iter().map(|n| n.1.0).collect();
        let states: Vec<ContentState> = narrowed.iter().map(|n| n.1.1).collect();
        let moderations: Vec<Moderation> = narrowed.iter().map(|n| n.1.2).collect();
        sqlx::query!(
                "UPDATE content c SET audience = u.audience, state = u.state, moderation = u.moderation,
                     selected_roles = CASE WHEN u.audience = 'selected' THEN c.selected_roles ELSE '{}' END
                 FROM UNNEST($1::bigint[], $2::audience[], $3::content_state[], $4::moderation_state[])
                     AS u (id, audience, state, moderation)
                 WHERE c.id = u.id",
                &ids,
                &audiences as &[Audience],
                &states as &[ContentState],
                &moderations as &[Moderation],
            )
            .execute(&mut *tx)
            .await?;
    }
    // The picks of events narrowed to UNA's.
    for (id, picks) in picked {
        sqlx::query!(
            "UPDATE content SET selected_roles = $2 WHERE id = $1",
            id.get(),
            &picks.roles,
        )
        .execute(&mut *tx)
        .await?;
        una_content::set_picked_profiles(&mut *tx, *id, &picks.profiles).await?;
    }
    // Remembered with the rows, so the two never disagree.
    if !remember.is_empty() {
        let legacy: Vec<i64> = remember.iter().map(|r| r.0).collect();
        let ids: Vec<i64> = remember.iter().map(|r| r.1.get()).collect();
        let written: Vec<String> = remember
            .iter()
            .map(|r| serde_json::to_string(&r.2))
            .collect::<Result<_, _>>()?;
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id, written)
                 SELECT $1, u.legacy, u.id, u.written::jsonb
                 FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (legacy, id, written)
                 ON CONFLICT (entity, legacy_id) DO UPDATE
                     SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
            name,
            &legacy,
            &ids,
            &written,
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_read_as_one_line() {
        assert_eq!(
            place(["Pier Road", "4", "Porthleven", "", "TR13", "GB"]).as_deref(),
            Some("Pier Road 4, Porthleven, TR13, GB")
        );
        assert_eq!(place(["", "", "", "", "", ""]), None);
        let serialized = r#"a:3:{s:13:"location_city";s:5:"Brest";s:16:"location_country";s:2:"FR";s:12:"location_lat";s:2:"48";}"#;
        assert_eq!(serialized_place(serialized).as_deref(), Some("Brest, FR"));
        assert_eq!(serialized_place(""), None);
    }

    #[test]
    fn zones_are_names() {
        assert_eq!(timezone(" Europe/Berlin "), Some("Europe/Berlin"));
        assert_eq!(timezone("UTC"), Some("UTC"));
        assert_eq!(timezone(""), None);
        assert_eq!(timezone("Mars/Olympus Mons"), None);
    }
}
