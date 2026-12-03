//! What each module puts in a member's export of their data ("Download your
//! data", docs/web-member-settings.md, S3). A module installs an
//! [`ExportSource`] in `Registrar::install`; the export module asks every
//! source for its part when it builds an account's archive, and writes each
//! as `<name>.json`, with the files the parts name.
//!
//! A part holds what the account and its profiles did and chose, and what
//! the site holds about them. Of anyone else's it holds only what was shown
//! to the member, as they saw it (others' messages in their conversations
//! while they were in them, their notifications as their list shows them):
//! other people appear by id, in a relation the member is part of, and
//! their names are added once for the whole archive (`people.json`) only for
//! profiles any member may see. Secrets never go in: no password, token,
//! code or authenticator secret, not even hashed.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::{Id, Result};
use una_kernel::AppState;

/// Whose data an export is: the account, and its person and organization
/// profiles, deleted ones included (groups it made are the groups').
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportScope {
    pub account: Id,
    pub profiles: Vec<Id>,
}

impl ExportScope {
    /// The profiles' ids as the database takes them (`= ANY($1)`).
    pub fn profile_ids(&self) -> Vec<i64> {
        self.profiles.iter().map(|id| id.get()).collect()
    }
}

/// A file a part puts in the archive: a stored object, under `path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFile {
    /// Where it goes in the archive, under `files/`: made of ids, never of a
    /// name someone typed.
    pub path: String,
    /// The object in media's storage.
    pub storage_key: String,
    pub size: i64,
}

/// One source's part of an export.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExportPart {
    /// Written as `<name>.json`.
    pub data: serde_json::Value,
    /// Other profiles the part names by id, whose names `people.json`
    /// gives where any member may see them.
    #[serde(default)]
    pub people: Vec<Id>,
    /// Stored files the archive carries.
    #[serde(default)]
    pub files: Vec<ExportFile>,
}

pub trait ExportSource: Send + Sync + 'static {
    /// The part's name and file (`graph` is `graph.json`): lowercase letters,
    /// digits and `_`, unique among the sources.
    fn name(&self) -> &'static str;

    /// The part for `scope`, read from the primary. A part may be large, as
    /// a member's whole history is: one query per section, never one per
    /// row.
    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>>;
}

/// The sources modules install (in `Registrar::install`).
#[derive(Default)]
pub struct ExportSources(RwLock<Vec<Arc<dyn ExportSource>>>);

impl ExportSources {
    /// Adds a source; a name that isn't a plain one or that another source
    /// has stops the start.
    pub fn install(&self, source: Arc<dyn ExportSource>) -> anyhow::Result<()> {
        let name = source.name();
        let plain = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        anyhow::ensure!(
            plain && !RESERVED.contains(&name),
            "export source `{name}`: a name is lowercase letters, digits and `_`, and not one of {RESERVED:?}"
        );
        let mut all = self.0.write().unwrap_or_else(|e| e.into_inner());
        anyhow::ensure!(
            all.iter().all(|s| s.name() != name),
            "two export sources are named `{name}`"
        );
        all.push(source);
        all.sort_by_key(|s| s.name());
        Ok(())
    }

    /// Every source, by name.
    pub fn all(&self) -> Vec<Arc<dyn ExportSource>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Names the archive keeps for itself.
const RESERVED: &[&str] = &["manifest", "people", "files"];

/// The account's person and organization profiles, deleted ones too.
pub async fn scope(state: &AppState, account: Id) -> Result<ExportScope> {
    let profiles = sqlx::query_scalar!(
        "SELECT id FROM profiles WHERE account_id = $1 AND kind <> 'group' ORDER BY id",
        account.get(),
    )
    .fetch_all(state.db().rw())
    .await?
    .into_iter()
    .map(Id::from_raw)
    .collect();
    Ok(ExportScope { account, profiles })
}

/// Ids in a part's JSON are strings, as the API sends them; these read them
/// back for [`ExportPart::people`].
pub fn ids_at(rows: &serde_json::Value, key: &str) -> Vec<Id> {
    rows.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| row.get(key)?.as_str()?.parse().ok())
        .collect()
}

/// `account.json`: the account, how it signs in (never a secret), its
/// sessions and devices, its roles, and its profiles with their fields.
pub(crate) struct AccountExport;

impl ExportSource for AccountExport {
    fn name(&self) -> &'static str {
        "account"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let db = state.db().rw();
            let account = scope.account.get();
            let profiles = scope.profile_ids();
            let AccountRows {
                me,
                providers,
                sessions,
                roles,
                elevations,
            } = account_rows(db, account).await?;
            let own_profiles = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', p.id::text, 'kind', p.kind, 'handle', p.handle, 'name', p.display_name,
                       'about', p.about, 'status', p.status, 'visible_to', p.visible_to,
                       'contactable_by', p.contactable_by, 'created_at', p.created_at,
                       'updated_at', p.updated_at, 'avatar', p.avatar_media_id::text,
                       'cover', p.cover_media_id::text,
                       'fields', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                      'field', f.name, 'form', f.form, 'position', v.ord,
                                      'value', coalesce(to_jsonb(v.t), to_jsonb(v.n), to_jsonb(v.d),
                                                        to_jsonb(v.ts), to_jsonb(v.b)),
                                      'audience', v.audience
                                  ) ORDER BY f.position, f.name, v.ord), '[]')
                                  FROM profile_field_values v JOIN field_defs f ON f.id = v.field_id
                                  WHERE v.profile_id = p.id)
                   ) ORDER BY p.id), '[]') AS "rows!"
                   FROM profiles p WHERE p.id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            // Whom its profiles hid from People.
            let hidden = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'profile', profile_id::text, 'hid', dismissed_id::text, 'at', created_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM dismissed_profiles WHERE profile_id = ANY($1)"#,
                &profiles,
            )
            .fetch_one(db)
            .await?;
            let people = ids_at(&hidden, "hid");
            Ok(ExportPart {
                data: serde_json::json!({
                    "account": me,
                    "sign_in_providers": providers,
                    "sessions": sessions,
                    "roles": roles,
                    "elevations": elevations,
                    "profiles": own_profiles,
                    "hidden_from_people": hidden,
                }),
                people,
                files: Vec::new(),
            })
        })
    }
}

/// The account and how it signs in and acts, each as its JSON.
struct AccountRows {
    me: serde_json::Value,
    providers: serde_json::Value,
    sessions: serde_json::Value,
    roles: serde_json::Value,
    elevations: serde_json::Value,
}

async fn account_rows(db: &sqlx::PgPool, account: i64) -> Result<AccountRows> {
    let me = sqlx::query_scalar!(
                r#"SELECT jsonb_build_object(
                       'id', a.id::text, 'email', a.email, 'email_verified_at', a.email_verified_at,
                       'pending_email', a.pending_email, 'status', a.status, 'language', a.locale,
                       'created_at', a.created_at, 'last_sign_in_at', a.last_login_at,
                       'last_active_at', a.active_at, 'has_password', a.password_hash IS NOT NULL,
                       'password_changed_at', a.password_changed_at,
                       'email_notifications', a.email_notifications, 'email_news', a.email_news,
                       'two_factor_since', (SELECT t.enabled_at FROM totp_credentials t WHERE t.account_id = a.id),
                       'recovery_codes_left', (SELECT count(*) FROM recovery_codes r
                                               WHERE r.account_id = a.id AND r.used_at IS NULL)
                   ) AS "account!"
                   FROM accounts a WHERE a.id = $1"#,
                account,
            )
            .fetch_one(db)
            .await?;
    let providers = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'provider', provider, 'tenant', tenant, 'subject', subject, 'email', email,
                       'email_verified', email_verified, 'linked_at', created_at, 'last_used_at', last_used_at
                   ) ORDER BY created_at), '[]') AS "rows!"
                   FROM external_identities WHERE account_id = $1"#,
                account,
            )
            .fetch_one(db)
            .await?;
    let sessions = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', s.id::text, 'kind', s.kind, 'client', s.oauth_client, 'ip', s.ip,
                       'user_agent', s.user_agent, 'created_at', s.created_at, 'last_seen_at', s.last_seen_at,
                       'expires_at', s.expires_at, 'signed_out_at', s.revoked_at,
                       'push_devices', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                            'provider', d.provider, 'app', d.app, 'language', d.locale,
                                            'created_at', d.created_at, 'last_used_at', d.last_used_at
                                        ) ORDER BY d.created_at), '[]')
                                        FROM push_devices d WHERE d.session_id = s.id)
                   ) ORDER BY s.created_at), '[]') AS "rows!"
                   FROM sessions s WHERE s.account_id = $1"#,
                account,
            )
            .fetch_one(db)
            .await?;
    let roles = sqlx::query_scalar!(
                r#"SELECT jsonb_build_object(
                       'account', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                       'role', role, 'granted_at', granted_at, 'expires_at', expires_at
                                   ) ORDER BY granted_at), '[]') FROM account_roles WHERE account_id = $1),
                       'studio', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                      'role', role, 'granted_at', granted_at, 'expires_at', expires_at
                                  ) ORDER BY granted_at), '[]') FROM account_studio_roles WHERE account_id = $1),
                       'profiles', (SELECT coalesce(jsonb_agg(jsonb_build_object(
                                        'profile', profile_id::text, 'role', role,
                                        'granted_at', granted_at, 'expires_at', expires_at
                                    ) ORDER BY granted_at), '[]') FROM profile_roles WHERE account_id = $1)
                   ) AS "roles!""#,
                account,
            )
            .fetch_one(db)
            .await?;
    // Access to others' data the account opened as staff: its own
    // elevations, with the reasons it gave.
    let elevations = sqlx::query_scalar!(
        r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', id::text, 'permission', permission, 'reason', reason,
                       'reason_choice', reason_choice, 'opened_at', created_at,
                       'until', expires_at, 'ended_at', ended_at
                   ) ORDER BY id), '[]') AS "rows!"
                   FROM elevations WHERE account_id = $1"#,
        account,
    )
    .fetch_one(db)
    .await?;
    Ok(AccountRows {
        me,
        providers,
        sessions,
        roles,
        elevations,
    })
}

/// `audit.json`: the audit log's rows about the account, which say who read
/// or changed what of the member's and why. A row the account wrote itself
/// keeps its address; one by staff names them and their reason, never their
/// address or anything else in the row (a report's or a change's details
/// may be about other people).
pub(crate) struct AuditExport;

impl ExportSource for AuditExport {
    fn name(&self) -> &'static str {
        "audit"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let rows = sqlx::query_scalar!(
                r#"SELECT coalesce(jsonb_agg(jsonb_build_object(
                       'id', l.id::text, 'at', l.created_at, 'action', l.action,
                       'by', CASE WHEN l.account_id = $1 THEN 'you'
                                  WHEN l.account_id IS NULL THEN 'site' ELSE 'staff' END,
                       'staff', CASE WHEN l.account_id IS DISTINCT FROM $1 AND l.profile_id IS NOT NULL
                                     THEN jsonb_build_object('profile', l.profile_id::text,
                                                             'name', p.display_name, 'handle', p.handle) END,
                       'ip', CASE WHEN l.account_id = $1 THEN l.ip END,
                       'profile', l.subject_profile_id::text, 'item', l.subject_item_id::text,
                       'permission', l.details->>'permission', 'reason', l.details->>'reason',
                       'reason_choice', l.details->>'reason_choice', 'via', l.details->>'via',
                       'read', l.details->'read', 'operation', l.details->>'operation'
                   ) ORDER BY l.id), '[]') AS "rows!"
                   FROM admin_audit l LEFT JOIN profiles p ON p.id = l.profile_id
                   WHERE l.subject_account_id = $1"#,
                scope.account.get(),
            )
            .fetch_one(state.db().rw())
            .await?;
            Ok(ExportPart {
                data: serde_json::json!({ "about_you": rows }),
                people: Vec::new(),
                files: Vec::new(),
            })
        })
    }
}

/// `people.json`: the other profiles the parts name, by id. A profile any
/// member may see has its kind, handle and name, unless it blocks one of
/// the scope's profiles (the app hides it from them then); any other only
/// its id.
pub async fn people(
    state: &AppState,
    scope: &ExportScope,
    ids: &[Id],
) -> Result<serde_json::Value> {
    let ids: Vec<i64> = ids.iter().map(|id| id.get()).collect();
    Ok(sqlx::query_scalar!(
        r#"SELECT coalesce(jsonb_agg(CASE
               WHEN p.status = 'active' AND p.visible_to IN ('public', 'members')
                    AND NOT EXISTS (SELECT 1 FROM blocks b
                                    WHERE b.blocker_id = p.id AND b.blocked_id = ANY($2))
               THEN jsonb_build_object('id', p.id::text, 'kind', p.kind, 'handle', p.handle,
                                       'name', p.display_name)
               ELSE jsonb_build_object('id', p.id::text, 'shown', false) END ORDER BY p.id), '[]')
               AS "rows!"
           FROM profiles p WHERE p.id = ANY($1)"#,
        &ids,
        &scope.profile_ids(),
    )
    .fetch_one(state.db().rw())
    .await?)
}
