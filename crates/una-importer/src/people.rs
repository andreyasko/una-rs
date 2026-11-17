//! Accounts, profiles, roles, the social graph and group membership.

use std::collections::{HashMap, HashSet};

use una_content::html::sanitize;
use una_core::Id;

use crate::map::{self, Entity};
use crate::source::{clip, int, text, time};
use crate::{BATCH, Import};

pub(crate) async fn accounts(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Account.name();
    let languages: HashMap<i64, String> =
        sqlx::query("SELECT ID, Name FROM sys_localization_languages")
            .fetch_all(&import.source)
            .await?
            .iter()
            .map(|r| (int(r, "ID"), text(r, "Name")))
            .collect();
    let since = import.mark("account:changed").await?;
    let mut after = 0_i64;
    let mut newest = since;
    loop {
        let rows = sqlx::query(
            "SELECT id, email, email_confirmed, receive_updates, receive_news, password, salt, role, lang_id,
                    added, changed, logged, locked
             FROM sys_accounts WHERE changed >= ? AND id > ? ORDER BY id LIMIT ?",
        )
        .bind(since)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut tx = import.state.db().rw().begin().await?;
        // The accounts' email switches as they are, and what the importer
        // last wrote of each.
        let ids: Vec<i64> = rows
            .iter()
            .map(|r| Entity::Account.id(int(r, "id"), int(r, "added")).get())
            .collect();
        let held: HashMap<i64, (Switches, Remembered)> = sqlx::query!(
            "SELECT a.id, a.email_notifications, a.email_news, i.written
             FROM accounts a LEFT JOIN import_ids i ON i.entity = $2 AND i.id = a.id
             WHERE a.id = ANY($1)",
            &ids,
            name,
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|r| {
            let remembered = r
                .written
                .and_then(|w| serde_json::from_value(w).ok())
                .unwrap_or_default();
            let switches = Switches {
                notifications: r.email_notifications,
                news: r.email_news,
            };
            (r.id, (switches, remembered))
        })
        .collect();
        let mut remember: Vec<(i64, i64, Remembered)> = Vec::new();
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "id");
            let email = text(row, "email").trim().to_lowercase();
            newest = newest.max(int(row, "changed"));
            if !email.contains('@') {
                import.report.skip(name, "no_email");
                continue;
            }
            let added = int(row, "added");
            let id = Entity::Account.id(legacy, added);
            let taken = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM accounts WHERE email = $1::text::citext AND id <> $2) AS "e!""#,
                email,
                id.get()
            )
            .fetch_one(&mut *tx)
            .await?;
            if taken {
                import.report.skip(name, "email_taken");
                continue;
            }
            let password = text(row, "password");
            let salt = text(row, "salt");
            let hash = (!password.is_empty()).then(|| format!("una-legacy${salt}${password}"));
            let locale = languages
                .get(&int(row, "lang_id"))
                .cloned()
                .unwrap_or_else(|| "en".into());
            let status = if int(row, "locked") != 0 {
                "suspended"
            } else {
                "active"
            };
            // UNA's `receive_updates` and `receive_news` are the account's
            // switches for notification emails and the site's news. Unlike
            // the rest of the row, which is UNA's on every run that reads
            // the account, a switch follows UNA only while it is as the
            // importer left it: someone who unsubscribes in una-rs stays
            // unsubscribed. A run that finds the account as it is writes
            // nothing.
            let (was, remembered) = match held.get(&id.get()) {
                Some((was, remembered)) => (Some(*was), *remembered),
                None => (None, Remembered::default()),
            };
            let (notifications, wrote_notifications) = switch(
                int(row, "receive_updates") != 0,
                was.map(|w| w.notifications),
                remembered.email_notifications,
                true,
            );
            let (news, wrote_news) = switch(
                int(row, "receive_news") != 0,
                was.map(|w| w.news),
                remembered.email_news,
                false,
            );
            let now = Remembered {
                email_notifications: wrote_notifications,
                email_news: wrote_news,
            };
            if now != remembered {
                remember.push((legacy, id.get(), now));
            }
            sqlx::query!(
                "INSERT INTO accounts (id, email, email_verified_at, password_hash, status, locale, last_login_at,
                                       email_notifications, email_news, created_at, updated_at)
                 VALUES ($1, $2::text::citext, $3, $4, $5::text::account_status, $6, $7, $8, $9,
                         COALESCE($10, now()), COALESCE($11, now()))
                 ON CONFLICT (id) DO UPDATE SET
                     email = EXCLUDED.email, email_verified_at = EXCLUDED.email_verified_at,
                     -- Keep a password set in una-rs; refresh one still in UNA's format.
                     password_hash = CASE WHEN accounts.password_hash IS NULL OR accounts.password_hash LIKE 'una-legacy$%'
                                          THEN EXCLUDED.password_hash ELSE accounts.password_hash END,
                     status = EXCLUDED.status, locale = EXCLUDED.locale,
                     last_login_at = GREATEST(accounts.last_login_at, EXCLUDED.last_login_at),
                     email_notifications = EXCLUDED.email_notifications, email_news = EXCLUDED.email_news,
                     updated_at = EXCLUDED.updated_at
                 WHERE (accounts.email, accounts.email_verified_at, accounts.status, accounts.locale,
                        accounts.email_notifications, accounts.email_news, accounts.updated_at)
                       IS DISTINCT FROM
                       (EXCLUDED.email, EXCLUDED.email_verified_at, EXCLUDED.status, EXCLUDED.locale,
                        EXCLUDED.email_notifications, EXCLUDED.email_news, EXCLUDED.updated_at)
                    OR accounts.last_login_at IS DISTINCT FROM GREATEST(accounts.last_login_at, EXCLUDED.last_login_at)
                    OR ((accounts.password_hash IS NULL OR accounts.password_hash LIKE 'una-legacy$%')
                        AND accounts.password_hash IS DISTINCT FROM EXCLUDED.password_hash)",
                id.get(),
                email,
                (int(row, "email_confirmed") != 0).then_some(time(added)).flatten(),
                hash,
                status,
                clip(&locale, 10),
                time(int(row, "logged")),
                notifications,
                news,
                time(added),
                time(int(row, "changed")),
            )
            .execute(&mut *tx)
            .await?;
            if int(row, "role") & 2 != 0 {
                grant(&mut tx, id, "admin", None).await?;
            }
            import.remember(Entity::Account, legacy, id);
            import.report.counts(name).imported += 1;
        }
        if !remember.is_empty() {
            let legacy: Vec<i64> = remember.iter().map(|r| r.0).collect();
            let ids: Vec<i64> = remember.iter().map(|r| r.1).collect();
            let written: Vec<String> = remember
                .iter()
                .map(|r| serde_json::to_string(&r.2))
                .collect::<Result<_, _>>()?;
            sqlx::query!(
                "INSERT INTO import_ids (entity, legacy_id, id, written)
                 SELECT $1, u.legacy, u.id, u.written::jsonb
                 FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (legacy, id, written)
                 ON CONFLICT (entity, legacy_id) DO UPDATE SET written = EXCLUDED.written",
                name,
                &legacy,
                &ids,
                &written,
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("account:changed", newest).await?;
    if import.full {
        let source: HashSet<i64> =
            sqlx::query_scalar::<_, i64>("SELECT CAST(id AS SIGNED) FROM sys_accounts")
                .fetch_all(&import.source)
                .await?
                .into_iter()
                .collect();
        let gone: Vec<(i64, Id)> = import
            .legacy_ids(Entity::Account)
            .into_iter()
            .filter(|(legacy, _)| !source.contains(legacy))
            .collect();
        let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
        sqlx::query!(
            "UPDATE accounts SET status = 'deleted', updated_at = now() WHERE id = ANY($1)",
            &ids
        )
        .execute(import.state.db().rw())
        .await?;
        import.report.counts(name).removed += gone.len() as u64;
        let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
        import.forget(Entity::Account, &legacy).await?;
    }
    Ok(())
}

/// An account's email switches: notification emails and the site's news.
#[derive(Debug, Clone, Copy)]
struct Switches {
    notifications: bool,
    news: bool,
}

/// What the importer last wrote of an account's switches
/// (`import_ids.written`); nothing for an account imported before they
/// were.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Remembered {
    email_notifications: Option<bool>,
    email_news: Option<bool>,
}

/// What a switch becomes, and what the importer then remembers having
/// written. `source` is UNA's, `current` the account's (none for a new
/// account), `written` what was last written and `default` the column's.
/// It follows UNA while it still is what the importer wrote; one never
/// written, of an account imported before the switches were, while it
/// still is what the column made it. Otherwise someone changed it here,
/// and it stays.
fn switch(
    source: bool,
    current: Option<bool>,
    written: Option<bool>,
    default: bool,
) -> (bool, Option<bool>) {
    match current {
        Some(current) if current != written.unwrap_or(default) => (current, written),
        _ => (source, Some(source)),
    }
}

async fn grant(
    conn: &mut sqlx::PgConnection,
    account: Id,
    role: &str,
    expires: Option<chrono::DateTime<chrono::Utc>>,
) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO account_roles (account_id, role, expires_at) VALUES ($1, $2, $3)
         ON CONFLICT (account_id, role) DO UPDATE SET expires_at = EXCLUDED.expires_at",
        account.get(),
        role,
        expires,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Person, organization and group profiles, with groups' settings.
pub(crate) async fn profiles(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Profile.name();
    let links: HashMap<(String, i64), String> = sqlx::query(
        "SELECT module, param_value, uri FROM sys_seo_links
         WHERE module IN ('bx_persons', 'bx_organizations', 'bx_groups') AND param_name = 'id'",
    )
    .fetch_all(&import.source)
    .await
    .unwrap_or_default()
    .iter()
    .map(|r| {
        let id = text(r, "param_value").parse().unwrap_or(0);
        ((text(r, "module"), id), text(r, "uri"))
    })
    .collect();
    // Every profile's account, for roles; groups' visibility, for content.
    for row in sqlx::query("SELECT id, account_id FROM sys_profiles")
        .fetch_all(&import.source)
        .await?
    {
        import
            .profile_accounts
            .insert(int(&row, "id"), int(&row, "account_id"));
    }
    for row in sqlx::query(
        "SELECT p.id, d.allow_view_to FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
         WHERE p.type = 'bx_groups'",
    )
    .fetch_all(&import.source)
    .await?
    {
        import.groups.insert(
            int(&row, "id"),
            map::group_visibility(&text(&row, "allow_view_to")),
        );
    }

    for (module, kind, sql) in [
        (
            "bx_persons",
            "person",
            "SELECT p.id, p.account_id, p.status, p.content_id, d.fullname AS name, d.description AS about,
                    d.added, d.changed, '' AS allow_view_to, 0 AS join_confirmation
             FROM sys_profiles p JOIN bx_persons_data d ON d.id = p.content_id
             WHERE p.type = 'bx_persons' AND p.id > ? ORDER BY p.id LIMIT ?",
        ),
        (
            "bx_organizations",
            "organization",
            "SELECT p.id, p.account_id, p.status, p.content_id, d.org_name AS name, d.org_desc AS about,
                    d.added, d.changed, '' AS allow_view_to, 0 AS join_confirmation
             FROM sys_profiles p JOIN bx_organizations_data d ON d.id = p.content_id
             WHERE p.type = 'bx_organizations' AND p.id > ? ORDER BY p.id LIMIT ?",
        ),
        (
            "bx_groups",
            "group",
            "SELECT p.id, p.account_id, p.status, p.content_id, d.group_name AS name, d.group_desc AS about,
                    d.added, d.changed, d.allow_view_to, d.join_confirmation
             FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
             WHERE p.type = 'bx_groups' AND p.id > ? ORDER BY p.id LIMIT ?",
        ),
    ] {
        let mut after = 0_i64;
        loop {
            let rows = sqlx::query(sql)
                .bind(after)
                .bind(BATCH)
                .fetch_all(&import.source)
                .await?;
            let Some(last) = rows.last().map(|r| int(r, "id")) else {
                break;
            };
            after = last;
            let mut tx = import.state.db().rw().begin().await?;
            for row in &rows {
                import.report.counts(name).read += 1;
                let legacy = int(row, "id");
                let Some(account) = import.id(Entity::Account, int(row, "account_id")) else {
                    import.report.skip(name, "no_account");
                    continue;
                };
                let added = int(row, "added");
                let id = Entity::Profile.id(legacy, added);
                let display = clip(text(row, "name").trim(), 100);
                let display = if display.is_empty() {
                    format!("Member {legacy}")
                } else {
                    display
                };
                let about = clip(sanitize(&text(row, "about")).text.trim(), 5_000);
                let handle = links
                    .get(&(module.to_owned(), int(row, "content_id")))
                    .and_then(|uri| map::handle(uri));
                let status = match text(row, "status").as_str() {
                    "pending" => "pending",
                    "suspended" => "suspended",
                    _ => "active",
                };
                sqlx::query!(
                    "INSERT INTO profiles (id, account_id, kind, handle, display_name, about, status, created_at, updated_at)
                     VALUES ($1, $2, $3::text::profile_kind,
                             CASE WHEN EXISTS (SELECT 1 FROM profiles WHERE handle = $4::text::citext AND id <> $1)
                                  THEN NULL ELSE $4::text::citext END,
                             $5, $6, $7::text::profile_status, COALESCE($8, now()), COALESCE($9, now()))
                     ON CONFLICT (id) DO UPDATE SET
                         display_name = EXCLUDED.display_name, about = EXCLUDED.about, status = EXCLUDED.status,
                         handle = COALESCE(profiles.handle, EXCLUDED.handle), updated_at = EXCLUDED.updated_at",
                    id.get(),
                    account.get(),
                    kind,
                    handle,
                    display,
                    about,
                    status,
                    time(added),
                    time(int(row, "changed")),
                )
                .execute(&mut *tx)
                .await?;
                if kind == "group" {
                    let visibility = map::group_visibility(&text(row, "allow_view_to"));
                    let join = if int(row, "join_confirmation") != 0 {
                        "approval"
                    } else {
                        "open"
                    };
                    sqlx::query!(
                        "INSERT INTO groups (id, visibility, join_policy, created_at)
                         VALUES ($1, $2::text::group_visibility, $3::text::group_join_policy, COALESCE($4, now()))
                         ON CONFLICT (id) DO UPDATE SET visibility = EXCLUDED.visibility, join_policy = EXCLUDED.join_policy",
                        id.get(),
                        visibility,
                        join,
                        time(added),
                    )
                    .execute(&mut *tx)
                    .await?;
                }
                import.remember(Entity::Profile, legacy, id);
                import.report.counts(name).imported += 1;
            }
            tx.commit().await?;
            import.flush().await?;
        }
    }
    if import.full {
        let source: HashSet<i64> = import.profile_accounts.keys().copied().collect();
        let gone: Vec<(i64, Id)> = import
            .legacy_ids(Entity::Profile)
            .into_iter()
            .filter(|(legacy, _)| !source.contains(legacy))
            .collect();
        let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
        sqlx::query!(
            "UPDATE profiles SET status = 'suspended', updated_at = now() WHERE id = ANY($1)",
            &ids
        )
        .execute(import.state.db().rw())
        .await?;
        import.report.counts(name).removed += gone.len() as u64;
        let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
        import.forget(Entity::Profile, &legacy).await?;
    }
    Ok(())
}

/// Membership levels become account roles. UNA gave levels to profiles;
/// una-rs gives roles to accounts, so an account gets every role any of
/// its profiles had.
pub(crate) async fn roles(import: &mut Import<'_>) -> anyhow::Result<()> {
    let rows = sqlx::query(
        "SELECT IDMember, IDLevel, UNIX_TIMESTAMP(DateExpires) AS expires FROM sys_acl_levels_members
         WHERE DateExpires IS NULL OR DateExpires > NOW() OR UNIX_TIMESTAMP(DateExpires) = 0",
    )
    .fetch_all(&import.source)
    .await
    .unwrap_or_default();
    let mut tx = import.state.db().rw().begin().await?;
    for row in &rows {
        let level = int(row, "IDLevel");
        let Some(account) = import
            .profile_accounts
            .get(&int(row, "IDMember"))
            .and_then(|a| import.id(Entity::Account, *a))
        else {
            continue;
        };
        if level == 6 {
            sqlx::query!(
                "UPDATE accounts SET status = 'suspended' WHERE id = $1",
                account.get()
            )
            .execute(&mut *tx)
            .await?;
        } else if let Some(role) = map::level_role(level) {
            grant(&mut tx, account, role, time(int(row, "expires"))).await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Follows and friendships; their counters are recomputed afterwards.
pub(crate) async fn graph(import: &mut Import<'_>) -> anyhow::Result<()> {
    let since = import.mark("follow:id").await?;
    let mut after = since;
    loop {
        let rows = sqlx::query(
            "SELECT id, initiator, content, added FROM sys_profiles_conn_subscriptions WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts("follow").read += 1;
            let (Some(a), Some(b)) = (
                import.id(Entity::Profile, int(row, "initiator")),
                import.id(Entity::Profile, int(row, "content")),
            ) else {
                import.report.skip("follow", "no_profile");
                continue;
            };
            if a == b {
                continue;
            }
            sqlx::query!(
                "INSERT INTO follows (follower_id, followee_id, created_at) VALUES ($1, $2, COALESCE($3, now()))
                 ON CONFLICT DO NOTHING",
                a.get(),
                b.get(),
                time(int(row, "added")),
            )
            .execute(&mut *tx)
            .await?;
            import.report.counts("follow").imported += 1;
        }
        tx.commit().await?;
    }
    import.set_mark("follow:id", after).await?;

    let since = import.mark("friend:id").await?;
    let mut after = since;
    loop {
        let rows = sqlx::query(
            "SELECT id, initiator, content, mutual, added FROM sys_profiles_conn_friends WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let mut tx = import.state.db().rw().begin().await?;
        for row in &rows {
            import.report.counts("friend").read += 1;
            let (Some(a), Some(b)) = (
                import.id(Entity::Profile, int(row, "initiator")),
                import.id(Entity::Profile, int(row, "content")),
            ) else {
                import.report.skip("friend", "no_profile");
                continue;
            };
            if a == b {
                continue;
            }
            let at = time(int(row, "added"));
            if int(row, "mutual") != 0 {
                sqlx::query!(
                    "INSERT INTO friendships (a_id, b_id, created_at) VALUES (LEAST($1::bigint, $2::bigint), GREATEST($1::bigint, $2::bigint), COALESCE($3, now()))
                     ON CONFLICT DO NOTHING",
                    a.get(),
                    b.get(),
                    at,
                )
                .execute(&mut *tx)
                .await?;
                sqlx::query!(
                    "DELETE FROM friend_requests WHERE (from_id = $1 AND to_id = $2) OR (from_id = $2 AND to_id = $1)",
                    a.get(),
                    b.get()
                )
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query!(
                    "INSERT INTO friend_requests (from_id, to_id, created_at)
                     SELECT $1, $2, COALESCE($3, now())
                     WHERE NOT EXISTS (SELECT 1 FROM friendships WHERE a_id = LEAST($1::bigint, $2::bigint) AND b_id = GREATEST($1::bigint, $2::bigint))
                     ON CONFLICT DO NOTHING",
                    a.get(),
                    b.get(),
                    at,
                )
                .execute(&mut *tx)
                .await?;
            }
            import.report.counts("friend").imported += 1;
        }
        tx.commit().await?;
    }
    import.set_mark("friend:id", after).await?;

    if import.full {
        mirror_follows(import).await?;
    }
    let profiles: Vec<i64> = import
        .legacy_ids(Entity::Profile)
        .into_iter()
        .map(|(_, id)| id.get())
        .collect();
    for chunk in profiles.chunks(5_000) {
        sqlx::query!(
            "INSERT INTO profile_stats (profile_id, followers, following, friends)
             SELECT p.id,
                    (SELECT count(*) FROM follows WHERE followee_id = p.id),
                    (SELECT count(*) FROM follows WHERE follower_id = p.id),
                    (SELECT count(*) FROM friendships WHERE a_id = p.id OR b_id = p.id)
             FROM profiles p WHERE p.id = ANY($1)
             ON CONFLICT (profile_id) DO UPDATE SET
                 followers = EXCLUDED.followers, following = EXCLUDED.following, friends = EXCLUDED.friends",
            chunk,
        )
        .execute(import.state.db().rw())
        .await?;
    }
    Ok(())
}

/// On a full run, follows between imported profiles that the source no
/// longer has are removed.
async fn mirror_follows(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut followers = Vec::new();
    let mut followees = Vec::new();
    for row in sqlx::query("SELECT initiator, content FROM sys_profiles_conn_subscriptions")
        .fetch_all(&import.source)
        .await?
    {
        if let (Some(a), Some(b)) = (
            import.id(Entity::Profile, int(&row, "initiator")),
            import.id(Entity::Profile, int(&row, "content")),
        ) {
            followers.push(a.get());
            followees.push(b.get());
        }
    }
    let imported: Vec<i64> = import
        .legacy_ids(Entity::Profile)
        .into_iter()
        .map(|(_, id)| id.get())
        .collect();
    let removed = sqlx::query!(
        "DELETE FROM follows f
         WHERE f.follower_id = ANY($3) AND f.followee_id = ANY($3)
           AND NOT EXISTS (SELECT 1 FROM UNNEST($1::bigint[], $2::bigint[]) AS s(a, b)
                           WHERE s.a = f.follower_id AND s.b = f.followee_id)",
        &followers,
        &followees,
        &imported,
    )
    .execute(import.state.db().rw())
    .await?;
    import.report.counts("follow").removed += removed.rows_affected();
    Ok(())
}

/// Group owners, members, requests and roles.
pub(crate) async fn members(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = "group_member";
    let owners = sqlx::query(
        "SELECT p.id AS group_id, d.author FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
         WHERE p.type = 'bx_groups'",
    )
    .fetch_all(&import.source)
    .await?;
    let roles: HashMap<(i64, i64), i64> =
        sqlx::query("SELECT group_profile_id, fan_id, role FROM bx_groups_admins")
            .fetch_all(&import.source)
            .await
            .unwrap_or_default()
            .iter()
            .map(|r| {
                (
                    (int(r, "group_profile_id"), int(r, "fan_id")),
                    int(r, "role"),
                )
            })
            .collect();
    let fans = sqlx::query("SELECT initiator, content, mutual, added FROM bx_groups_fans")
        .fetch_all(&import.source)
        .await?;
    let mut tx = import.state.db().rw().begin().await?;
    for row in &owners {
        let (Some(group), Some(owner)) = (
            import.id(Entity::Profile, int(row, "group_id")),
            import.id(Entity::Profile, int(row, "author")),
        ) else {
            continue;
        };
        sqlx::query!(
            "INSERT INTO group_members (group_id, profile_id, role, status, joined_at)
             VALUES ($1, $2, 'owner', 'active', now())
             ON CONFLICT (group_id, profile_id) DO UPDATE SET role = 'owner', status = 'active'",
            group.get(),
            owner.get(),
        )
        .execute(&mut *tx)
        .await?;
    }
    for row in &fans {
        let (member, group) = (int(row, "initiator"), int(row, "content"));
        // Accepted fans have a row each way; read the member's.
        if !import.groups.contains_key(&group) {
            continue;
        }
        import.report.counts(name).read += 1;
        let (Some(group_id), Some(member_id)) = (
            import.id(Entity::Profile, group),
            import.id(Entity::Profile, member),
        ) else {
            import.report.skip(name, "no_profile");
            continue;
        };
        let status = if int(row, "mutual") != 0 {
            "active"
        } else {
            "pending"
        };
        let bits = roles.get(&(group, member)).copied().unwrap_or(0);
        let role = if bits & 1 != 0 {
            "admin"
        } else if bits & 2 != 0 {
            "moderator"
        } else {
            "member"
        };
        sqlx::query!(
            "INSERT INTO group_members (group_id, profile_id, role, status, joined_at, created_at)
             VALUES ($1, $2, $3::text::group_role, $4::text::membership_status,
                     CASE WHEN $4 = 'active' THEN COALESCE($5, now()) END, COALESCE($5, now()))
             ON CONFLICT (group_id, profile_id) DO UPDATE SET
                 role = CASE WHEN group_members.role = 'owner' THEN group_members.role ELSE EXCLUDED.role END,
                 status = CASE WHEN group_members.role = 'owner' THEN group_members.status ELSE EXCLUDED.status END",
            group_id.get(),
            member_id.get(),
            role,
            status,
            time(int(row, "added")),
        )
        .execute(&mut *tx)
        .await?;
        import.report.counts(name).imported += 1;
    }
    let groups: Vec<i64> = import
        .groups
        .keys()
        .filter_map(|g| import.id(Entity::Profile, *g))
        .map(Id::get)
        .collect();
    sqlx::query!(
        "UPDATE groups g SET member_count = (SELECT count(*) FROM group_members m WHERE m.group_id = g.id AND m.status = 'active')
         WHERE g.id = ANY($1)",
        &groups
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::switch;

    #[test]
    fn a_switch_follows_una_until_someone_changes_it_here() {
        // A new account takes UNA's.
        assert_eq!(switch(false, None, None, true), (false, Some(false)));
        // As the importer left it: UNA's, whichever way it goes.
        assert_eq!(
            switch(true, Some(false), Some(false), true),
            (true, Some(true))
        );
        assert_eq!(
            switch(false, Some(false), Some(false), true),
            (false, Some(false))
        );
        // Changed here since: it stays, and what was written is remembered.
        assert_eq!(
            switch(false, Some(true), Some(false), true),
            (true, Some(false))
        );
        assert_eq!(
            switch(true, Some(false), Some(true), true),
            (false, Some(true))
        );
        // Imported before the switches were: UNA's while it is the column's
        // default, the member's otherwise.
        assert_eq!(switch(false, Some(true), None, true), (false, Some(false)));
        assert_eq!(switch(true, Some(false), None, true), (false, None));
        assert_eq!(switch(true, Some(false), None, false), (true, Some(true)));
        assert_eq!(switch(false, Some(true), None, false), (true, None));
    }
}
