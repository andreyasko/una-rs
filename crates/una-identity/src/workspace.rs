//! Workspaces: who and what is kept apart on one server. A profile is in one
//! for good, and a request sees the one its acting profile is in
//! ([`crate::Viewer::workspace_id`]): nothing names a workspace to look into.
//!
//! The profile is the membership too: its [`WorkspaceRole`], and `left` as
//! its status once its person is out. What makes workspaces, and who may ask
//! whom into one, is the workspaces module's.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgExecutor, Postgres, Transaction};
use una_core::{Error, Id, Result};
use una_kernel::{ActsAsNow, AppState, publish};
use utoipa::ToSchema;

use crate::events::{ProfileCreated, ProfileLeft};
use crate::signup::SignupAttempt;
use crate::{IdentitySettings, ProfileKind, ProfileStatus};

/// The site's own workspace, which every site has and a community has alone.
/// Guests and accounts with no profile yet see this one.
pub const HOME_WORKSPACE: Id = Id::from_raw(1);

/// What a profile is in its workspace, from who may do most to who may do
/// least. Apart from the site's roles: it says nothing anywhere else.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, sqlx::Type, ToSchema,
)]
#[sqlx(type_name = "workspace_role", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceRole {
    /// Runs it, and says who else does. There is always one.
    Owner,
    /// Runs it, and manages its members and guests.
    Admin,
    #[default]
    Member,
    /// Sees only the groups they were asked into.
    Guest,
}

impl WorkspaceRole {
    /// Whether it runs the workspace.
    pub fn runs(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }

    /// Whether someone with this role may give `role`, and change or remove
    /// someone who has it: owners anyone, admins members and guests.
    pub fn manages(self, role: Self) -> bool {
        match self {
            Self::Owner => true,
            Self::Admin => !role.runs(),
            Self::Member | Self::Guest => false,
        }
    }
}

/// The workspace `profile` is in; `None` when there is no such profile.
pub async fn workspace_of(db: impl PgExecutor<'_>, profile: Id) -> Result<Option<Id>> {
    Ok(sqlx::query_scalar!(
        r#"SELECT workspace_id AS "id: Id" FROM profiles WHERE id = $1"#,
        profile.get(),
    )
    .fetch_optional(db)
    .await?)
}

/// Where a new account's profile goes.
#[derive(Debug, Clone, Copy)]
pub struct Placed {
    pub workspace_id: Id,
    pub role: WorkspaceRole,
    /// The sign-up shows that the address is theirs: it carries a code that
    /// was sent there alone.
    pub email_proven: bool,
}

/// Says where a sign-up's profile goes, when not in the site's own
/// workspace. The workspaces module installs the one there is.
pub trait SignupPlace: Send + Sync + 'static {
    /// Whether `code` is an invitation into a workspace, which the sign-up
    /// was refused for unless it can be used: it needs none to the site then.
    fn asked(&self, code: &str) -> bool;

    /// Whether everyone who joins gets a workspace, so that nobody is added
    /// to the site's own.
    fn makes(&self, state: &AppState) -> bool;

    /// In the transaction that creates the account, before its profile:
    /// `None` is the site's own.
    fn place<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        attempt: &'a SignupAttempt,
        display_name: &'a str,
    ) -> BoxFuture<'a, Result<Option<Placed>>>;
}

#[derive(Default)]
pub struct SignupPlaces(RwLock<Option<Arc<dyn SignupPlace>>>);

impl SignupPlaces {
    pub fn install(&self, place: Arc<dyn SignupPlace>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(place);
    }

    fn get(&self) -> Option<Arc<dyn SignupPlace>> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// [`SignupPlace::asked`] of the sign-up's code; not without workspaces.
    pub fn asked(&self, attempt: &SignupAttempt) -> bool {
        match (self.get(), &attempt.invite) {
            (Some(place), Some(code)) => place.asked(code),
            _ => false,
        }
    }

    /// [`SignupPlace::makes`]; not without workspaces.
    pub fn makes(&self, state: &AppState) -> bool {
        self.get().is_some_and(|place| place.makes(state))
    }

    pub(crate) async fn place(
        &self,
        state: &AppState,
        conn: &mut PgConnection,
        attempt: &SignupAttempt,
        display_name: &str,
    ) -> Result<Placed> {
        let placed = match self.get() {
            Some(place) => place.place(state, conn, attempt, display_name).await?,
            None => None,
        };
        Ok(placed.unwrap_or(Placed {
            workspace_id: HOME_WORKSPACE,
            role: WorkspaceRole::Member,
            email_proven: false,
        }))
    }
}

/// Whose profiles a request may know of, groups with them: a workspace's, and
/// for a guest of it only those they share a group or a conversation with
/// (`workspace_guest_sees` in the database). Everything that names a profile
/// by what a client sent, or lists profiles, takes one and applies both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub workspace: Id,
    /// The acting profile, of a guest of the workspace.
    pub guest: Option<Id>,
}

impl Place {
    pub(crate) fn of(viewer: &crate::Viewer) -> Self {
        Self {
            workspace: viewer.workspace_id,
            guest: viewer
                .profile_id
                .filter(|_| viewer.workspace_role == WorkspaceRole::Guest),
        }
    }

    /// Whose profiles `profile` may know of, for what isn't a request of its
    /// own.
    pub async fn of_profile(db: impl PgExecutor<'_>, profile: Id) -> Result<Option<Self>> {
        let row = sqlx::query!(
            r#"SELECT workspace_id AS "workspace: Id", workspace_role = 'guest' AS "guest!"
               FROM profiles WHERE id = $1"#,
            profile.get(),
        )
        .fetch_optional(db)
        .await?;
        Ok(row.map(|r| Self {
            workspace: r.workspace,
            guest: r.guest.then_some(profile),
        }))
    }

    /// Whether a profile already at hand is in it: no query but for a guest.
    pub async fn holds(self, db: impl PgExecutor<'_>, profile: &crate::Profile) -> Result<bool> {
        if profile.workspace_id != self.workspace {
            return Ok(false);
        }
        match self.guest {
            Some(_) => self.has(db, profile.id).await,
            None => Ok(true),
        }
    }

    /// Whether the profile `id` is in it.
    pub async fn has(self, db: impl PgExecutor<'_>, id: Id) -> Result<bool> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM profiles WHERE id = $1 AND workspace_id = $2
                 AND ($3::bigint IS NULL OR workspace_guest_sees($3, id))) AS "has!""#,
            id.get(),
            self.workspace.get(),
            self.guest.map(Id::get),
        )
        .fetch_one(db)
        .await?)
    }
}

/// Whether `profile` may know of `other`, of the same workspace: anybody may,
/// but a guest of it only those they share something with.
pub async fn knows_of(db: impl PgExecutor<'_>, profile: Id, other: Id) -> Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM profiles
             WHERE id = $1 AND (workspace_role <> 'guest' OR workspace_guest_sees(id, $2))) AS "knows!""#,
        profile.get(),
        other.get(),
    )
    .fetch_one(db)
    .await?)
}

impl Placed {
    /// Whether being asked in was the approval a new profile may need.
    pub(crate) fn approved(&self) -> bool {
        self.workspace_id != HOME_WORKSPACE && self.role != WorkspaceRole::Owner
    }
}

/// Records that a profile acts in its workspace this month, and as what. The
/// site's own isn't counted, nor are services.
pub(crate) async fn mark_acting(conn: &mut PgConnection, profile: Id) -> Result<()> {
    sqlx::query!(
        "INSERT INTO workspace_active (workspace_id, month, profile_id, role)
         SELECT p.workspace_id, date_trunc('month', now() AT TIME ZONE 'UTC')::date, p.id, p.workspace_role
         FROM profiles p JOIN accounts a ON a.id = p.account_id
         WHERE p.id = $1 AND p.workspace_id <> 1 AND p.status = 'active' AND a.email::text NOT LIKE '%@una.invalid'
         ON CONFLICT (workspace_id, month, profile_id) DO UPDATE SET role = EXCLUDED.role
         WHERE workspace_active.role <> EXCLUDED.role",
        profile.get(),
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Who joins a workspace, and as what.
#[derive(Debug, Clone, Copy)]
pub struct NewMember<'a> {
    pub account_id: Id,
    pub workspace_id: Id,
    pub role: WorkspaceRole,
    pub display_name: &'a str,
}

/// Puts an account in a workspace, in the caller's transaction: with the
/// profile it had there, which it gets back under the name it had, or a new
/// one. `409 already_member` when it is in it now. After the commit the
/// caller calls [`crate::forget_sessions`].
pub async fn join_workspace(
    conn: &mut PgConnection,
    state: &AppState,
    new: NewMember<'_>,
) -> Result<Id> {
    // Serializes one account's joins, and with its deletion.
    sqlx::query!(
        "SELECT id FROM accounts WHERE id = $1 AND status = 'active' FOR UPDATE",
        new.account_id.get()
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(Error::not_found("account"))?;
    let had = sqlx::query!(
        r#"SELECT id AS "id: Id", status AS "status: ProfileStatus" FROM profiles
           WHERE account_id = $1 AND workspace_id = $2 AND kind <> 'group' AND status <> 'deleted'
           FOR UPDATE"#,
        new.account_id.get(),
        new.workspace_id.get(),
    )
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(had) = had {
        if had.status != ProfileStatus::Left {
            return Err(Error::conflict("already_member"));
        }
        sqlx::query!(
            "UPDATE profiles SET status = COALESCE(left_as, 'active'), left_as = NULL,
                 workspace_role = $2, updated_at = now()
             WHERE id = $1",
            had.id.get(),
            new.role as WorkspaceRole,
        )
        .execute(&mut *conn)
        .await?;
        return Ok(had.id);
    }
    let id = state.new_id()?;
    // Who was asked in was approved by being asked.
    let status = if new.role == WorkspaceRole::Owner
        && !state
            .settings()
            .get::<IdentitySettings>()
            .auto_approve_profiles
    {
        ProfileStatus::Pending
    } else {
        ProfileStatus::Active
    };
    sqlx::query!(
        "INSERT INTO profiles (id, account_id, workspace_id, workspace_role, kind, display_name, status)
         VALUES ($1, $2, $3, $4, 'person', $5, $6)",
        id.get(),
        new.account_id.get(),
        new.workspace_id.get(),
        new.role as WorkspaceRole,
        new.display_name,
        status as ProfileStatus,
    )
    .execute(&mut *conn)
    .await?;
    let created = ProfileCreated {
        profile_id: id,
        account_id: new.account_id,
        kind: ProfileKind::Person,
    };
    publish(conn, state.ids(), &created).await?;
    Ok(id)
}

/// Takes a profile out of its workspace, in the caller's transaction: nobody
/// acts as it from now on, and the roles it was given go. What it wrote stays
/// under its name. Whether it may go is the caller's to decide first, which
/// also calls [`crate::forget_sessions`] after the commit.
///
/// Answers what `session` acts as now, if it acted as the profile.
pub async fn leave_workspace(
    tx: &mut Transaction<'_, Postgres>,
    state: &AppState,
    profile: Id,
    session: Id,
) -> Result<Option<ActsAsNow>> {
    let account = sqlx::query_scalar!(
        r#"UPDATE profiles SET left_as = status, status = 'left', workspace_role = 'member', updated_at = now()
           WHERE id = $1 AND workspace_id <> 1 AND kind <> 'group' AND status NOT IN ('deleted', 'left')
           RETURNING account_id AS "id: Id""#,
        profile.get(),
    )
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::not_found("profile"))?;
    crate::api::take_profile_roles(tx, profile).await?;
    let acts_now = crate::api::move_sessions(tx, account, profile, session).await?;
    let left = ProfileLeft {
        profile_id: profile,
        account_id: account,
    };
    publish(tx, state.ids(), &left).await?;
    Ok(acts_now)
}
