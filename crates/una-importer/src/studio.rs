//! UNA's Studio roles (`sys_std_roles`, the actions they hold in
//! `sys_std_roles_actions2roles`, and who holds them in
//! `sys_std_roles_members`) as Studio roles of the accounts, never wider than
//! UNA's (docs/access-model.md, "Importing UNA").

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use anyhow::Context as _;
use una_acl::{OPERATOR, OWNER};
use una_core::Id;

use crate::Import;
use crate::map::Entity;
use crate::people::GrantedRoles;
use crate::source::{count_if_installed, int, text};

/// UNA's Master is role 1, whatever it is named (`BX_DOL_STUDIO_ROLE_MASTER`).
const MASTER: i64 = 1;

/// The Studio permission each of UNA's actions is.
fn action_permission(action: &str) -> Option<&'static str> {
    Some(match action {
        "use appearance" => una_admin::permissions::APPEARANCE,
        "use structure" => una_admin::permissions::STRUCTURE,
        "use content" => una_admin::permissions::CONTENT,
        "use users" => una_admin::permissions::USERS,
        "use configuration" => una_admin::permissions::CONFIGURATION,
        "use extensions" => una_admin::permissions::EXTENSIONS,
        "use integrations" => una_admin::permissions::INTEGRATIONS,
        "manage roles" => una_admin::permissions::ROLES,
        "manage apps" => una_admin::permissions::APPS,
        _ => return None,
    })
}

/// A Studio role's key here for UNA's role `name`: the name in lower case,
/// with `_` for what a key can't hold; `None` when that leaves no key, or
/// one of a built-in role UNA's isn't.
fn role_key(name: &str) -> Option<String> {
    let key: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '_'
            }
        })
        .collect();
    let ok = (2..=32).contains(&key.len()) && key.starts_with(|c: char| c.is_ascii_lowercase());
    (ok && key != OWNER).then_some(key)
}

/// What the importer remembers of a Studio role it wrote
/// (`import_ids.written` of `studio_role`, keyed by UNA's role id).
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct WrittenRole {
    key: String,
    /// What it last made the role hold: the role follows UNA while it
    /// holds that.
    permissions: BTreeSet<String>,
    /// The importer added the role, so a `--full` run may take it away.
    #[serde(default)]
    created: bool,
}

/// What `operator` holds on a new site (the migration's): UNA's operator.
const OPERATOR_DEFAULT: [&str; 7] = [
    una_admin::permissions::APPEARANCE,
    una_admin::permissions::STRUCTURE,
    una_admin::permissions::CONTENT,
    una_admin::permissions::USERS,
    una_admin::permissions::CONFIGURATION,
    una_admin::permissions::EXTENSIONS,
    una_admin::permissions::INTEGRATIONS,
];

/// UNA's Studio roles and their holders. Master (role 1) is `owner`, as
/// well as `admin` among the member roles ([`crate::people::roles`]);
/// UNA's `operator` is the built-in `operator`; a role a site made in UNA
/// is a Studio role of the same name here. Each holds the Studio
/// permissions its actions name (`use <category>`, `manage roles`, `manage
/// apps`); an action with none here (`use mcp`) is counted
/// (`studio_action_unmapped`). A role's permissions follow UNA while they
/// are what the importer last wrote (or, for `operator`, the built-in
/// default): one changed here stays (`studio_role_changed_in_una_rs`). A
/// role of the name that the importer never wrote is the site's: UNA's
/// holders are given it only while it holds no more than UNA's role, and
/// otherwise not (`studio_role_not_ours_not_granted`).
///
/// Operators (`sys_accounts.role & 2`) get the roles of their bits in
/// `sys_std_roles_members`; one with none gets no Studio role
/// (`operator_without_studio_role`), and a UNA too old to have Studio
/// roles gave every operator all of Studio, so there each one is `owner`
/// (`operator_without_studio_roles`). As for member roles, the importer
/// writes only the grants it inserted itself and remembers each with its
/// `granted_at`; a `--full` run takes away what UNA took away, a role
/// someone took away here isn't given again (`role_removed_in_una_rs`),
/// and the site's last owner keeps the role (`last_owner_kept`). Like every
/// import it emails nobody; the report counts the owners it gave and took
/// (`owner_given`, `owner_taken`), and Studio's audit log records each.
/// Without the actions tables nothing a role holds is written
/// (`studio_actions_unknown`).
pub(crate) async fn studio_roles(import: &mut Import<'_>) -> anyhow::Result<()> {
    let una = read_una(import).await?;
    let titles = crate::content::translations(
        import,
        &una.roles.values().map(|r| r.1.clone()).collect::<Vec<_>>(),
    )
    .await?;
    let written = read_written(import).await?;

    let acl = import.state.ext::<una_acl::Acl>();
    let mut tx = import.state.db().rw().begin().await?;
    // The admins and owners first, in the order every change of them
    // takes them; what the step decides about owners reads these.
    let owners = una_acl::lock_guarded(&mut tx).await?.owners;
    let (keys, remember) = write_roles(import, &mut tx, &una, &titles, &written).await?;
    let mut given = operator_roles(import, &una, &keys).await?;
    leave_out_deleted(import, &mut tx, &mut given).await?;
    let granted = read_granted(&mut tx).await?;
    let mut owners = Owners {
        holders: owners,
        added: Vec::new(),
        removed: Vec::new(),
    };
    let now = grant(import, &mut tx, &given, granted, &mut owners).await?;
    // An import emails nobody: the report counts the owners it changed, and
    // Studio's audit log has each.
    for (accounts, action, note) in [
        (&owners.added, "studio_role.grant", "owner_given"),
        (&owners.removed, "studio_role.revoke", "owner_taken"),
    ] {
        for account in accounts {
            import.report.note(GRANTS, note);
            una_acl::audit_owner_change_in(
                &mut tx,
                import.state.ids(),
                None,
                *account,
                action,
                serde_json::json!({ "role": OWNER, "by": "import" }),
            )
            .await?;
        }
    }
    remember_grants(&mut tx, &now).await?;
    remember_roles(import, &mut tx, &una, &remember, &written).await?;
    count_held(import, &mut tx, &una, &keys, &given).await?;
    tx.commit().await?;
    acl.reload(import.state.db()).await?;
    Ok(())
}

/// Takes the accounts deleted here out of `given`: their roles went with
/// them, and UNA gives them none here (`deleted_in_una_rs`).
async fn leave_out_deleted(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    given: &mut BTreeMap<i64, BTreeSet<String>>,
) -> anyhow::Result<()> {
    let holders: HashMap<i64, i64> = given
        .keys()
        .filter_map(|legacy| Some((import.id(Entity::Account, *legacy)?.get(), *legacy)))
        .collect();
    let ids: Vec<i64> = holders.keys().copied().collect();
    let deleted = sqlx::query_scalar!(
        "SELECT id FROM accounts WHERE id = ANY($1) AND status = 'deleted'",
        &ids,
    )
    .fetch_all(&mut **tx)
    .await?;
    for account in deleted {
        for _ in given.remove(&holders[&account]).unwrap_or_default() {
            import.report.counts(GRANTS).read += 1;
            import.report.skip(GRANTS, "deleted_in_una_rs");
        }
    }
    Ok(())
}

/// Counts UNA's roles and grants that are here, read back from the tables.
async fn count_held(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    una: &Una,
    keys: &HashMap<i64, String>,
    given: &BTreeMap<i64, BTreeSet<String>>,
) -> anyhow::Result<()> {
    if una.has_roles {
        let source = count_if_installed(
            &import.source,
            // Master is `owner`, which is built in.
            "SELECT COUNT(*) FROM sys_std_roles WHERE id <> 1",
        )
        .await?;
        let here: HashSet<String> = sqlx::query_scalar!("SELECT key FROM studio_roles")
            .fetch_all(&mut **tx)
            .await?
            .into_iter()
            .collect();
        let brought = keys
            .iter()
            .filter(|(id, key)| **id != MASTER && here.contains(*key))
            .count();
        import.report.hold(ROLES, source, brought as i64);
    }
    let (accounts, roles): (Vec<i64>, Vec<String>) = given
        .iter()
        .filter_map(|(legacy, roles)| Some((import.id(Entity::Account, *legacy)?.get(), roles)))
        .flat_map(|(account, roles)| roles.iter().map(move |role| (account, role.clone())))
        .unzip();
    let here = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM UNNEST($1::bigint[], $2::text[]) AS u (account, role)
           JOIN account_studio_roles r ON r.account_id = u.account AND r.role = u.role"#,
        &accounts,
        &roles,
    )
    .fetch_one(&mut **tx)
    .await?;
    let read = import.report.counts(GRANTS).read;
    import.report.hold(GRANTS, read as i64, here);
    Ok(())
}

/// What Studio roles are counted and remembered as.
const ROLES: &str = "studio_role";
/// What grants of them are counted and remembered as.
const GRANTS: &str = "account_studio_role";

type Tx<'t> = sqlx::Transaction<'t, sqlx::Postgres>;

/// UNA's Studio roles, what they hold and who holds them.
struct Una {
    has_roles: bool,
    /// Without the actions UNA's roles hold, the importer doesn't know what
    /// they hold, and writes nothing of it.
    has_actions: bool,
    /// Id → (name, title key).
    roles: BTreeMap<i64, (String, String)>,
    actions: HashMap<i64, BTreeSet<&'static str>>,
    members: HashMap<i64, i64>,
}

async fn read_una(import: &mut Import<'_>) -> anyhow::Result<Una> {
    let has_roles = crate::media::table_exists(import, "sys_std_roles_members").await?
        && crate::media::table_exists(import, "sys_std_roles").await?;
    let mut una = Una {
        has_roles,
        has_actions: false,
        roles: BTreeMap::new(),
        actions: HashMap::new(),
        members: HashMap::new(),
    };
    if !has_roles {
        return Ok(una);
    }
    for r in sqlx::query("SELECT id, name, title FROM sys_std_roles ORDER BY id")
        .fetch_all(&import.source)
        .await?
    {
        una.roles
            .insert(int(&r, "id"), (text(&r, "name"), text(&r, "title")));
    }
    una.has_actions = crate::media::table_exists(import, "sys_std_roles_actions2roles").await?
        && crate::media::table_exists(import, "sys_std_roles_actions").await?;
    if una.has_actions {
        for r in sqlx::query(
            "SELECT r.role_id, a.name FROM sys_std_roles_actions2roles r
                 JOIN sys_std_roles_actions a ON a.id = r.action_id",
        )
        .fetch_all(&import.source)
        .await?
        {
            match action_permission(&text(&r, "name")) {
                Some(permission) => {
                    una.actions
                        .entry(int(&r, "role_id"))
                        .or_default()
                        .insert(permission);
                }
                None => import.report.note(ROLES, "studio_action_unmapped"),
            }
        }
    }
    for r in sqlx::query("SELECT account_id, role FROM sys_std_roles_members")
        .fetch_all(&import.source)
        .await?
    {
        una.members.insert(int(&r, "account_id"), int(&r, "role"));
    }
    Ok(una)
}

async fn read_written(import: &Import<'_>) -> anyhow::Result<HashMap<i64, WrittenRole>> {
    let name = ROLES;
    sqlx::query!(
        "SELECT legacy_id, written FROM import_ids WHERE entity = $1",
        name
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| {
        let role = match r.written {
            Some(w) => serde_json::from_value(w)
                .with_context(|| format!("reading UNA's Studio role {}", r.legacy_id))?,
            None => WrittenRole::default(),
        };
        Ok((r.legacy_id, role))
    })
    .collect::<anyhow::Result<_>>()
}

/// Writes UNA's roles here; answers UNA's role ids to the keys here
/// (Master's to `owner`) and the roles to remember.
async fn write_roles(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    una: &Una,
    titles: &HashMap<String, String>,
    written: &HashMap<i64, WrittenRole>,
) -> anyhow::Result<(HashMap<i64, String>, Vec<(i64, WrittenRole)>)> {
    let name = ROLES;
    let mut keys: HashMap<i64, String> = HashMap::from([(MASTER, OWNER.to_owned())]);
    let mut remember: Vec<(i64, WrittenRole)> = Vec::new();
    for (id, (una_name, title)) in &una.roles {
        if *id == MASTER {
            continue;
        }
        import.report.counts(name).read += 1;
        let Some(key) = role_key(una_name) else {
            import.report.skip(name, "unnamed");
            continue;
        };
        keys.insert(*id, key.clone());
        let held: BTreeSet<String> = una
            .actions
            .get(id)
            .map(|a| a.iter().map(|p| (*p).to_owned()).collect())
            .unwrap_or_default();
        // UNA's title is a language key, or the words themselves.
        let words = titles
            .get(title)
            .or_else(|| (!title.starts_with('_')).then_some(title))
            .filter(|t| !t.trim().is_empty());
        let props = una_acl::StudioRoleProps {
            title: words
                .cloned()
                .unwrap_or_else(|| una_name.clone())
                .chars()
                .take(100)
                .collect(),
            description: String::new(),
            position: i32::try_from(*id).unwrap_or(i32::MAX),
        };
        let before = written.get(id).filter(|w| w.key == key);
        let role = Role {
            key: &key,
            props: &props,
            held: &held,
            before,
        };
        let Some(created) = write_role(import, tx, una, &role).await? else {
            keys.remove(id);
            continue;
        };
        let Some(created) = created else {
            continue;
        };
        remember.push((
            *id,
            WrittenRole {
                key,
                permissions: held,
                created,
            },
        ));
    }
    Ok((keys, remember))
}

/// One of UNA's roles to write here.
struct Role<'r> {
    key: &'r str,
    props: &'r una_acl::StudioRoleProps,
    /// What UNA's role holds.
    held: &'r BTreeSet<String>,
    /// What the importer last wrote of it.
    before: Option<&'r WrittenRole>,
}

/// Creates the role or makes it hold what UNA's does. Answers `None` when
/// the role is the site's and not given to UNA's holders, `Some(None)` when
/// it is left as it is and not remembered, and otherwise whether the
/// importer created it.
async fn write_role(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    una: &Una,
    role: &Role<'_>,
) -> anyhow::Result<Option<Option<bool>>> {
    let name = ROLES;
    let acl = import.state.ext::<una_acl::Acl>();
    let Role {
        key,
        props,
        held,
        before,
    } = *role;
    let current: Option<BTreeSet<String>> = sqlx::query_scalar!(
        r#"SELECT ARRAY(SELECT permission FROM studio_role_permissions WHERE role = r.key
                            ORDER BY permission) AS "permissions!"
               FROM studio_roles r WHERE r.key = $1"#,
        key,
    )
    .fetch_optional(&mut **tx)
    .await?
    .map(|p| p.into_iter().collect());
    let Some(current) = current else {
        acl.create_studio_role_in(tx, key, props, held).await?;
        import.report.counts(name).imported += 1;
        return Ok(Some(Some(true)));
    };
    let ours = match before {
        Some(w) => current == w.permissions,
        None => {
            key == OPERATOR && current == OPERATOR_DEFAULT.iter().map(|p| (*p).to_owned()).collect()
        }
    };
    // A role of this name the importer never wrote is the
    // site's: UNA's holders get it only while it holds no more
    // than UNA's role, as far as the importer can tell.
    if before.is_none() && !ours && !(una.has_actions && current.is_subset(held)) {
        import.report.skip(name, "studio_role_not_ours_not_granted");
        return Ok(None);
    }
    if !una.has_actions {
        import.report.note(name, "studio_actions_unknown");
        return Ok(Some(None));
    }
    if !ours {
        import.report.note(name, "studio_role_changed_in_una_rs");
        return Ok(Some(None));
    }
    if current != *held {
        acl.set_studio_role_permissions_in(tx, key, held).await?;
        import.report.counts(name).imported += 1;
    }
    Ok(Some(Some(before.is_some_and(|w| w.created))))
}

/// What UNA gives each operator here.
async fn operator_roles(
    import: &mut Import<'_>,
    una: &Una,
    keys: &HashMap<i64, String>,
) -> anyhow::Result<BTreeMap<i64, BTreeSet<String>>> {
    let operators: Vec<i64> = sqlx::query("SELECT id FROM sys_accounts WHERE role & 2 <> 0")
        .fetch_all(&import.source)
        .await?
        .iter()
        .map(|r| int(r, "id"))
        .collect();
    let operators: HashSet<i64> = operators.into_iter().collect();
    let mut given: BTreeMap<i64, BTreeSet<String>> = BTreeMap::new();
    let grants = GRANTS;
    for operator in &operators {
        if import.id(Entity::Account, *operator).is_none() {
            continue;
        }
        if !una.has_roles {
            import.report.note(grants, "operator_without_studio_roles");
            given.entry(*operator).or_default().insert(OWNER.to_owned());
            continue;
        }
        let bits = una.members.get(operator).copied().unwrap_or(0);
        let mut roles = BTreeSet::new();
        for (id, _) in una.roles.iter().filter(|(id, _)| (1..=62).contains(*id)) {
            if bits & (1_i64 << (id - 1)) == 0 {
                continue;
            }
            if let Some(key) = keys.get(id) {
                roles.insert(key.clone());
            } else {
                import.report.counts(grants).read += 1;
                import.report.skip(grants, "role_not_brought");
            }
        }
        if roles.is_empty() {
            import.report.note(grants, "operator_without_studio_role");
        } else {
            given.insert(*operator, roles);
        }
    }
    for account in una.members.keys() {
        if !operators.contains(account) && import.id(Entity::Account, *account).is_some() {
            import.report.note(grants, "studio_role_without_operator");
        }
    }
    Ok(given)
}

/// What earlier runs granted.
async fn read_granted(tx: &mut Tx<'_>) -> anyhow::Result<HashMap<i64, (Id, GrantedRoles)>> {
    let grants = GRANTS;
    let mut granted: HashMap<i64, (Id, GrantedRoles)> = HashMap::new();
    for r in sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1",
        grants
    )
    .fetch_all(&mut **tx)
    .await?
    {
        let roles = match r.written {
            Some(w) => serde_json::from_value(w).with_context(|| {
                format!(
                    "reading what the importer granted UNA's operator {}",
                    r.legacy_id
                )
            })?,
            None => GrantedRoles::default(),
        };
        granted.insert(r.legacy_id, (Id::from_raw(r.id), roles));
    }
    Ok(granted)
}

/// The site's owners, and those the step gave and took.
struct Owners {
    holders: Vec<una_acl::Holder>,
    added: Vec<Id>,
    removed: Vec<Id>,
}

/// One account's grants: what UNA gives it, what the importer granted it
/// before, and the rows it has.
struct Grants<'g> {
    account: Id,
    gives: &'g BTreeSet<String>,
    before: &'g GrantedRoles,
    rows: &'g HashMap<(i64, String), chrono::DateTime<chrono::Utc>>,
}

impl Grants<'_> {
    fn row(&self, role: &str) -> Option<&chrono::DateTime<chrono::Utc>> {
        self.rows.get(&(self.account.get(), role.to_owned()))
    }
}

/// Grants what UNA gives and, on a full run, takes back what it took;
/// answers what the importer holds granted now.
async fn grant(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    given: &BTreeMap<i64, BTreeSet<String>>,
    mut granted: HashMap<i64, (Id, GrantedRoles)>,
    owners: &mut Owners,
) -> anyhow::Result<BTreeMap<i64, (Id, GrantedRoles)>> {
    let mut accounts: BTreeMap<i64, Id> = given
        .keys()
        .filter_map(|legacy| Some((*legacy, import.id(Entity::Account, *legacy)?)))
        .collect();
    for (legacy, (id, _)) in &granted {
        accounts.entry(*legacy).or_insert(*id);
    }
    let ids: Vec<i64> = accounts.values().map(|id| id.get()).collect();
    let mut rows: HashMap<(i64, String), chrono::DateTime<chrono::Utc>> = HashMap::new();
    for r in sqlx::query!(
        "SELECT account_id, role, granted_at FROM account_studio_roles WHERE account_id = ANY($1)",
        &ids,
    )
    .fetch_all(&mut **tx)
    .await?
    {
        rows.insert((r.account_id, r.role), r.granted_at);
    }
    let mut now: BTreeMap<i64, (Id, GrantedRoles)> = BTreeMap::new();
    let none = BTreeSet::new();
    for (legacy, account) in &accounts {
        let before = granted.remove(legacy).map(|g| g.1).unwrap_or_default();
        let grants = Grants {
            account: *account,
            gives: given.get(legacy).unwrap_or(&none),
            before: &before,
            rows: &rows,
        };
        let mine = &mut now
            .entry(*legacy)
            .or_insert_with(|| (*account, GrantedRoles::default()))
            .1;
        give(import, tx, &grants, mine, owners).await?;
        take_back(import, tx, &grants, mine, owners).await?;
    }
    Ok(now)
}

async fn give(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    grants: &Grants<'_>,
    mine: &mut GrantedRoles,
    owners: &mut Owners,
) -> anyhow::Result<()> {
    let account = &grants.account;
    for role in grants.gives {
        import.report.counts(GRANTS).read += 1;
        match (grants.before.roles.get(role), grants.row(role)) {
            (Some(at), Some(row)) if row == at => {
                mine.roles.insert(role.clone(), *at);
            }
            // Given again here since: no longer the importer's.
            (_, Some(_)) => {}
            (Some(_), None) => {
                import.report.skip(GRANTS, "role_removed_in_una_rs");
                mine.removed.insert(role.clone());
            }
            (None, None) if grants.before.removed.contains(role) => {
                import.report.skip(GRANTS, "role_removed_in_una_rs");
                mine.removed.insert(role.clone());
            }
            (None, None) => {
                let at = sqlx::query_scalar!(
                    "INSERT INTO account_studio_roles (account_id, role) VALUES ($1, $2)
                         ON CONFLICT (account_id, role) DO NOTHING RETURNING granted_at",
                    account.get(),
                    role,
                )
                .fetch_optional(&mut **tx)
                .await?;
                if let Some(at) = at {
                    import.report.counts(GRANTS).imported += 1;
                    mine.roles.insert(role.clone(), at);
                    if role == OWNER {
                        owner_given(tx, *account, owners).await?;
                    }
                }
            }
        }
    }
    Ok(())
}

async fn owner_given(tx: &mut Tx<'_>, account: Id, owners: &mut Owners) -> anyhow::Result<()> {
    owners.added.push(account);
    // Only an active account is an owner the site
    // can rely on, as `lock_guarded` counts them: a
    // locked one UNA made Master doesn't let the
    // last active owner go.
    let active = sqlx::query_scalar!(
        r#"SELECT status = 'active' AS "active!" FROM accounts WHERE id = $1"#,
        account.get(),
    )
    .fetch_one(&mut **tx)
    .await?;
    if active {
        owners.holders.push(una_acl::Holder {
            account,
            permanent: true,
        });
    }
    Ok(())
}

/// What the importer granted before and UNA gives no more: taken back on a
/// full run, kept otherwise.
async fn take_back(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    grants: &Grants<'_>,
    mine: &mut GrantedRoles,
    owners: &mut Owners,
) -> anyhow::Result<()> {
    let account = &grants.account;
    for (role, at) in &grants.before.roles {
        if grants.gives.contains(role) || grants.row(role) != Some(at) {
            continue;
        }
        if !import.full {
            mine.roles.insert(role.clone(), *at);
            continue;
        }
        if role == OWNER && una_acl::last_owner(&owners.holders, *account) {
            import.report.note(GRANTS, "last_owner_kept");
            mine.roles.insert(role.clone(), *at);
            continue;
        }
        let done = sqlx::query!(
                "DELETE FROM account_studio_roles WHERE account_id = $1 AND role = $2 AND granted_at = $3",
                account.get(),
                role,
                at,
            )
            .execute(&mut **tx)
            .await?;
        import.report.counts(GRANTS).removed += done.rows_affected();
        if role == OWNER && done.rows_affected() > 0 {
            owners.holders.retain(|o| o.account != *account);
            owners.removed.push(*account);
        }
    }
    Ok(())
}

async fn remember_grants(
    tx: &mut Tx<'_>,
    now: &BTreeMap<i64, (Id, GrantedRoles)>,
) -> anyhow::Result<()> {
    let grants = GRANTS;
    for (legacy, (id, roles)) in now {
        if roles.roles.is_empty() && roles.removed.is_empty() {
            sqlx::query!(
                "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = $2",
                grants,
                legacy
            )
            .execute(&mut **tx)
            .await?;
            continue;
        }
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id, written) VALUES ($1, $2, $3, $4)
             ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, written = EXCLUDED.written
                 WHERE (import_ids.id, import_ids.written) IS DISTINCT FROM (EXCLUDED.id, EXCLUDED.written)",
            grants,
            legacy,
            id.get(),
            serde_json::to_value(roles)?,
        )
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

/// The roles: remembered, and, on a full run, those the importer added
/// that UNA no longer has taken away while nobody holds them.
async fn remember_roles(
    import: &mut Import<'_>,
    tx: &mut Tx<'_>,
    una: &Una,
    remember: &[(i64, WrittenRole)],
    written: &HashMap<i64, WrittenRole>,
) -> anyhow::Result<()> {
    let name = ROLES;
    let acl = import.state.ext::<una_acl::Acl>();
    for (legacy, role) in remember {
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id, written) VALUES ($1, $2, $2, $3)
             ON CONFLICT (entity, legacy_id) DO UPDATE SET written = EXCLUDED.written
                 WHERE import_ids.written IS DISTINCT FROM EXCLUDED.written",
            name,
            legacy,
            serde_json::to_value(role)?,
        )
        .execute(&mut **tx)
        .await?;
    }
    if import.full {
        for (legacy, role) in written {
            if una.roles.contains_key(legacy) {
                continue;
            }
            if role.created {
                match acl.delete_studio_role_in(tx, &role.key).await {
                    Ok(()) => import.report.counts(name).removed += 1,
                    Err(una_core::Error::Conflict { .. }) => {
                        import.report.note(name, "studio_role_in_use");
                        continue;
                    }
                    Err(una_core::Error::NotFound { .. }) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            sqlx::query!(
                "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = $2",
                name,
                legacy
            )
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{action_permission, role_key};

    #[test]
    fn unas_names_become_keys() {
        assert_eq!(role_key("operator").as_deref(), Some("operator"));
        assert_eq!(
            role_key("Content Editor").as_deref(),
            Some("content_editor")
        );
        assert_eq!(role_key("owner"), None);
        assert_eq!(role_key("9lives"), None);
        assert_eq!(role_key("x"), None);
        assert_eq!(action_permission("use mcp"), None);
        assert_eq!(action_permission("manage apps"), Some("studio.apps"));
    }
}
