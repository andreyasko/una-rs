//! Items UNA kept to specific friends or membership levels: its privacy
//! groups 6 and 9, which are the audience `selected` here.
//!
//! UNA keeps the picks of an item in `sys_privacy_groups_custom` (one row
//! per author, item and privacy object, `content_id` 0 for one not saved
//! yet), with the people in `sys_privacy_groups_custom_members` and the
//! levels in `sys_privacy_groups_custom_memberships`. A picked friend sees
//! the item while they are still friends (`checkFriendsSelectedByObject`);
//! a member of a picked level sees it as such
//! (`checkMembershipsSelectedByObject`). So here:
//!
//! - people who were imported and are the author's friends here are
//!   picked, the others left out (`picks_narrowed`);
//! - levels are roles, as `map::level_roles` makes them, never wider: a
//!   level with no role here drops out, and so do the roles given by
//!   standing (`una_content::UNPICKABLE_ROLES`): UNA's standard level,
//!   which is `member` here, would reach levels UNA may have left out, so
//!   only the other picked levels stay;
//! - nothing left: the item is its author's (`privacy_made_private`).
//!
//! What was written is remembered (`import_picks`). A later run follows
//! UNA while the item's audience and picks are as written, and leaves a
//! member's change here alone (`audience_changed_in_una_rs`). Items
//! imported before as private, for want of picks, get them on the next run
//! that reads them: `--full` reads every item.
//!
//! An item is read once per run that reads it, with three small queries of
//! UNA's for one with these groups only.

use std::collections::BTreeSet;

use sqlx::{PgConnection, Row};
use una_content::{Audience, Picks};
use una_core::Id;

use crate::Import;
use crate::content::Item;
use crate::map::{self, Entity, Privacy};
use crate::source::missing;

/// Where UNA keeps an item's picks: its privacy object, the item's id,
/// and the profile its `table_field_author` names (the author; for a
/// timeline event, the timeline's owner).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Source<'a> {
    pub(crate) object: &'static str,
    pub(crate) legacy: i64,
    pub(crate) owner: i64,
    /// UNA's privacy of the item, as read.
    pub(crate) privacy: &'a str,
    /// Whether picked roles may stay: not under a timeline owner whose
    /// profile only its friends or followers may see.
    pub(crate) roles: bool,
}

/// What to write of an item's audience and picks after [`settle`].
#[derive(Debug)]
pub(crate) enum Settled {
    /// Not an item of picks, now or before: written as any other.
    Untouched,
    /// Follows UNA: these picks, remembered (or forgotten, with `None`).
    Write(Picks, Option<Audience>),
    /// A member changed it here: left as it is.
    Held,
}

#[derive(Debug, PartialEq)]
struct Shared {
    audience: Audience,
    profiles: Vec<i64>,
    roles: Vec<String>,
}

/// Sets `item`'s audience and picked roles to what is to be written, and
/// says what to write of its picked profiles once the row is in
/// ([`write`]).
pub(crate) async fn settle(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    entity: &'static str,
    item: &mut Item,
    una: Source<'_>,
) -> anyhow::Result<Settled> {
    let picked =
        item.audience == Audience::Selected && map::privacy(una.privacy) == Privacy::Picked;
    let record = sqlx::query!(
        r#"SELECT audience AS "audience: Audience", profiles, roles FROM import_picks WHERE content_id = $1"#,
        item.id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| Shared {
        audience: r.audience,
        profiles: r.profiles,
        roles: r.roles,
    });
    if !picked && record.is_none() {
        return Ok(Settled::Untouched);
    }
    let here = sqlx::query!(
        r#"SELECT c.audience AS "audience: Audience", c.selected_roles,
                  ARRAY(SELECT p.profile_id FROM content_picks p WHERE p.content_id = c.id
                        ORDER BY p.profile_id) AS "profiles!"
           FROM content c WHERE c.id = $1"#,
        item.id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?
    .map(|r| Shared {
        audience: r.audience,
        profiles: r.profiles,
        roles: r.selected_roles,
    });
    // A member's change since the importer wrote it stays theirs.
    if let (Some(here), Some(record)) = (&here, &record)
        && here != record
    {
        import.report.note(entity, "audience_changed_in_una_rs");
        item.audience = here.audience;
        item.selected_roles = here.roles.clone();
        return Ok(Settled::Held);
    }
    if !picked {
        // UNA moved it off its picks: as UNA has it, and forgotten.
        item.selected_roles = Vec::new();
        return Ok(Settled::Write(Picks::default(), None));
    }
    let (picks, narrowed) = una_picks(import, conn, item.author, una).await?;
    if picks.is_empty() {
        import.report.note(entity, "privacy_made_private");
        item.audience = Audience::Private;
    } else if narrowed {
        import.report.note(entity, "picks_narrowed");
    }
    item.selected_roles = picks.roles.clone();
    Ok(Settled::Write(picks, Some(item.audience)))
}

/// Writes what [`settle`] decided, once the item's row is in.
pub(crate) async fn write(
    conn: &mut PgConnection,
    id: Id,
    settled: &Settled,
) -> anyhow::Result<()> {
    let Settled::Write(picks, remembered) = settled else {
        return Ok(());
    };
    una_content::set_picked_profiles(&mut *conn, id, &picks.profiles).await?;
    // Imported picks announce nothing, as imported items don't.
    match remembered {
        Some(audience) => {
            let profiles: Vec<i64> = picks.profiles.iter().map(|p| p.get()).collect();
            sqlx::query!(
                "INSERT INTO import_picks (content_id, audience, profiles, roles) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (content_id) DO UPDATE SET audience = EXCLUDED.audience,
                     profiles = EXCLUDED.profiles, roles = EXCLUDED.roles
                 WHERE (import_picks.audience, import_picks.profiles, import_picks.roles)
                       IS DISTINCT FROM (EXCLUDED.audience, EXCLUDED.profiles, EXCLUDED.roles)",
                id.get(),
                *audience as Audience,
                &profiles,
                &picks.roles,
            )
            .execute(&mut *conn)
            .await?;
        }
        None => {
            sqlx::query!("DELETE FROM import_picks WHERE content_id = $1", id.get())
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

/// UNA's picks of the item as picks here, never wider, and whether any
/// were left out.
pub(crate) async fn una_picks(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    author: Id,
    una: Source<'_>,
) -> anyhow::Result<(Picks, bool)> {
    let group: i64 = una.privacy.trim().parse().unwrap_or(0);
    // The item's own picks, else those not saved with an item yet, as UNA
    // reads them.
    let custom = match sqlx::query(
        "SELECT id FROM sys_privacy_groups_custom
         WHERE profile_id = ? AND object = ? AND group_id = ? AND content_id IN (?, 0)
         ORDER BY content_id DESC LIMIT 1",
    )
    .bind(una.owner)
    .bind(una.object)
    .bind(group)
    .bind(una.legacy)
    .fetch_optional(&import.source)
    .await
    {
        Ok(row) => row.map(|r| crate::source::int(&r, "id")),
        Err(e) if missing(&e) => None,
        Err(e) => return Err(e.into()),
    };
    let Some(custom) = custom else {
        return Ok((Picks::default(), false));
    };
    let (table, column) = if group == 6 {
        ("sys_privacy_groups_custom_members", "member_id")
    } else {
        ("sys_privacy_groups_custom_memberships", "membership_id")
    };
    // Only the table and column names above are interpolated.
    let sql = format!("SELECT {column} AS item FROM {table} WHERE group_id = ?");
    let items: Vec<i64> = match sqlx::query(sqlx::AssertSqlSafe(sql))
        .bind(custom)
        .fetch_all(&import.source)
        .await
    {
        Ok(rows) => rows
            .iter()
            .map(|r| {
                r.try_get::<i64, _>("item")
                    .or_else(|_| r.try_get::<i32, _>("item").map(i64::from))
            })
            .collect::<Result<_, _>>()?,
        Err(e) if missing(&e) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    if group == 6 {
        let ids: Vec<i64> = items
            .iter()
            .filter_map(|m| import.id(Entity::Profile, *m))
            .map(Id::get)
            .collect();
        let friends: Vec<Id> = sqlx::query_scalar!(
            r#"SELECT CASE WHEN a_id = $1 THEN b_id ELSE a_id END AS "id!: Id" FROM friendships
               WHERE (a_id = $1 AND b_id = ANY($2)) OR (b_id = $1 AND a_id = ANY($2))"#,
            author.get(),
            &ids,
        )
        .fetch_all(&mut *conn)
        .await?;
        let narrowed = friends.len() != items.len();
        Ok((Picks::new(friends, Vec::new()), narrowed))
    } else {
        let levels = levels(import).await?;
        let mask = items
            .iter()
            .filter(|l| (1..=31).contains(*l))
            .fold(0_i64, |m, l| m | (1 << (l - 1)));
        let (roles, narrowed) = map::level_roles(mask, &levels);
        let mut kept: BTreeSet<String> = roles.unwrap_or_default().into_iter().collect();
        // `level_roles` leaves admins what no role is left for; admins
        // see everything anyway.
        let fallback = narrowed && kept.len() == 1 && kept.contains("admin");
        if fallback {
            kept.clear();
        }
        // Roles given by standing can't be picked here: UNA's standard
        // level is `member`, which would reach every member in good
        // standing, premium members and staff too, some of whom UNA may
        // have left out by their own level. The other picked levels stay;
        // with none, the item is its author's.
        let before = kept.len();
        kept.retain(|r| !una_content::UNPICKABLE_ROLES.contains(&r.as_str()));
        let dropped = kept.len() != before;
        if !una.roles {
            kept.clear();
        }
        let narrowed = narrowed || dropped || !una.roles;
        Ok((Picks::new(Vec::new(), kept.into_iter().collect()), narrowed))
    }
}

/// UNA's membership levels, read once a run.
async fn levels(import: &mut Import<'_>) -> anyhow::Result<Vec<i64>> {
    if let Some(levels) = &import.una_levels {
        return Ok(levels.clone());
    }
    let levels = crate::layout::acl_levels(import).await?;
    import.una_levels = Some(levels.clone());
    Ok(levels)
}
