//! Accounts, profiles, roles, the social graph and group membership.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Context as _;
use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_content::html::sanitize;
use una_core::Id;
use una_identity::FieldAudience;
use una_kernel::roles;

use crate::fields::{Raw, raw};
use crate::map::{self, Entity, Held};
use crate::source::{clip, count_if_installed, int, rows_if_installed, text, time};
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
    let site_default = import.state.site_locale();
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
        // The admins and owners first, as every change of them takes them:
        // a batch that suspends one, or only writes one's account, can't
        // deadlock with one.
        let guarded = una_acl::lock_guarded(&mut tx).await?;
        let batch = account_batch(&mut tx, &rows, guarded, &languages, &site_default).await?;
        let mut remember: Vec<(i64, i64, Remembered)> = Vec::new();
        for row in &rows {
            import.report.counts(name).read += 1;
            newest = newest.max(int(row, "changed"));
            if let Some(remembered) = account(import, &mut tx, row, &batch).await? {
                remember.push(remembered);
            }
        }
        remember_accounts(&mut tx, &remember).await?;
        tx.commit().await?;
        import.flush().await?;
    }
    import.set_mark("account:changed", newest).await?;
    if import.full {
        remove_accounts(import).await?;
    }
    Ok(())
}

/// What a batch of accounts is written against.
struct AccountBatch<'a> {
    languages: &'a HashMap<i64, String>,
    site_default: &'a String,
    /// Deleted here (`POST /me/delete`): never written again.
    deleted_here: HashSet<i64>,
    held: HashMap<i64, (Switches, String, Remembered)>,
    staying: HashMap<Id, &'static str>,
}

async fn account_batch<'a>(
    tx: &mut PgConnection,
    rows: &[MySqlRow],
    guarded: una_acl::Guarded,
    languages: &'a HashMap<i64, String>,
    site_default: &'a String,
) -> anyhow::Result<AccountBatch<'a>> {
    let name = Entity::Account.name();
    // The accounts' email switches as they are, and what the importer
    // last wrote of each.
    let ids: Vec<i64> = rows
        .iter()
        .map(|r| Entity::Account.id(int(r, "id"), int(r, "added")).get())
        .collect();
    let found = sqlx::query!(
            r#"SELECT a.id, a.email_notifications, a.email_news, a.locale, a.status::text AS "status!", i.written
               FROM accounts a LEFT JOIN import_ids i ON i.entity = $2 AND i.id = a.id
               WHERE a.id = ANY($1)"#,
            &ids,
            name,
        )
        .fetch_all(&mut *tx)
        .await?;
    // Deleted here (`POST /me/delete`): never written again, whatever
    // UNA's copy says, or it would come back active, its UNA password
    // working again, with the roles it kept.
    let deleted_here: HashSet<i64> = found
        .iter()
        .filter(|r| r.status == "deleted")
        .map(|r| r.id)
        .collect();
    let held: HashMap<i64, (Switches, String, Remembered)> = found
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
            (r.id, (switches, r.locale, remembered))
        })
        .collect();
    // Accounts UNA locked that are active here: the site's last admin,
    // or its last permanent one, stays active (`last_admin_kept`), and
    // so does its last owner (`last_owner_kept`), as for every other
    // change that would leave the site without one.
    let locking: Vec<i64> = rows
        .iter()
        .filter(|r| int(r, "locked") != 0)
        .map(|r| Entity::Account.id(int(r, "id"), int(r, "added")).get())
        .collect();
    let locking: Vec<Id> = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM accounts WHERE id = ANY($1) AND status = 'active'"#,
        &locking,
    )
    .fetch_all(&mut *tx)
    .await?;
    let staying = last_ones(guarded, &locking);
    Ok(AccountBatch {
        languages,
        site_default,
        deleted_here,
        held,
        staying,
    })
}

/// An account as it is written.
struct AccountRow {
    id: Id,
    email: String,
    added: i64,
    hash: Option<String>,
    status: &'static str,
    locale: String,
    notifications: bool,
    news: bool,
}

/// An account's switches and language as they are written, and what the
/// importer remembered and now remembers of them.
struct Chosen {
    locale: String,
    notifications: bool,
    news: bool,
    remembered: Remembered,
    now: Remembered,
}

/// Writes an account; answers what to remember of it, when that changed.
async fn account(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    row: &MySqlRow,
    b: &AccountBatch<'_>,
) -> anyhow::Result<Option<(i64, i64, Remembered)>> {
    let name = Entity::Account.name();
    let legacy = int(row, "id");
    let email = text(row, "email").trim().to_lowercase();
    if !email.contains('@') {
        import.report.skip(name, "no_email");
        return Ok(None);
    }
    let added = int(row, "added");
    let id = Entity::Account.id(legacy, added);
    if b.deleted_here.contains(&id.get()) {
        import.report.note(name, "deleted_here");
        import.remember(Entity::Account, legacy, id);
        return Ok(None);
    }
    let taken = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM accounts WHERE email = $1::text::citext AND id <> $2) AS "e!""#,
                email,
                id.get()
            )
            .fetch_one(&mut *tx)
            .await?;
    if taken {
        import.report.skip(name, "email_taken");
        return Ok(None);
    }
    let password = text(row, "password");
    let salt = text(row, "salt");
    let hash = (!password.is_empty()).then(|| format!("una-legacy${salt}${password}"));
    // UNA's language of the account as una-rs serves it (the
    // languages step ran before this one): the tag itself, or its
    // language; one the site doesn't serve, or none, is the site's
    // default.
    let una_language = b.languages.get(&int(row, "lang_id"));
    let source_locale = una_language
        .and_then(|name| import.state.resolve_locale(name))
        .unwrap_or_else(|| b.site_default.clone());
    // What a version before languages were imported stored: UNA's
    // name of the language as it was, English for none.
    let legacy_locale = clip(una_language.map_or("en", String::as_str), 10);
    let status = if int(row, "locked") == 0 {
        "active"
    } else if let Some(kept) = b.staying.get(&id) {
        import.report.note(name, kept);
        "active"
    } else {
        "suspended"
    };
    let chosen = kept_choices(row, b.held.get(&id.get()), source_locale, legacy_locale);
    let remember = (chosen.now != chosen.remembered).then_some((legacy, id.get(), chosen.now));
    let account = AccountRow {
        id,
        email,
        added,
        hash,
        status,
        locale: chosen.locale,
        notifications: chosen.notifications,
        news: chosen.news,
    };
    write_account(tx, row, account).await?;
    import.remember(Entity::Account, legacy, id);
    import.report.counts(name).imported += 1;
    Ok(remember)
}

fn kept_choices(
    row: &MySqlRow,
    held: Option<&(Switches, String, Remembered)>,
    source_locale: String,
    legacy_locale: String,
) -> Chosen {
    // UNA's `receive_updates` and `receive_news` are the account's
    // switches for notification emails and the site's news. Unlike
    // the rest of the row, which is UNA's on every run that reads
    // the account, a switch follows UNA only while it is as the
    // importer left it: someone who unsubscribes in una-rs stays
    // unsubscribed. A run that finds the account as it is writes
    // nothing.
    let (was, was_locale, remembered) = match held {
        Some((was, locale, remembered)) => (Some(*was), Some(locale), remembered.clone()),
        None => (None, None, Remembered::default()),
    };
    // The language follows UNA the same way: while it is what the
    // importer wrote. Of an account imported before that was
    // remembered, while it is what the importer wrote then, or
    // would write now; anything else is a choice made in una-rs
    // since, which stays. (So does a language UNA changed after
    // such an import: with nothing remembered the two can't be
    // told apart, and a member's choice is the one not to lose.)
    let (locale, wrote_locale) = match (was_locale, &remembered.locale) {
        (Some(current), Some(written)) if current != written => {
            (current.clone(), remembered.locale.clone())
        }
        (Some(current), None) if *current != legacy_locale && *current != source_locale => {
            (current.clone(), None)
        }
        _ => (source_locale.clone(), Some(source_locale)),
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
        locale: wrote_locale,
    };
    Chosen {
        locale,
        notifications,
        news,
        remembered,
        now,
    }
}

async fn write_account(tx: &mut PgConnection, row: &MySqlRow, a: AccountRow) -> anyhow::Result<()> {
    let AccountRow {
        id,
        email,
        added,
        hash,
        status,
        locale,
        notifications,
        news,
    } = a;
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
                 -- Not one deleted here since the batch was read.
                 WHERE accounts.status <> 'deleted' AND (
                       (accounts.email, accounts.email_verified_at, accounts.status, accounts.locale,
                        accounts.email_notifications, accounts.email_news, accounts.updated_at)
                       IS DISTINCT FROM
                       (EXCLUDED.email, EXCLUDED.email_verified_at, EXCLUDED.status, EXCLUDED.locale,
                        EXCLUDED.email_notifications, EXCLUDED.email_news, EXCLUDED.updated_at)
                    OR accounts.last_login_at IS DISTINCT FROM GREATEST(accounts.last_login_at, EXCLUDED.last_login_at)
                    OR ((accounts.password_hash IS NULL OR accounts.password_hash LIKE 'una-legacy$%')
                        AND accounts.password_hash IS DISTINCT FROM EXCLUDED.password_hash))",
                id.get(),
                email,
                (int(row, "email_confirmed") != 0).then_some(time(added)).flatten(),
                hash,
                status,
                locale,
                time(int(row, "logged")),
                notifications,
                news,
                time(added),
                time(int(row, "changed")),
            )
            .execute(&mut *tx)
            .await?;
    Ok(())
}

async fn remember_accounts(
    tx: &mut PgConnection,
    remember: &[(i64, i64, Remembered)],
) -> anyhow::Result<()> {
    let name = Entity::Account.name();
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
    Ok(())
}

/// On a full run, the accounts UNA no longer has are deleted, each losing
/// what one deleted here does (`POST /me/delete`): its email, password and
/// sessions, what its profiles said about the person, and, once their
/// `identity.profile_deleted` is handled, their ties, marks and pictures.
/// What they wrote stays, as UNA's own deletions of it come with its items.
async fn remove_accounts(import: &mut Import<'_>) -> anyhow::Result<()> {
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
    for chunk in gone.chunks(BATCH as usize) {
        erase_accounts(import, chunk).await?;
    }
    Ok(())
}

/// Deletes a batch of accounts UNA no longer has, in one transaction.
async fn erase_accounts(import: &mut Import<'_>, gone: &[(i64, Id)]) -> anyhow::Result<()> {
    let name = Entity::Account.name();
    let mut tx = import.state.db().rw().begin().await?;
    let guarded = una_acl::lock_guarded(&mut tx).await?;
    // The site's last admin, or its last permanent one, isn't deleted
    // with UNA's copy (`last_admin_kept`), nor its last owner
    // (`last_owner_kept`): it stays, and remembered, for a later run.
    let losing: Vec<Id> = gone.iter().map(|g| g.1).collect();
    let staying = last_ones(guarded, &losing);
    let gone = gone.iter().copied();
    let (kept, gone): (Vec<_>, Vec<_>) = gone.partition(|g: &(i64, Id)| staying.contains_key(&g.1));
    for kept in &kept {
        import.report.note(name, staying[&kept.1]);
    }
    let ids: Vec<Id> = gone.iter().map(|g| g.1).collect();
    una_identity::deletion::erase_accounts_in(&mut tx, import.state, &ids, false).await?;
    import.report.counts(name).removed += gone.len() as u64;
    let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
    import.forget_in(&mut tx, Entity::Account, &legacy).await?;
    tx.commit().await?;
    for id in ids {
        una_identity::forget_sessions(import.state, id);
    }
    Ok(())
}

/// Of `profiles`, those deleted here, alone (`DELETE /profiles/{id}`) or
/// with their account. The importer itself only suspends a profile, so
/// `deleted` is always someone's doing; a group outlives the account that
/// made it. Nothing their deletion took is brought for them again
/// (`deleted_in_una_rs`). Asked of the database a batch at a time, as a
/// profile may go while a run is on.
pub(crate) async fn gone(
    conn: impl sqlx::PgExecutor<'_>,
    profiles: &[i64],
) -> anyhow::Result<HashSet<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT p.id AS "id: Id" FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = ANY($1)
             AND (p.status = 'deleted' OR (p.kind <> 'group' AND a.status = 'deleted'))"#,
        profiles,
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect())
}

/// A profile's audiences as they are in una-rs.
#[derive(Debug, Clone, Copy)]
struct Audiences {
    visible_to: FieldAudience,
    contactable_by: FieldAudience,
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
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Remembered {
    email_notifications: Option<bool>,
    email_news: Option<bool>,
    /// The account's language as the importer stored it.
    #[serde(default)]
    locale: Option<String>,
}

/// What a switch (or a profile's audience) becomes, and what the importer
/// then remembers having written. `source` is UNA's, `current` the row's
/// (none for a new one), `written` what was last written and `default` the
/// column's.
/// It follows UNA while it still is what the importer wrote; one never
/// written, of an account imported before the switches were, while it
/// still is what the column made it. Otherwise someone changed it here,
/// and it stays.
fn switch<T: Copy + PartialEq>(
    source: T,
    current: Option<T>,
    written: Option<T>,
    default: T,
) -> (T, Option<T>) {
    match current {
        Some(current) if current != written.unwrap_or(default) => (current, written),
        _ => (source, Some(source)),
    }
}

/// What the importer last wrote of a person's or organization's privacy
/// (`import_ids.written`); nothing for a profile imported before it was.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RememberedPrivacy {
    visible_to: Option<FieldAudience>,
    contactable_by: Option<FieldAudience>,
}

/// Person, organization and group profiles, with groups' settings.
pub(crate) async fn profiles(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut links = seo_links(import).await?;
    drop_retired(import, &mut links).await?;
    read_profile_owners(import).await?;
    let accounts: Vec<i64> = import
        .legacy_ids(Entity::Account)
        .into_iter()
        .map(|(_, id)| id.get())
        .collect();
    let deleted_here: HashSet<Id> = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM accounts WHERE id = ANY($1) AND status = 'deleted'"#,
        &accounts,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .collect();
    let suspended: HashSet<i64> = import
        .profile_levels
        .iter()
        .filter(|(_, l)| l.level == 6)
        .map(|(profile, _)| *profile)
        .collect();
    let groups = sqlx::query(
        "SELECT p.id, d.allow_view_to FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
         WHERE p.type = 'bx_groups'",
    )
    .fetch_all(&import.source)
    .await;
    for row in rows_if_installed(groups)? {
        import.groups.insert(
            int(&row, "id"),
            map::group_visibility(&text(&row, "allow_view_to")),
        );
    }
    for table in PROFILE_TABLES {
        let mut after = 0_i64;
        while let Some(last) =
            profile_batch(import, table, &links, &deleted_here, &suspended, after).await?
        {
            after = last;
        }
    }
    if import.full {
        remove_profiles(import).await?;
    }
    Ok(())
}

/// UNA's addresses of profile pages, by module and the row's id.
async fn seo_links(import: &Import<'_>) -> anyhow::Result<HashMap<(String, i64), String>> {
    let rows = sqlx::query(
        "SELECT module, param_value, uri FROM sys_seo_links
         WHERE module IN ('bx_persons', 'bx_organizations', 'bx_groups') AND param_name = 'id'",
    )
    .fetch_all(&import.source)
    .await;
    Ok(rows_if_installed(rows)?
        .iter()
        .map(|r| {
            let id = text(r, "param_value").parse().unwrap_or(0);
            ((text(r, "module"), id), text(r, "uri"))
        })
        .collect())
}

/// Leaves out the addresses of profiles deleted here since: their handles
/// are refused to everyone, and one refused would fail its whole batch.
async fn drop_retired(
    import: &Import<'_>,
    links: &mut HashMap<(String, i64), String>,
) -> anyhow::Result<()> {
    let handles: Vec<String> = links.values().filter_map(|uri| map::handle(uri)).collect();
    let mut conn = import.state.db().rw().acquire().await?;
    let retired =
        una_identity::retired_handles(&mut conn, una_identity::HOME_WORKSPACE, &handles).await?;
    links.retain(|_, uri| map::handle(uri).is_none_or(|h| !retired.contains(&h)));
    Ok(())
}

async fn read_profile_owners(import: &mut Import<'_>) -> anyhow::Result<()> {
    // Every profile's account, for roles; groups' visibility, for content.
    for row in sqlx::query("SELECT id, account_id FROM sys_profiles")
        .fetch_all(&import.source)
        .await?
    {
        import
            .profile_accounts
            .insert(int(&row, "id"), int(&row, "account_id"));
    }
    // Events are items here, but UNA's are profiles too, which follows,
    // bans and content in their context name.
    for row in sqlx::query("SELECT id, content_id FROM sys_profiles WHERE type = 'bx_events'")
        .fetch_all(&import.source)
        .await?
    {
        import
            .event_profiles
            .insert(int(&row, "id"), int(&row, "content_id"));
    }
    // Every profile's membership level, read once for the run: level 6 is
    // "Suspended", that profile's, not its account's; the rest are roles
    // (`roles`).
    import.profile_levels = current_levels(import)
        .await
        .context("reading UNA's membership levels")?;
    Ok(())
}

/// A UNA module whose rows are profiles, and how they are read.
#[derive(Clone, Copy)]
struct ProfileTable {
    module: &'static str,
    kind: &'static str,
    name_column: &'static str,
    about_column: &'static str,
    sql: &'static str,
}

/// The data table's row comes whole (`d.*`), so a column a UNA doesn't
/// have (who may see or contact a profile, on an old one) is told from
/// one that is empty; what `sys_profiles` adds is named apart from it.
const PROFILE_TABLES: [ProfileTable; 3] = [
    ProfileTable {
        module: "bx_persons",
        kind: "person",
        name_column: "fullname",
        about_column: "description",
        sql:
            "SELECT p.id AS una_profile_id, p.account_id AS una_account_id, p.status AS una_status,
                    p.content_id AS una_content_id, d.*
             FROM sys_profiles p JOIN bx_persons_data d ON d.id = p.content_id
             WHERE p.type = 'bx_persons' AND p.id > ? ORDER BY p.id LIMIT ?",
    },
    ProfileTable {
        module: "bx_organizations",
        kind: "organization",
        name_column: "org_name",
        about_column: "org_desc",
        sql:
            "SELECT p.id AS una_profile_id, p.account_id AS una_account_id, p.status AS una_status,
                    p.content_id AS una_content_id, d.*
             FROM sys_profiles p JOIN bx_organizations_data d ON d.id = p.content_id
             WHERE p.type = 'bx_organizations' AND p.id > ? ORDER BY p.id LIMIT ?",
    },
    ProfileTable {
        module: "bx_groups",
        kind: "group",
        name_column: "group_name",
        about_column: "group_desc",
        sql:
            "SELECT p.id AS una_profile_id, p.account_id AS una_account_id, p.status AS una_status,
                    p.content_id AS una_content_id, d.*
             FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
             WHERE p.type = 'bx_groups' AND p.id > ? ORDER BY p.id LIMIT ?",
    },
];

/// What a batch of profiles is written against, and what it gathers.
struct ProfileBatch<'a> {
    table: ProfileTable,
    links: &'a HashMap<(String, i64), String>,
    /// The accounts deleted here.
    deleted_here: &'a HashSet<Id>,
    /// The batch's profiles deleted here.
    gone: HashSet<Id>,
    suspended: &'a HashSet<i64>,
    /// The profiles' audiences as they are, and what the importer last
    /// wrote of each.
    held: HashMap<i64, (Audiences, RememberedPrivacy)>,
    remember: Vec<(i64, i64, RememberedPrivacy)>,
    /// UNA's profile pages name a profile by its row in the module's
    /// table, not by its profile: kept so old addresses redirect.
    urls: Vec<(i64, i64)>,
}

/// Brings the profiles after `after`; the last one read, or `None` when
/// there are no more.
async fn profile_batch(
    import: &mut Import<'_>,
    table: ProfileTable,
    links: &HashMap<(String, i64), String>,
    deleted_here: &HashSet<Id>,
    suspended: &HashSet<i64>,
    after: i64,
) -> anyhow::Result<Option<i64>> {
    let rows = sqlx::query(table.sql)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await;
    // Every site has people; organizations and groups are modules.
    let rows = if table.module == "bx_persons" {
        rows?
    } else {
        rows_if_installed(rows)?
    };
    let Some(last) = rows.last().map(|r| int(r, "una_profile_id")) else {
        return Ok(None);
    };
    let mut tx = import.state.db().rw().begin().await?;
    let ids: Vec<i64> = rows
        .iter()
        .map(|r| {
            Entity::Profile
                .id(int(r, "una_profile_id"), int(r, "added"))
                .get()
        })
        .collect();
    let gone = gone(&mut *tx, &ids).await?;
    let held = held_privacy(&mut tx, &ids).await?;
    let mut batch = ProfileBatch {
        table,
        links,
        deleted_here,
        gone,
        suspended,
        held,
        remember: Vec::new(),
        urls: Vec::new(),
    };
    for row in &rows {
        profile(import, &mut tx, row, &mut batch).await?;
    }
    remember_profiles(&mut tx, table.module, &batch.urls, &batch.remember).await?;
    tx.commit().await?;
    import.flush().await?;
    Ok(Some(last))
}

/// The profiles' audiences as they are, and what the importer last wrote
/// of each.
async fn held_privacy(
    tx: &mut PgConnection,
    ids: &[i64],
) -> anyhow::Result<HashMap<i64, (Audiences, RememberedPrivacy)>> {
    let name = Entity::Profile.name();
    Ok(sqlx::query!(
        r#"SELECT p.id, p.visible_to AS "visible_to: FieldAudience",
                          p.contactable_by AS "contactable_by: FieldAudience", i.written
                   FROM profiles p LEFT JOIN import_ids i ON i.entity = $2 AND i.id = p.id
                   WHERE p.id = ANY($1)"#,
        ids,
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
        let audiences = Audiences {
            visible_to: r.visible_to,
            contactable_by: r.contactable_by,
        };
        (r.id, (audiences, remembered))
    })
    .collect())
}

/// The name UNA's row gives a profile, or one to tell it by.
fn display_name(row: &MySqlRow, column: &str, legacy: i64) -> String {
    let name = clip(text(row, column).trim(), 100);
    if name.is_empty() {
        return format!("Member {legacy}");
    }
    name
}

/// A profile's status: suspended by its level (`suspended`) or as UNA has
/// it.
fn status(row: &MySqlRow, suspended: bool) -> &'static str {
    match text(row, "una_status").as_str() {
        _ if suspended => "suspended",
        "pending" => "pending",
        "suspended" => "suspended",
        _ => "active",
    }
}

/// Whether this is a group deleted here whose row is gone too: a group's
/// goes once what was posted in it has (`una_groups`), a person's stays.
/// Remembered and without a row, it isn't made again, and the rest of the
/// run finds no group to put anything in. One whose row is still there is
/// noted, so nothing new is posted in it either.
fn group_deleted_here(import: &mut Import<'_>, b: &ProfileBatch<'_>, legacy: i64, id: Id) -> bool {
    if b.table.kind != "group" {
        return false;
    }
    let purged = import.id(Entity::Profile, legacy) == Some(id) && !b.held.contains_key(&id.get());
    if purged || b.gone.contains(&id) {
        import.deleted_groups.insert(legacy);
    }
    if purged {
        import.leave_out(Entity::Profile, legacy);
    }
    purged
}

async fn profile(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    row: &MySqlRow,
    b: &mut ProfileBatch<'_>,
) -> anyhow::Result<()> {
    let name = Entity::Profile.name();
    let ProfileTable {
        module,
        kind,
        name_column,
        about_column,
        ..
    } = b.table;
    import.report.counts(name).read += 1;
    let legacy = int(row, "una_profile_id");
    let added = int(row, "added");
    let id = Entity::Profile.id(legacy, added);
    if group_deleted_here(import, b, legacy, id) {
        import.report.note(name, "deleted_here");
        return Ok(());
    }
    let Some(account) = import.id(Entity::Account, int(row, "una_account_id")) else {
        import.report.skip(name, "no_account");
        return Ok(());
    };
    // The profiles of an account deleted here stay as its
    // deletion left them.
    if b.deleted_here.contains(&account) {
        import.report.note(name, "deleted_here");
        return Ok(());
    }
    // One deleted here on its own stays deleted, whatever UNA's copy says.
    // Remembered, so that what UNA has of it is known to be its.
    if b.gone.contains(&id) {
        import.report.note(name, "deleted_here");
        import.remember(Entity::Profile, legacy, id);
        return Ok(());
    }
    let (visible_to, contactable_by) = if kind == "group" {
        (FieldAudience::Public, FieldAudience::Public)
    } else {
        audiences(import, row, b, legacy, id)
    };
    let display = display_name(row, name_column, legacy);
    let about = clip(sanitize(&text(row, about_column)).text.trim(), 5_000);
    let handle = b
        .links
        .get(&(module.to_owned(), int(row, "una_content_id")))
        .and_then(|uri| map::handle(uri));
    let status = status(row, b.suspended.contains(&legacy));
    // A run that finds the profile as it is writes nothing.
    sqlx::query!(
                    "INSERT INTO profiles (id, account_id, kind, handle, display_name, about, status, created_at, updated_at,
                                           visible_to, contactable_by)
                     VALUES ($1, $2, $3::text::profile_kind,
                             CASE WHEN EXISTS (SELECT 1 FROM profiles WHERE handle = $4::text::citext AND id <> $1)
                                  THEN NULL ELSE $4::text::citext END,
                             $5, $6, $7::text::profile_status, COALESCE($8, now()), COALESCE($9, now()), $10, $11)
                     ON CONFLICT (id) DO UPDATE SET
                         display_name = EXCLUDED.display_name, about = EXCLUDED.about, status = EXCLUDED.status,
                         handle = COALESCE(profiles.handle, EXCLUDED.handle), updated_at = EXCLUDED.updated_at,
                         visible_to = EXCLUDED.visible_to, contactable_by = EXCLUDED.contactable_by
                     -- Not one deleted here since the batch was read.
                     WHERE profiles.status <> 'deleted' AND (
                           (profiles.display_name, profiles.about, profiles.status,
                            profiles.visible_to, profiles.contactable_by)
                           IS DISTINCT FROM
                           (EXCLUDED.display_name, EXCLUDED.about, EXCLUDED.status,
                            EXCLUDED.visible_to, EXCLUDED.contactable_by)
                        OR (profiles.handle IS NULL AND EXCLUDED.handle IS NOT NULL)
                        -- A source row without a time of change (`changed` 0)
                        -- got the time it was imported, which says nothing
                        -- on a later run.
                        OR ($9::timestamptz IS NOT NULL AND profiles.updated_at IS DISTINCT FROM $9))",
                    id.get(),
                    account.get(),
                    kind,
                    handle,
                    display,
                    about,
                    status,
                    time(added),
                    time(int(row, "changed")),
                    visible_to as FieldAudience,
                    contactable_by as FieldAudience,
                )
                .execute(&mut *tx)
                .await?;
    if kind == "group" {
        write_group(tx, row, id, added).await?;
    }
    import.remember(Entity::Profile, legacy, id);
    b.urls.push((int(row, "una_content_id"), id.get()));
    import.report.counts(name).imported += 1;
    Ok(())
}

/// Who may see a person or an organization, and who may
/// contact it: UNA's `allow_view_to` and `allow_contact_to`,
/// never wider. Each is read whatever type its column has (a
/// number as its decimal text); one that is NULL, empty or
/// unreadable is private, as UNA refuses a setting it can't
/// make out, and only a table without the column leaves the
/// profile open. Like an account's switches, each follows UNA
/// only while it is as the importer left it, so a member who
/// changes it in una-rs keeps their choice; a profile
/// imported before audiences were has the column's `public`
/// for what was written. A group's privacy is its
/// `groups.visibility`, below. `allow_post_to` isn't read:
/// una-rs has no posting on someone else's timeline.
fn audiences(
    import: &mut Import<'_>,
    row: &MySqlRow,
    b: &mut ProfileBatch<'_>,
    legacy: i64,
    id: Id,
) -> (FieldAudience, FieldAudience) {
    let name = Entity::Profile.name();
    let organization = b.table.kind == "organization";
    let (was, remembered) = match b.held.get(&id.get()) {
        Some((was, remembered)) => (Some(*was), *remembered),
        None => (None, RememberedPrivacy::default()),
    };
    let mut source = |column: &str| {
        let number;
        let held = match raw(row, column) {
            Raw::Missing => Held::NoColumn,
            Raw::Text(text) => {
                number = text;
                Held::Value(&number)
            }
            Raw::Int(n) => {
                number = n.to_string();
                Held::Value(&number)
            }
            _ => Held::Unreadable,
        };
        let (audience, note) = map::profile_audience(held, organization);
        if let Some(note) = note {
            import.report.note(name, note);
        }
        audience
    };
    let (visible_to, wrote_visible) = switch(
        source("allow_view_to"),
        was.map(|w| w.visible_to),
        remembered.visible_to,
        FieldAudience::Public,
    );
    let (contactable_by, wrote_contactable) = switch(
        source("allow_contact_to"),
        was.map(|w| w.contactable_by),
        remembered.contactable_by,
        FieldAudience::Public,
    );
    let now = RememberedPrivacy {
        visible_to: wrote_visible,
        contactable_by: wrote_contactable,
    };
    if now != remembered {
        b.remember.push((legacy, id.get(), now));
    }
    (visible_to, contactable_by)
}

async fn write_group(
    tx: &mut PgConnection,
    row: &MySqlRow,
    id: Id,
    added: i64,
) -> anyhow::Result<()> {
    let visibility = map::group_visibility(&text(row, "allow_view_to"));
    let join = if int(row, "join_confirmation") != 0 {
        "approval"
    } else {
        "open"
    };
    sqlx::query!(
                        "INSERT INTO groups (id, visibility, join_policy, created_at)
                         VALUES ($1, $2::text::group_visibility, $3::text::group_join_policy, COALESCE($4, now()))
                         ON CONFLICT (id) DO UPDATE SET visibility = EXCLUDED.visibility, join_policy = EXCLUDED.join_policy
                             WHERE (groups.visibility, groups.join_policy)
                                   IS DISTINCT FROM (EXCLUDED.visibility, EXCLUDED.join_policy)",
                        id.get(),
                        visibility,
                        join,
                        time(added),
                    )
                    .execute(&mut *tx)
                    .await?;
    Ok(())
}

async fn remember_profiles(
    tx: &mut PgConnection,
    module: &'static str,
    urls: &[(i64, i64)],
    remember: &[(i64, i64, RememberedPrivacy)],
) -> anyhow::Result<()> {
    let name = Entity::Profile.name();
    if !urls.is_empty() {
        let legacy: Vec<i64> = urls.iter().map(|u| u.0).collect();
        let ids: Vec<i64> = urls.iter().map(|u| u.1).collect();
        sqlx::query!(
                    "INSERT INTO import_ids (entity, legacy_id, id)
                     SELECT $1, u.legacy, u.id FROM UNNEST($2::bigint[], $3::bigint[]) AS u (legacy, id)
                     ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, imported_at = now()
                         WHERE import_ids.id <> EXCLUDED.id",
                    una_web::profile_url_entity(module),
                    &legacy,
                    &ids,
                )
                .execute(&mut *tx)
                .await?;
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
    Ok(())
}

/// On a full run, the profiles UNA no longer has are suspended, but one
/// deleted here stays deleted.
async fn remove_profiles(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Profile.name();
    let source: HashSet<i64> = import.profile_accounts.keys().copied().collect();
    let gone: Vec<(i64, Id)> = import
        .legacy_ids(Entity::Profile)
        .into_iter()
        .filter(|(legacy, _)| !source.contains(legacy))
        .collect();
    let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
    sqlx::query!(
        "UPDATE profiles SET status = 'suspended', updated_at = now()
         WHERE id = ANY($1) AND status <> 'deleted'",
        &ids
    )
    .execute(import.state.db().rw())
    .await?;
    import.report.counts(name).removed += gone.len() as u64;
    let legacy: Vec<i64> = gone.iter().map(|g| g.0).collect();
    import.forget(Entity::Profile, &legacy).await?;
    Ok(())
}

/// A profile's membership level in UNA now, as UNA computes it
/// (`BxDolAcl::getMemberMembershipInfo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Level {
    pub(crate) level: i64,
    /// When it ends, as a Unix time: the end of the last of the rows of
    /// the same level that follow on from each other. `None`: never.
    pub(crate) until: Option<i64>,
}

/// One row of `sys_acl_levels_members` that hasn't ended.
#[derive(Debug, Clone, Copy)]
struct LevelRow {
    level: i64,
    starts: i64,
    /// `None`: no end.
    expires: Option<i64>,
}

/// The rows of a profile's levels in effect at `at`, as
/// `BxDolAclQuery::getLevelCurrent` picks it: begun by then (a queued paid
/// level isn't in effect yet), not ended, the latest begun.
fn level_at(rows: &[LevelRow], at: i64) -> Option<LevelRow> {
    rows.iter()
        .filter(|r| r.starts <= at && r.expires.is_none_or(|end| end > at))
        // Begun at once, the lowest level: never wider.
        .max_by_key(|r| (r.starts, std::cmp::Reverse(r.level)))
        .copied()
}

/// The level a profile with `rows` holds at `now`, its end followed
/// through the rows of the same level that begin as one ends.
fn current_level(rows: &[LevelRow], now: i64) -> Option<Level> {
    let current = level_at(rows, now)?;
    let mut until = current.expires;
    // Each step moves to a later end, so the rows bound it; the cap is for
    // a source whose rows go round.
    for _ in 0..=rows.len() {
        let Some(end) = until else { break };
        match level_at(rows, end) {
            Some(next) if next.level == current.level => until = next.expires,
            _ => break,
        }
    }
    Some(Level {
        level: current.level,
        until,
    })
}

/// Whether UNA counts an account confirmed (`BxDolAccount::isConfirmed`)
/// under its `sys_account_confirmation_type`.
fn confirmed(kind: &str, email: bool, phone: bool) -> bool {
    match kind {
        "none" => true,
        "email" => email,
        "phone" => phone,
        "email_and_phone" => email && phone,
        "email_or_phone" => email || phone,
        _ => false,
    }
}

/// A profile's membership level in UNA now, for the import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProfileLevel {
    pub(crate) level: i64,
    /// When it ends, as a Unix time; `None`: never.
    pub(crate) until: Option<i64>,
    /// Whether its account is confirmed as the site asks: UNA counts the
    /// level only then. Level 6 (suspended) is applied either way, since
    /// that is narrower.
    pub(crate) confirmed: bool,
}

/// The rows of `sys_acl_levels_members` that haven't ended, on the
/// profiles a person acts as (persons and organizations; not an account's
/// `system` profile, groups, events or other contexts), active ones. Times
/// are seconds since 1970-01-01 in the source's time zone, from
/// `TIMESTAMPDIFF`: `UNIX_TIMESTAMP` of a date after 2038 is NULL on
/// MariaDB before 11.5 and 0 on MySQL 5.7, which would end a level that
/// runs to 2099. `zone_offset` turns them into Unix times. An older UNA has no
/// phone confirmation: its column is read only when the site asks for one
/// ([`LEVELS_WITH_PHONE`]).
const LEVELS: &str = "SELECT m.IDMember, m.IDLevel,
            COALESCE(TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', m.DateStarts), 0) AS starts,
            m.DateExpires IS NULL AS forever,
            COALESCE(TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', m.DateExpires), 0) AS expires,
            a.email_confirmed, 0 AS phone_confirmed,
            TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', NOW()) AS now,
            UNIX_TIMESTAMP() - TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', NOW()) AS zone_offset
     FROM sys_acl_levels_members m
     JOIN sys_profiles p ON p.id = m.IDMember AND p.status = 'active'
                        AND p.type IN ('bx_persons', 'bx_organizations')
     JOIN sys_accounts a ON a.id = p.account_id
     WHERE m.DateExpires IS NULL OR m.DateExpires > NOW()";

/// [`LEVELS`] with the accounts' phone confirmation.
const LEVELS_WITH_PHONE: &str = "SELECT m.IDMember, m.IDLevel,
            COALESCE(TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', m.DateStarts), 0) AS starts,
            m.DateExpires IS NULL AS forever,
            COALESCE(TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', m.DateExpires), 0) AS expires,
            a.email_confirmed, a.phone_confirmed,
            TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', NOW()) AS now,
            UNIX_TIMESTAMP() - TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', NOW()) AS zone_offset
     FROM sys_acl_levels_members m
     JOIN sys_profiles p ON p.id = m.IDMember AND p.status = 'active'
                        AND p.type IN ('bx_persons', 'bx_organizations')
     JOIN sys_accounts a ON a.id = p.account_id
     WHERE m.DateExpires IS NULL OR m.DateExpires > NOW()";

/// Every profile's membership level in UNA now, by profile id. As UNA
/// counts it: on an active person or organization; a row that hasn't
/// begun or has ended (an end of zero has: UNA compares it with now) isn't
/// in effect, and an end runs on through the rows of the same level that
/// follow it. Whether its account is confirmed as the site's
/// `sys_account_confirmation_type` says is kept beside it.
pub(crate) async fn current_levels(
    import: &Import<'_>,
) -> anyhow::Result<HashMap<i64, ProfileLevel>> {
    let kind =
        sqlx::query("SELECT value FROM sys_options WHERE name = 'sys_account_confirmation_type'")
            .fetch_optional(&import.source)
            .await?
            // UNA's default.
            .map_or_else(|| "email".to_owned(), |r| text(&r, "value"));
    let sql = if kind.contains("phone") {
        LEVELS_WITH_PHONE
    } else {
        LEVELS
    };
    let mut rows: HashMap<i64, (bool, Vec<LevelRow>)> = HashMap::new();
    let (mut now, mut offset) = (0, 0);
    for row in sqlx::query(sql).fetch_all(&import.source).await? {
        (now, offset) = (int(&row, "now"), int(&row, "zone_offset"));
        let confirmed = confirmed(
            &kind,
            int(&row, "email_confirmed") != 0,
            int(&row, "phone_confirmed") != 0,
        );
        let entry = rows
            .entry(int(&row, "IDMember"))
            .or_insert_with(|| (confirmed, Vec::new()));
        entry.1.push(LevelRow {
            level: int(&row, "IDLevel"),
            starts: int(&row, "starts"),
            expires: (int(&row, "forever") == 0).then(|| int(&row, "expires")),
        });
    }
    Ok(rows
        .into_iter()
        .filter_map(|(profile, (confirmed, rows))| {
            let level = current_level(&rows, now)?;
            Some((
                profile,
                ProfileLevel {
                    level: level.level,
                    until: level.until.map(|t| t + offset),
                    confirmed,
                },
            ))
        })
        .collect())
}

/// Of the accounts in `losing`, which are about to go (to be suspended or
/// deleted), those that must stay, each with why: the site's last admin, or
/// its last permanent one ([`una_acl::last_admin`], `last_admin_kept`), and
/// its last owner ([`una_acl::last_owner`], `last_owner_kept`), as for an
/// account deleted here. `guarded` are those the transaction locked first
/// ([`una_acl::lock_guarded`]).
fn last_ones(guarded: una_acl::Guarded, losing: &[Id]) -> HashMap<Id, &'static str> {
    let mut kept: HashMap<Id, &'static str> = staying(guarded.owners, losing, una_acl::last_owner)
        .into_iter()
        .map(|id| (id, "last_owner_kept"))
        .collect();
    for id in staying(guarded.admins, losing, una_acl::last_admin) {
        kept.insert(id, "last_admin_kept");
    }
    kept
}

/// Of the accounts in `losing`, taken one after another, those `last` says
/// must stay among what is left of `admins`.
fn staying(
    mut admins: Vec<una_acl::AdminHolder>,
    losing: &[Id],
    last: fn(&[una_acl::AdminHolder], Id) -> bool,
) -> HashSet<Id> {
    let mut kept = HashSet::new();
    for account in losing {
        if last(&admins, *account) {
            kept.insert(*account);
        } else {
            admins.retain(|a| a.account != *account);
        }
    }
    kept
}

/// What the importer remembers of the roles it gave one holder
/// (`import_ids.written` of `account_role`, keyed by UNA's account id, and
/// of `profile_role`, keyed by UNA's profile id).
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct GrantedRoles {
    /// The roles it granted, each with the `granted_at` of the row it
    /// inserted: the row is the importer's while that is unchanged, and
    /// anyone giving the role again here (an admin, `una admin`) takes it
    /// out of the importer's hands.
    #[serde(default)]
    pub(crate) roles: BTreeMap<String, chrono::DateTime<chrono::Utc>>,
    /// Roles UNA gives that someone took away here: not given again while
    /// UNA goes on giving them.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) removed: BTreeSet<String>,
}

/// The later of two ends of a role, no end beating any date.
fn later(
    a: Option<chrono::DateTime<chrono::Utc>>,
    b: Option<chrono::DateTime<chrono::Utc>>,
) -> Option<chrono::DateTime<chrono::Utc>> {
    a.zip(b).map(|(a, b)| a.max(b))
}

type Time = chrono::DateTime<chrono::Utc>;

/// A role row as it is here.
#[derive(Debug, Clone, Copy)]
struct RoleRow {
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    granted_at: chrono::DateTime<chrono::Utc>,
}

/// Who the importer gives roles to: an account itself (what UNA gives the
/// account, its operator's Master) or a person or organization profile
/// (UNA's membership levels).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum On {
    Account,
    Profile,
}

impl On {
    /// The report's entity, and `import_ids.entity` of what it remembers.
    fn name(self) -> &'static str {
        match self {
            Self::Account => "account_role",
            Self::Profile => "profile_role",
        }
    }

    fn holder(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Profile => "profile",
        }
    }

    fn grantee(self, id: Id) -> una_acl::Grantee {
        match self {
            Self::Account => una_acl::Grantee::Account(id),
            Self::Profile => una_acl::Grantee::Profile(id),
        }
    }
}

/// What UNA gives each of its holders: each role with its end.
type Given = BTreeMap<i64, BTreeMap<&'static str, Option<Time>>>;

/// What one kind of holder's roles come to on this run.
#[derive(Default)]
struct Plan {
    /// What is the importer's after the run, by UNA's id.
    now: BTreeMap<i64, (Id, GrantedRoles)>,
    /// (UNA's id, the holder, the role, its end).
    inserts: Vec<(i64, i64, &'static str, Option<Time>)>,
    /// (the holder, the role, its end, the `granted_at` that makes it the
    /// importer's).
    updates: Vec<(Id, String, Option<Time>, Time)>,
    /// (UNA's id, the holder, the role, its `granted_at`).
    deletes: Vec<(i64, Id, String, Time)>,
}

/// What the importer granted on earlier runs to holders of `on`, by UNA's
/// id. A record that can't be read stops the run: taken as empty, it would
/// disown every row the importer gave that holder.
async fn granted_before(
    import: &Import<'_>,
    on: On,
) -> anyhow::Result<HashMap<i64, (Id, GrantedRoles)>> {
    let mut granted = HashMap::new();
    for r in sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1",
        on.name()
    )
    .fetch_all(import.state.db().rw())
    .await?
    {
        let written = match r.written {
            Some(w) => serde_json::from_value(w).with_context(|| {
                format!(
                    "reading what the importer granted UNA's {} {}",
                    on.holder(),
                    r.legacy_id
                )
            })?,
            None => GrantedRoles::default(),
        };
        granted.insert(r.legacy_id, (Id::from_raw(r.id), written));
    }
    Ok(granted)
}

/// The rows of `on`'s table for `ids`, by (holder, role).
async fn rows_of(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    ids: &[i64],
) -> anyhow::Result<HashMap<(i64, String), RoleRow>> {
    let mut rows = HashMap::new();
    for chunk in ids.chunks(5_000) {
        let found: Vec<(i64, String, RoleRow)> = match on {
            On::Account => sqlx::query!(
                "SELECT account_id, role, expires_at, granted_at FROM account_roles WHERE account_id = ANY($1)",
                chunk,
            )
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|r| {
                let row = RoleRow {
                    expires_at: r.expires_at,
                    granted_at: r.granted_at,
                };
                (r.account_id, r.role, row)
            })
            .collect(),
            On::Profile => sqlx::query!(
                "SELECT profile_id, role, expires_at, granted_at FROM profile_roles WHERE profile_id = ANY($1)",
                chunk,
            )
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|r| {
                let row = RoleRow {
                    expires_at: r.expires_at,
                    granted_at: r.granted_at,
                };
                (r.profile_id, r.role, row)
            })
            .collect(),
        };
        for (id, role, row) in found {
            rows.insert((id, role), row);
        }
    }
    Ok(rows)
}

/// What A1's rules make of `given` for holders of `on`: the importer
/// writes only rows it inserted itself and remembers each with its
/// `granted_at`; one that was there before isn't claimed, and one given
/// again here since is no longer its. A row of its own follows UNA's end; a
/// run with `--full` removes it when UNA no longer gives it, other runs
/// only add. A role someone removed here isn't given again while UNA gives
/// it (`role_removed_in_una_rs`), nor is any given to a holder that is
/// `gone` (`deleted_in_una_rs`).
fn plan(
    import: &mut Import<'_>,
    on: On,
    given: &Given,
    mut granted: HashMap<i64, (Id, GrantedRoles)>,
    holders: &BTreeMap<i64, Id>,
    rows: &HashMap<(i64, String), RoleRow>,
    gone: &HashSet<Id>,
) -> Plan {
    let name = on.name();
    let no_roles = BTreeMap::new();
    let mut plan = Plan::default();
    for (legacy, holder) in holders {
        let before = granted.remove(legacy).map(|g| g.1).unwrap_or_default();
        let gives = given.get(legacy).unwrap_or(&no_roles);
        let mine = &mut plan
            .now
            .entry(*legacy)
            .or_insert_with(|| (*holder, GrantedRoles::default()))
            .1;
        for (role, until) in gives {
            import.report.counts(name).read += 1;
            let key = (holder.get(), (*role).to_owned());
            match (before.roles.get(*role), rows.get(&key)) {
                // The importer's: it follows UNA's end.
                (Some(at), Some(row)) if row.granted_at == *at => {
                    if row.expires_at != *until {
                        plan.updates
                            .push((*holder, (*role).to_owned(), *until, *at));
                    }
                    mine.roles.insert((*role).to_owned(), *at);
                }
                // Given again here since: no longer the importer's.
                (Some(_), Some(_)) | (None, Some(_)) => {}
                // Taken away here, now or on an earlier run.
                (Some(_), None) => {
                    import.report.skip(name, "role_removed_in_una_rs");
                    mine.removed.insert((*role).to_owned());
                }
                (None, None) if before.removed.contains(*role) => {
                    import.report.skip(name, "role_removed_in_una_rs");
                    mine.removed.insert((*role).to_owned());
                }
                (None, None) if gone.contains(holder) => {
                    import.report.skip(name, "deleted_in_una_rs");
                }
                (None, None) => plan.inserts.push((*legacy, holder.get(), role, *until)),
            }
        }
        for (role, at) in &before.roles {
            if gives.contains_key(role.as_str()) {
                continue;
            }
            let key = (holder.get(), role.clone());
            // Gone already, or given again here: nothing of the
            // importer's is left.
            if rows.get(&key).is_none_or(|row| row.granted_at != *at) {
                continue;
            }
            if import.full {
                plan.deletes.push((*legacy, *holder, role.clone(), *at));
            } else {
                // Only a full run takes away: remembered until one does.
                mine.roles.insert(role.clone(), *at);
            }
        }
    }
    plan
}

/// Inserts `plan`'s new rows, remembering them as the importer's; answers
/// the holders given `admin` with no end.
async fn insert(
    import: &mut Import<'_>,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    plan: &mut Plan,
) -> anyhow::Result<Vec<i64>> {
    let mut given_admin = Vec::new();
    for chunk in plan.inserts.chunks(BATCH as usize) {
        let holders: Vec<i64> = chunk.iter().map(|i| i.1).collect();
        let roles: Vec<String> = chunk.iter().map(|i| i.2.to_owned()).collect();
        let ends: Vec<Option<Time>> = chunk.iter().map(|i| i.3).collect();
        let legacy: HashMap<i64, i64> = chunk.iter().map(|i| (i.1, i.0)).collect();
        // One that turned up since it was read isn't the importer's.
        let inserted: Vec<(i64, String, Time, Option<Time>)> = match on {
            On::Account => sqlx::query!(
                "INSERT INTO account_roles (account_id, role, expires_at)
                 SELECT * FROM UNNEST($1::bigint[], $2::text[], $3::timestamptz[])
                 ON CONFLICT (account_id, role) DO NOTHING
                 RETURNING account_id, role, granted_at, expires_at",
                &holders,
                &roles,
                &ends as &[Option<Time>],
            )
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|r| (r.account_id, r.role, r.granted_at, r.expires_at))
            .collect(),
            On::Profile => sqlx::query!(
                "INSERT INTO profile_roles (profile_id, role, expires_at)
                 SELECT * FROM UNNEST($1::bigint[], $2::text[], $3::timestamptz[])
                 ON CONFLICT (profile_id, role) DO NOTHING
                 RETURNING profile_id, role, granted_at, expires_at",
                &holders,
                &roles,
                &ends as &[Option<Time>],
            )
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .map(|r| (r.profile_id, r.role, r.granted_at, r.expires_at))
            .collect(),
        };
        for (holder, role, granted_at, expires_at) in inserted {
            import.report.counts(on.name()).imported += 1;
            if role == roles::ADMIN && expires_at.is_none() {
                given_admin.push(holder);
            }
            if let Some(entry) = legacy.get(&holder).and_then(|l| plan.now.get_mut(l)) {
                entry.1.roles.insert(role, granted_at);
            }
        }
    }
    Ok(given_admin)
}

/// Moves the ends of the importer's rows to UNA's.
async fn update(
    import: &mut Import<'_>,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    plan: &Plan,
) -> anyhow::Result<()> {
    for chunk in plan.updates.chunks(BATCH as usize) {
        let holders: Vec<i64> = chunk.iter().map(|u| u.0.get()).collect();
        let roles: Vec<String> = chunk.iter().map(|u| u.1.clone()).collect();
        let ends: Vec<Option<Time>> = chunk.iter().map(|u| u.2).collect();
        let at: Vec<Time> = chunk.iter().map(|u| u.3).collect();
        // A new end is a new term: the holder is reminded again before it.
        let done = match on {
            On::Account => sqlx::query!(
                "UPDATE account_roles r SET expires_at = u.ends, reminded_at = NULL
                 FROM UNNEST($1::bigint[], $2::text[], $3::timestamptz[], $4::timestamptz[]) AS u (holder, role, ends, granted)
                 WHERE r.account_id = u.holder AND r.role = u.role AND r.granted_at = u.granted",
                &holders,
                &roles,
                &ends as &[Option<Time>],
                &at,
            )
            .execute(&mut **tx)
            .await?,
            On::Profile => sqlx::query!(
                "UPDATE profile_roles r SET expires_at = u.ends, reminded_at = NULL
                 FROM UNNEST($1::bigint[], $2::text[], $3::timestamptz[], $4::timestamptz[]) AS u (holder, role, ends, granted)
                 WHERE r.profile_id = u.holder AND r.role = u.role AND r.granted_at = u.granted",
                &holders,
                &roles,
                &ends as &[Option<Time>],
                &at,
            )
            .execute(&mut **tx)
            .await?,
        };
        import.report.counts(on.name()).imported += done.rows_affected();
    }
    Ok(())
}

/// Deletes the importer's rows of `removing`.
async fn delete(
    import: &mut Import<'_>,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    removing: &[&(i64, Id, String, Time)],
) -> anyhow::Result<()> {
    for chunk in removing.chunks(BATCH as usize) {
        let holders: Vec<i64> = chunk.iter().map(|d| d.1.get()).collect();
        let roles: Vec<String> = chunk.iter().map(|d| d.2.clone()).collect();
        let at: Vec<Time> = chunk.iter().map(|d| d.3).collect();
        let done = match on {
            On::Account => sqlx::query!(
                "DELETE FROM account_roles r
                 USING UNNEST($1::bigint[], $2::text[], $3::timestamptz[]) AS u (holder, role, granted)
                 WHERE r.account_id = u.holder AND r.role = u.role AND r.granted_at = u.granted",
                &holders,
                &roles,
                &at,
            )
            .execute(&mut **tx)
            .await?,
            On::Profile => sqlx::query!(
                "DELETE FROM profile_roles r
                 USING UNNEST($1::bigint[], $2::text[], $3::timestamptz[]) AS u (holder, role, granted)
                 WHERE r.profile_id = u.holder AND r.role = u.role AND r.granted_at = u.granted",
                &holders,
                &roles,
                &at,
            )
            .execute(&mut **tx)
            .await?,
        };
        import.report.counts(on.name()).removed += done.rows_affected();
    }
    Ok(())
}

/// Writes what is the importer's after the run, and forgets the holders it
/// has nothing of left.
async fn remember(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    now: BTreeMap<i64, (Id, GrantedRoles)>,
) -> anyhow::Result<()> {
    let (kept, dropped): (Vec<_>, Vec<_>) = now
        .into_iter()
        .partition(|(_, (_, g))| !g.roles.is_empty() || !g.removed.is_empty());
    for chunk in kept.chunks(BATCH as usize) {
        let legacy: Vec<i64> = chunk.iter().map(|k| k.0).collect();
        let ids: Vec<i64> = chunk.iter().map(|k| k.1.0.get()).collect();
        let written: Vec<String> = chunk
            .iter()
            .map(|k| serde_json::to_string(&k.1.1))
            .collect::<Result<_, _>>()?;
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id, written)
             SELECT $1, u.legacy, u.id, u.written::jsonb
             FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (legacy, id, written)
             ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, written = EXCLUDED.written
                 WHERE (import_ids.id, import_ids.written) IS DISTINCT FROM (EXCLUDED.id, EXCLUDED.written)",
            on.name(),
            &legacy,
            &ids,
            &written,
        )
        .execute(&mut **tx)
        .await?;
    }
    let dropped: Vec<i64> = dropped.iter().map(|d| d.0).collect();
    sqlx::query!(
        "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        on.name(),
        &dropped,
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Roles from UNA, never wider than UNA's access, given where UNA gives
/// them.
///
/// To the account itself (`account_role`), which holds them whichever
/// profile it acts as: Studio's Master (an operator, `sys_accounts.role &
/// 2`, whose Studio roles in `sys_std_roles_members` hold the bit of role
/// 1, Master) is `admin`; an operator without Master gets no member role
/// (`operator_without_master`); a UNA too old to have Studio roles gave
/// every operator all of Studio, so there each one is `admin`
/// (`operator_without_studio_roles`). UNA's account profile (`system`) is
/// always level 2, *Account*, which una-rs gives every account acting as
/// no profile: a level assigned to it, which UNA doesn't count, isn't
/// imported (`level_on_account_profile`).
///
/// To each person and organization profile (`profile_role`), which holds
/// them while it acts: the level it has now ([`current_levels`]), level 7
/// and 8 (moderators and administrators, who have no Studio) as
/// `moderator`, 9 as `premium`. A role on one profile isn't given to the
/// account's others. Level 6 suspends its profile (`profiles`), not the
/// account.
///
/// Both follow A1's rules ([`plan`]). The site's last permanent admin
/// keeps the role (`last_admin_kept`). Counted besides: `admin` rows on
/// accounts that UNA doesn't give, left by an earlier version or given
/// here without an account (`admin_wider_than_una`), and a site left with
/// no permanent admin (`no_permanent_admin`).
pub(crate) async fn roles(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = On::Account.name();
    // Both are reported, also when a run has nothing for one.
    import.report.counts(name);
    import.report.counts(On::Profile.name());
    // What UNA gives each of its accounts, and each of its profiles.
    let accounts_given = accounts_given(import).await?;
    let profiles_given = profiles_given(import);

    // Every holder to look at: those UNA gives a role and those the
    // importer gave one, as they are here.
    let account_records = granted_before(import, On::Account).await?;
    let profile_records = granted_before(import, On::Profile).await?;
    let accounts = holders(import, Entity::Account, &accounts_given, &account_records);
    let profiles = holders(import, Entity::Profile, &profiles_given, &profile_records);

    let mut tx = import.state.db().rw().begin().await?;
    // The admins first, once, in the order every change of them takes
    // them, so this can't deadlock with one; what the step decides about
    // them later reads these.
    let guarded = una_acl::lock_guarded(&mut tx).await?;
    let ids: Vec<i64> = accounts.values().map(|id| id.get()).collect();
    let account_rows = rows_of(&mut tx, On::Account, &ids).await?;
    let ids: Vec<i64> = profiles.values().map(|id| id.get()).collect();
    let profile_rows = rows_of(&mut tx, On::Profile, &ids).await?;
    let gone = gone(&mut *tx, &ids).await?;
    let mut for_accounts = plan(
        import,
        On::Account,
        &accounts_given,
        account_records,
        &accounts,
        &account_rows,
        // An account deleted here keeps the roles it had, which nobody
        // can use.
        &HashSet::new(),
    );
    let mut for_profiles = plan(
        import,
        On::Profile,
        &profiles_given,
        profile_records,
        &profiles,
        &profile_rows,
        &gone,
    );

    let given_admin = insert(import, &mut tx, On::Account, &mut for_accounts).await?;
    let given_admin_profiles = insert(import, &mut tx, On::Profile, &mut for_profiles).await?;
    let mut grants = permanent_grants(
        &mut tx,
        guarded.admin_grants,
        &given_admin,
        &given_admin_profiles,
    )
    .await?;
    update(import, &mut tx, On::Account, &for_accounts).await?;
    update(import, &mut tx, On::Profile, &for_profiles).await?;
    // After the roles the run gave, which may give the site another
    // admin: its last permanent one keeps the role.
    for (on, plan) in [
        (On::Account, &mut for_accounts),
        (On::Profile, &mut for_profiles),
    ] {
        remove_roles(import, &mut tx, on, plan, &mut grants).await?;
    }

    // `admin` held by imported accounts that UNA doesn't make Master, not
    // the importer's and given by no account here: an earlier version's,
    // or `una admin`'s.
    let ours: HashSet<i64> = for_accounts
        .now
        .values()
        .filter(|(_, g)| g.roles.contains_key(roles::ADMIN))
        .map(|(id, _)| id.get())
        .collect();
    let masters: HashSet<i64> = accounts_given
        .iter()
        .filter(|(_, roles)| roles.contains_key(roles::ADMIN))
        .filter_map(|(legacy, _)| import.id(Entity::Account, *legacy))
        .map(Id::get)
        .collect();
    remember(&mut tx, On::Account, for_accounts.now).await?;
    remember(&mut tx, On::Profile, for_profiles.now).await?;
    report_admins(import, &mut tx, &ours, &masters).await?;
    count_roles(import, &mut tx, On::Account, &accounts_given, &accounts).await?;
    count_roles(import, &mut tx, On::Profile, &profiles_given, &profiles).await?;
    tx.commit().await?;
    Ok(())
}

/// Counts the roles UNA gives that their holders have, read back from the
/// table: one nothing accounts for shows in the report.
async fn count_roles(
    import: &mut Import<'_>,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    given: &Given,
    holders: &BTreeMap<i64, Id>,
) -> anyhow::Result<()> {
    let ids: Vec<i64> = holders.values().map(|id| id.get()).collect();
    let rows = rows_of(tx, on, &ids).await?;
    let here = given
        .iter()
        .filter_map(|(legacy, roles)| Some((holders.get(legacy)?.get(), roles)))
        .flat_map(|(holder, roles)| roles.keys().map(move |role| (holder, (*role).to_owned())))
        .filter(|key| rows.contains_key(key))
        .count();
    let read = import.report.counts(on.name()).read;
    import.report.hold(on.name(), read as i64, here as i64);
    Ok(())
}

fn give(given: &mut Given, holder: i64, role: &'static str, until: Option<Time>) {
    given
        .entry(holder)
        .or_default()
        .entry(role)
        .and_modify(|end| *end = later(*end, until))
        .or_insert(until);
}

/// What UNA gives each of its accounts: Studio's Master is `admin`.
async fn accounts_given(import: &mut Import<'_>) -> anyhow::Result<Given> {
    let name = On::Account.name();
    let mut accounts_given: Given = BTreeMap::new();
    let operators: Vec<i64> = sqlx::query("SELECT id FROM sys_accounts WHERE role & 2 <> 0")
        .fetch_all(&import.source)
        .await?
        .iter()
        .map(|r| int(r, "id"))
        .collect();
    let studio: Option<HashMap<i64, i64>> =
        if crate::media::table_exists(import, "sys_std_roles_members").await? {
            Some(
                sqlx::query("SELECT account_id, role FROM sys_std_roles_members")
                    .fetch_all(&import.source)
                    .await?
                    .iter()
                    .map(|r| (int(r, "account_id"), int(r, "role")))
                    .collect(),
            )
        } else {
            None
        };
    // Studio roles are a mask of their ids, `1 << (id - 1)`. Master is id 1,
    // as UNA has it (`BX_DOL_STUDIO_ROLE_MASTER`), whatever a role is
    // named.
    let master_bit = 1_i64;
    for operator in operators {
        if import.id(Entity::Account, operator).is_none() {
            continue;
        }
        match &studio {
            None => {
                import.report.note(name, "operator_without_studio_roles");
                give(&mut accounts_given, operator, roles::ADMIN, None);
            }
            Some(members) => {
                if members
                    .get(&operator)
                    .is_some_and(|bits| bits & master_bit != 0)
                {
                    give(&mut accounts_given, operator, roles::ADMIN, None);
                } else {
                    import.report.note(name, "operator_without_master");
                }
            }
        }
    }
    // Once for each imported account whose account profile has a level
    // in effect (begun, not ended), however many rows say so.
    let on_account_profiles = sqlx::query(
        "SELECT DISTINCT p.account_id FROM sys_acl_levels_members m
         JOIN sys_profiles p ON p.id = m.IDMember AND p.type = 'system'
         WHERE (m.DateStarts IS NULL OR m.DateStarts <= NOW())
           AND (m.DateExpires IS NULL OR m.DateExpires > NOW())",
    )
    .fetch_all(&import.source)
    .await
    .context("reading UNA's membership levels")?;
    for row in on_account_profiles {
        if import
            .id(Entity::Account, int(&row, "account_id"))
            .is_some()
        {
            import.report.note(name, "level_on_account_profile");
        }
    }
    Ok(accounts_given)
}

/// What UNA gives each of its profiles: the role of the level it has.
fn profiles_given(import: &Import<'_>) -> Given {
    let mut profiles_given: Given = BTreeMap::new();
    let mut levels: Vec<(i64, ProfileLevel)> = import
        .profile_levels
        .iter()
        .map(|(p, l)| (*p, *l))
        .collect();
    levels.sort_unstable_by_key(|l| l.0);
    for (profile, level) in levels {
        // UNA counts a level only on a confirmed account.
        if !level.confirmed {
            continue;
        }
        if let Some(role) = map::level_role(level.level) {
            give(
                &mut profiles_given,
                profile,
                role,
                level.until.and_then(time),
            );
        }
    }
    profiles_given
}

/// Every holder to look at: those UNA gives a role and those the importer
/// gave one, as they are here.
fn holders(
    import: &Import<'_>,
    entity: Entity,
    given: &Given,
    records: &HashMap<i64, (Id, GrantedRoles)>,
) -> BTreeMap<i64, Id> {
    let mut holders: BTreeMap<i64, Id> = given
        .keys()
        .filter_map(|legacy| Some((*legacy, import.id(entity, *legacy)?)))
        .collect();
    for (legacy, (id, _)) in records {
        holders.entry(*legacy).or_insert(*id);
    }
    holders
}

/// Permanent admins the run gave, on active accounts (and active
/// profiles, which alone can use a profile's grant): the site has
/// them too when it decides whose admin role may go.
async fn permanent_grants(
    tx: &mut PgConnection,
    mut grants: Vec<una_acl::AdminGrant>,
    given_admin: &[i64],
    given_admin_profiles: &[i64],
) -> anyhow::Result<Vec<una_acl::AdminGrant>> {
    for r in sqlx::query!(
        r#"SELECT id AS "id: Id" FROM accounts WHERE id = ANY($1) AND status = 'active'"#,
        given_admin,
    )
    .fetch_all(&mut *tx)
    .await?
    {
        grants.push(una_acl::AdminGrant {
            to: una_acl::Grantee::Account(r.id),
            account: r.id,
            permanent: true,
        });
    }
    for r in sqlx::query!(
        r#"SELECT p.id AS "profile: Id", p.account_id AS "account: Id"
           FROM profiles p JOIN accounts a ON a.id = p.account_id
           WHERE p.id = ANY($1) AND a.status = 'active' AND p.status = 'active'"#,
        given_admin_profiles,
    )
    .fetch_all(&mut *tx)
    .await?
    {
        grants.push(una_acl::AdminGrant {
            to: una_acl::Grantee::Profile(r.profile),
            account: r.account,
            permanent: true,
        });
    }
    Ok(grants)
}

/// Removes the roles a plan takes away, but the site's last permanent
/// admin's.
async fn remove_roles(
    import: &mut Import<'_>,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    on: On,
    plan: &mut Plan,
    grants: &mut Vec<una_acl::AdminGrant>,
) -> anyhow::Result<()> {
    let mut removing: Vec<&(i64, Id, String, Time)> = Vec::new();
    for delete in &plan.deletes {
        if delete.2 != roles::ADMIN {
            removing.push(delete);
            continue;
        }
        let losing = on.grantee(delete.1);
        let Some(account) = grants.iter().find(|g| g.to == losing).map(|g| g.account) else {
            // Not an active account's: nobody counts it.
            removing.push(delete);
            continue;
        };
        let stays = grants
            .iter()
            .any(|g| g.account == account && g.to != losing && g.permanent);
        if !stays && una_acl::last_permanent_admin(&una_acl::admin_holders(grants), account) {
            import.report.note(on.name(), "last_admin_kept");
            if let Some(entry) = plan.now.get_mut(&delete.0) {
                entry.1.roles.insert(delete.2.clone(), delete.3);
            }
        } else {
            grants.retain(|g| g.to != losing);
            removing.push(delete);
        }
    }
    delete(import, tx, on, &removing).await?;
    Ok(())
}

async fn report_admins(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    ours: &HashSet<i64>,
    masters: &HashSet<i64>,
) -> anyhow::Result<()> {
    let name = On::Account.name();
    let admins = sqlx::query_scalar!(
        "SELECT r.account_id FROM account_roles r JOIN import_ids i ON i.entity = 'account' AND i.id = r.account_id
         WHERE r.role = $1 AND r.granted_by IS NULL",
        roles::ADMIN,
    )
    .fetch_all(&mut *tx)
    .await?;
    for account in admins {
        if !ours.contains(&account) && !masters.contains(&account) {
            import.report.note(name, "admin_wider_than_una");
        }
    }
    // A report, not a decision: a plain read.
    let any_permanent = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM account_roles r JOIN accounts a ON a.id = r.account_id
                          WHERE r.role = $1 AND r.expires_at IS NULL AND a.status = 'active')
               OR EXISTS (SELECT 1 FROM profile_roles r JOIN accounts a ON a.id = r.account_id
                          JOIN profiles p ON p.id = r.profile_id AND p.status = 'active'
                          WHERE r.role = $1 AND r.expires_at IS NULL AND a.status = 'active') AS "any!""#,
        roles::ADMIN,
    )
    .fetch_one(&mut *tx)
    .await?;
    if !any_permanent {
        import.report.note(name, "no_permanent_admin");
    }
    Ok(())
}

#[cfg(test)]
mod level_tests {
    use super::{Level, LevelRow, confirmed, current_level};

    const DAY: i64 = 86_400;

    fn row(level: i64, starts: i64, expires: Option<i64>) -> LevelRow {
        LevelRow {
            level,
            starts,
            expires,
        }
    }

    /// As UNA's `getLevelCurrent` and `getMemberMembershipInfo`: the
    /// latest begun of the rows in effect, its end run on through rows of
    /// the same level that follow it, a queued one not in effect yet.
    #[test]
    fn a_level_is_what_una_has_in_effect() {
        let now = 100 * DAY;
        // Queued: not yet.
        assert_eq!(current_level(&[row(9, now + DAY, None)], now), None);
        // Back to back: premium until the second ends; then a moderator
        // level that starts as it ends doesn't run it on.
        let rows = [
            row(9, now - DAY, Some(now + DAY)),
            row(9, now + DAY, Some(now + 3 * DAY)),
            row(7, now + 3 * DAY, None),
        ];
        assert_eq!(
            current_level(&rows, now),
            Some(Level {
                level: 9,
                until: Some(now + 3 * DAY)
            })
        );
        // A gap ends it.
        let rows = [
            row(9, now - DAY, Some(now + DAY)),
            row(9, now + 2 * DAY, None),
        ];
        assert_eq!(
            current_level(&rows, now),
            Some(Level {
                level: 9,
                until: Some(now + DAY)
            })
        );
        // Followed by one with no end: no end.
        let rows = [row(9, now - DAY, Some(now + DAY)), row(9, now + DAY, None)];
        assert_eq!(
            current_level(&rows, now),
            Some(Level {
                level: 9,
                until: None
            })
        );
        // Two in effect: the latest begun.
        let rows = [row(7, now - 2 * DAY, None), row(9, now - DAY, None)];
        assert_eq!(
            current_level(&rows, now),
            Some(Level {
                level: 9,
                until: None
            })
        );
    }

    /// Begun at once: the lower level, never the wider one.
    #[test]
    fn a_tie_takes_the_lower_level() {
        let now = 100 * DAY;
        let rows = [row(9, now - DAY, None), row(7, now - DAY, None)];
        assert_eq!(
            current_level(&rows, now),
            Some(Level {
                level: 7,
                until: None
            })
        );
    }

    /// The level queries never take `UNIX_TIMESTAMP` of a date column:
    /// after 2038 it is NULL on MariaDB before 11.5 and 0 on MySQL 5.7, and
    /// a premium level running to 2099 would read as ended. (The fixture's
    /// MariaDB is newer, so a row can't show it.) They read only the
    /// profiles a person acts as.
    #[test]
    fn level_times_go_past_2038() {
        for sql in [super::LEVELS, super::LEVELS_WITH_PHONE] {
            let squashed: String = sql.split_whitespace().collect::<Vec<_>>().join(" ");
            for column in ["DateStarts", "DateExpires"] {
                assert!(
                    !squashed.contains(&format!("UNIX_TIMESTAMP(m.{column})")),
                    "{squashed}"
                );
                assert!(
                    squashed.contains(&format!(
                        "TIMESTAMPDIFF(SECOND, '1970-01-01 00:00:00', m.{column})"
                    )),
                    "{squashed}"
                );
            }
            assert!(
                squashed.contains("p.type IN ('bx_persons', 'bx_organizations')"),
                "{squashed}"
            );
        }
    }

    #[test]
    fn confirmation_follows_the_sites_option() {
        assert!(confirmed("none", false, false));
        assert!(confirmed("email", true, false) && !confirmed("email", false, true));
        assert!(confirmed("phone", false, true) && !confirmed("phone", true, false));
        assert!(
            !confirmed("email_and_phone", true, false) && confirmed("email_and_phone", true, true)
        );
        assert!(
            confirmed("email_or_phone", false, true) && !confirmed("email_or_phone", false, false)
        );
        assert!(!confirmed("something else", true, true));
    }
}

/// Follows, friendships and requests (see `marks::graph`), and then each
/// profile's counts of them, made equal to the rows. A count that is right
/// already isn't written.
pub(crate) async fn graph(import: &mut Import<'_>) -> anyhow::Result<()> {
    crate::marks::graph(import).await?;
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
                 followers = EXCLUDED.followers, following = EXCLUDED.following, friends = EXCLUDED.friends
             WHERE (profile_stats.followers, profile_stats.following, profile_stats.friends)
                   IS DISTINCT FROM (EXCLUDED.followers, EXCLUDED.following, EXCLUDED.friends)",
            chunk,
        )
        .execute(import.state.db().rw())
        .await?;
    }
    Ok(())
}

/// Group owners, members, requests and roles. Someone banned from a group,
/// in UNA (`marks::ties`, which runs first and lifts the bans UNA lifted)
/// or here, stays banned whatever UNA's list of members says, and a
/// profile deleted here joins nothing again. A row that is already as UNA
/// has it isn't written.
pub(crate) async fn members(import: &mut Import<'_>) -> anyhow::Result<()> {
    let owners = sqlx::query(
        "SELECT p.id AS group_id, d.author FROM sys_profiles p JOIN bx_groups_data d ON d.id = p.content_id
         WHERE p.type = 'bx_groups'",
    )
    .fetch_all(&import.source)
    .await;
    let owners = rows_if_installed(owners)?;
    // Read whole or not at all: without them every admin would be written
    // as a member.
    let admins = sqlx::query("SELECT group_profile_id, fan_id, role FROM bx_groups_admins")
        .fetch_all(&import.source)
        .await;
    let roles: HashMap<(i64, i64), i64> = rows_if_installed(admins)?
        .iter()
        .map(|r| {
            (
                (int(r, "group_profile_id"), int(r, "fan_id")),
                int(r, "role"),
            )
        })
        .collect();
    let fans = sqlx::query(
        "SELECT f.initiator, f.content, f.mutual, f.added, p.type AS content_type
         FROM bx_groups_fans f LEFT JOIN sys_profiles p ON p.id = f.content",
    )
    .fetch_all(&import.source)
    .await;
    let fans = rows_if_installed(fans)?;
    let mut tx = import.state.db().rw().begin().await?;
    let mut people: Vec<i64> = owners
        .iter()
        .map(|r| int(r, "author"))
        .chain(fans.iter().map(|r| int(r, "initiator")))
        .filter_map(|legacy| import.id(Entity::Profile, legacy))
        .map(Id::get)
        .collect();
    people.sort_unstable();
    people.dedup();
    let gone = gone(&mut *tx, &people).await?;
    for row in &owners {
        let (Some(group), Some(owner)) = (
            import.id(Entity::Profile, int(row, "group_id")),
            import.id(Entity::Profile, int(row, "author")),
        ) else {
            continue;
        };
        if gone.contains(&owner) {
            continue;
        }
        sqlx::query!(
            "INSERT INTO group_members (group_id, profile_id, role, status, joined_at)
             VALUES ($1, $2, 'owner', 'active', now())
             ON CONFLICT (group_id, profile_id) DO UPDATE SET role = 'owner', status = 'active'
                 WHERE (group_members.role, group_members.status) IS DISTINCT FROM ('owner', 'active')",
            group.get(),
            owner.get(),
        )
        .execute(&mut *tx)
        .await?;
    }
    let mut brought = Vec::new();
    for row in &fans {
        brought.extend(member(import, &mut tx, row, &roles, &gone).await?);
    }
    let groups: Vec<i64> = import
        .groups
        .keys()
        .filter_map(|g| import.id(Entity::Profile, *g))
        .map(Id::get)
        .collect();
    sqlx::query!(
        "UPDATE groups g SET member_count = n.members
         FROM (SELECT x.id, (SELECT count(*) FROM group_members m
                             WHERE m.group_id = x.id AND m.status = 'active')::int AS members
               FROM UNNEST($1::bigint[]) AS x (id)) n
         WHERE g.id = n.id AND g.member_count <> n.members",
        &groups
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    count_members(import, &brought).await
}

/// Counts UNA's memberships, and those of them that are here, read back
/// from the table.
async fn count_members(import: &mut Import<'_>, brought: &[(Id, Id)]) -> anyhow::Result<()> {
    // The member's row of each two, and what a group asked of someone.
    let source = count_if_installed(
        &import.source,
        "SELECT COUNT(*) FROM bx_groups_fans f LEFT JOIN sys_profiles p ON p.id = f.content
         WHERE p.type = 'bx_groups' OR f.mutual = 0",
    )
    .await?;
    let (mut here, mut banned) = (0, 0);
    for chunk in brought.chunks(5_000) {
        let groups: Vec<i64> = chunk.iter().map(|b| b.0.get()).collect();
        let members: Vec<i64> = chunk.iter().map(|b| b.1.get()).collect();
        // A ban is a row of the same table, and no membership.
        let held = sqlx::query!(
            r#"SELECT count(*) FILTER (WHERE x.status <> 'banned') AS "here!",
                      count(*) FILTER (WHERE x.status = 'banned') AS "banned!"
               FROM UNNEST($1::bigint[], $2::bigint[]) AS u (g, m)
               JOIN group_members x ON x.group_id = u.g AND x.profile_id = u.m"#,
            &groups,
            &members,
        )
        .fetch_one(import.state.db().rw())
        .await?;
        here += held.here;
        banned += held.banned;
    }
    if banned > 0 {
        let skipped = &mut import.report.counts(MEMBER).skipped;
        *skipped.entry("banned").or_default() += banned as u64;
    }
    import.report.hold(MEMBER, source, here);
    Ok(())
}

/// What memberships of groups are counted as.
const MEMBER: &str = "group_member";

/// Brings one of UNA's memberships; answers the group and the member here.
async fn member(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    row: &MySqlRow,
    roles: &HashMap<(i64, i64), i64>,
    gone: &HashSet<Id>,
) -> anyhow::Result<Option<(Id, Id)>> {
    let name = MEMBER;
    let (member, group) = (int(row, "initiator"), int(row, "content"));
    // Accepted fans have a row each way; read the member's. The group's
    // alone is an invitation nobody has answered.
    if text(row, "content_type") != "bx_groups" {
        if int(row, "mutual") == 0 {
            import.report.counts(name).read += 1;
            let of_group = import.groups.contains_key(&member);
            let reason = if of_group {
                "invited_by_group"
            } else {
                "no_profile"
            };
            import.report.skip(name, reason);
        }
        return Ok(None);
    }
    import.report.counts(name).read += 1;
    if import.deleted_groups.contains(&group) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(None);
    }
    let (Some(group_id), Some(member_id)) = (
        import.id(Entity::Profile, group),
        import.id(Entity::Profile, member),
    ) else {
        import.report.skip(name, "no_profile");
        return Ok(None);
    };
    if gone.contains(&member_id) {
        import.report.skip(name, "deleted_in_una_rs");
        return Ok(None);
    }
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
                 role = EXCLUDED.role, status = EXCLUDED.status
                 WHERE group_members.status <> 'banned' AND group_members.role <> 'owner'
                   AND (group_members.role, group_members.status) IS DISTINCT FROM (EXCLUDED.role, EXCLUDED.status)",
            group_id.get(),
            member_id.get(),
            role,
            status,
            time(int(row, "added")),
        )
        .execute(&mut *tx)
        .await?;
    import.report.counts(name).imported += 1;
    Ok(Some((group_id, member_id)))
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
