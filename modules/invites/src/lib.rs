//! Invitations: members invite people by email or with a link, a site can
//! require an invitation to join, and people without one can ask for one,
//! which staff approve or reject.
//!
//! An invitation is a single-use code, stored hashed. It's consumed in the
//! transaction that creates the account, so two sign-ups can't share one.
//! Differences from UNA's invites module:
//! - Joining with an invitation isn't tied to the invited address; people
//!   often sign up with another one.
//! - Invitation codes for groups are the groups module's invite links.
//! - Neither is kept for good: an invitation goes 90 days after its link ran
//!   out, and a request 90 days after staff decided it.
//! - The inviter and the new member become friends when the site keeps
//!   UNA's "automatically befriend" option on (`befriend_inviter`), and the
//!   inviter is notified either way.

mod api;
mod erase;
pub mod events;
mod prune;

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use una_core::{Error, FieldError, Id, Result};
use una_identity::events::{AccountDeleted, ProfileDeleted};
use una_identity::{SignupAttempt, SignupCheck, SignupChecks};
use una_kernel::{
    AppState, BlockSpec, Envelope, FieldHint, FormMethod, FormSpec, ListParams, Manifest, Module,
    PermissionSpec, Quota, Registrar, SettingsGroup, Widget, publish, roles,
};

use crate::events::InviteAccepted;
pub use crate::prune::PruneInvites;

pub const KIND: &str = "invites";

pub mod permissions {
    pub const INVITE: &str = "invites.invite";
    pub const MANAGE: &str = "invites.manage";
}

pub struct InvitesModule;

impl Module for InvitesModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "invites",
            version: env!("CARGO_PKG_VERSION"),
            core: false,
            depends_on: &["identity", "graph", "notify", "admin"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_acl::Acl>();
        r.requires::<una_identity::SignupChecks>();
        r.requires::<una_identity::SignupPlaces>();
        r.settings::<InvitesSettings>();
        r.install(|state: AppState| async move {
            state.ext::<SignupChecks>().install(Arc::new(InviteCheck));
            // What clients are told is what `InviteCheck` asks.
            if let Some(config) = state.try_ext::<una_kernel::ClientConfigInfo>() {
                config.fill(|state, features| features.invite_only_signup = invite_only(state));
            }
            if let Some(topics) = state.try_ext::<una_realtime::Topics>() {
                // Whoever handles requests hears of new ones.
                let handlers: una_realtime::Authorize =
                    Arc::new(|state: AppState, viewer: una_identity::Viewer| {
                        Box::pin(async move { api::require_handler(&state, &viewer, false).await })
                    });
                topics.install("queue.invites", handlers);
            }
            Ok(())
        });
        r.permission(PermissionSpec {
            key: permissions::INVITE,
            description: "Invite people to join.",
            granted_to: roles::MEMBERS,
            quota: Some(Quota {
                count: 20,
                period_secs: 86_400,
            }),
            sensitive: false,
        });
        r.permission(PermissionSpec {
            key: permissions::MANAGE,
            description: "Review requests for invitations and revoke any invitation.",
            granted_to: roles::STAFF,
            quota: None,
            sensitive: false,
        });
        subscribers(r);
        r.job::<PruneInvites>();
        r.cron("invites.prune", "0 35 4 * * *", PruneInvites);
        r.form(FormSpec::new::<api::NewInvite>(
            "invites.invite",
            "Invite someone by email, or make a link to share.",
            FormMethod::Post,
            "/invites",
            Some(permissions::INVITE),
            const { &[FieldHint::new("email", Widget::Email)] },
        ));
        r.form(FormSpec::new::<api::NewRequest>(
            "invites.request",
            "Ask for an invitation to join.",
            FormMethod::Post,
            "/invites/requests",
            None,
            const {
                &[
                    FieldHint::new("name", Widget::Text),
                    FieldHint::new("email", Widget::Email),
                    FieldHint::new("note", Widget::Textarea),
                ]
            },
        ));
        r.block(BlockSpec::new::<ListParams>(
            "invites.mine",
            "The invitations the viewer sent, newest first.",
            "/invites",
            true,
        ));
        r.notification(
            una_kernel::NotificationSpec::new::<una_kernel::NoData>(
                "invites.joined",
                "Someone the recipient invited has joined.",
            )
            .group(una_kernel::NotificationGroup::Personal)
            .email(true)
            .push(true),
        );
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// What follows from someone joining, and from someone going.
fn subscribers(r: &mut Registrar<'_>) {
    r.on(
        "befriend_inviter",
        |state: AppState, e: Envelope<InviteAccepted>| async move {
            befriend(&state, e.event).await
        },
    );
    r.on(
        "tell_inviter",
        |state: AppState, e: Envelope<InviteAccepted>| async move {
            let Some(inviter) = e.event.inviter_id else {
                return Ok(());
            };
            let group = format!("invites.joined:{}", e.event.profile_id);
            let note = una_notify::Note::new(inviter, "invites.joined", e.event.profile_id, group);
            una_notify::deliver(&state, e.id, note).await
        },
    );
    r.on(
        "forget_sent",
        |state: AppState, e: Envelope<ProfileDeleted>| async move {
            erase::forget_sent(&state, e.event.profile_id).await
        },
    );
    r.on(
        "forget_joined",
        |state: AppState, e: Envelope<AccountDeleted>| async move {
            erase::forget_joined(&state, e.event.account_id).await
        },
    );
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct InvitesSettings {
    /// Only people with an invitation may create an account.
    pub invite_only: bool,
    /// While joining is invite-only, people may ask for an invitation.
    pub requests_enabled: bool,
    /// An address told about each new request; empty for none.
    pub requests_email: String,
    /// Days an invitation stays valid.
    pub invite_days: u16,
    /// Make the inviter and the new member friends.
    pub befriend_inviter: bool,
}

impl Default for InvitesSettings {
    fn default() -> Self {
        Self {
            invite_only: false,
            requests_enabled: true,
            requests_email: String::new(),
            invite_days: 7,
            befriend_inviter: true,
        }
    }
}

impl SettingsGroup for InvitesSettings {
    const KEY: &'static str = "invites";
    /// An extensions app, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.extensions");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        if !(1..=365).contains(&self.invite_days) {
            errors.push(FieldError::new(
                "invite_days",
                "out_of_range",
                "Must be 1 to 365.",
            ));
        }
        let email = self.requests_email.trim();
        if !email.is_empty() && (!email.contains('@') || email.contains(char::is_whitespace)) {
            errors.push(FieldError::new(
                "requests_email",
                "invalid_email",
                "Enter an email address, or leave it empty.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

pub(crate) fn new_token() -> Result<String> {
    let mut bytes = [0_u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("system RNG failed: {e}"))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.trim().as_bytes()).to_vec()
}

pub(crate) fn link(state: &AppState, token: &str) -> String {
    format!("{}/register?invite={token}", state.config().http.app_url())
}

/// The invitation a code names, while it can still be used.
pub(crate) async fn usable(
    conn: &mut PgConnection,
    code: &str,
) -> Result<Option<(Id, Option<String>)>> {
    let row = sqlx::query!(
        r#"SELECT id AS "id: Id", email::text FROM invites
           WHERE token_hash = $1 AND joined_at IS NULL AND revoked_at IS NULL AND expires_at > now()"#,
        hash(code),
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|r| (r.id, r.email)))
}

/// Whether joining takes an invitation.
pub(crate) fn invite_only(state: &AppState) -> bool {
    state.settings().get::<InvitesSettings>().invite_only
}

/// Requires an invitation on invite-only sites, and uses up the one given.
struct InviteCheck;

impl SignupCheck for InviteCheck {
    fn check<'a>(
        &'a self,
        state: &'a AppState,
        attempt: &'a SignupAttempt,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            // Asked into a workspace, they don't join the site's own.
            if !invite_only(state) || state.ext::<una_identity::SignupPlaces>().asked(attempt) {
                return Ok(());
            }
            let Some(code) = &attempt.invite else {
                return Err(Error::forbidden("invite_required"));
            };
            let mut conn = state.db().rw().acquire().await?;
            match usable(&mut conn, code).await? {
                Some(_) => Ok(()),
                None => Err(Error::invalid(
                    "invite",
                    "invite_invalid",
                    "This invitation has expired or was already used.",
                )),
            }
        })
    }

    fn joined<'a>(
        &'a self,
        state: &'a AppState,
        conn: &'a mut PgConnection,
        attempt: &'a SignupAttempt,
        account_id: Id,
        profile_id: Id,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let invite_only =
                invite_only(state) && !state.ext::<una_identity::SignupPlaces>().asked(attempt);
            let Some(code) = &attempt.invite else {
                return Ok(());
            };
            let used = sqlx::query!(
                r#"UPDATE invites SET joined_at = now(), joined_account_id = $2
                   WHERE token_hash = $1 AND joined_at IS NULL AND revoked_at IS NULL AND expires_at > now()
                   RETURNING id AS "id: Id", inviter_id AS "inviter_id: Id""#,
                hash(code),
                account_id.get(),
            )
            .fetch_optional(&mut *conn)
            .await?;
            match used {
                Some(invite) => {
                    // Who got a workspace of their own isn't the inviter's to
                    // know there.
                    let home = una_identity::workspace_of(&mut *conn, profile_id).await?
                        == Some(una_identity::HOME_WORKSPACE);
                    let event = InviteAccepted {
                        invite_id: invite.id,
                        inviter_id: invite.inviter_id.filter(|_| home),
                        account_id,
                        profile_id,
                    };
                    publish(conn, state.ids(), &event).await?;
                    Ok(())
                }
                // Used by another sign-up since the check.
                None if invite_only => Err(Error::invalid(
                    "invite",
                    "invite_invalid",
                    "This invitation has expired or was already used.",
                )),
                // On an open site a stale invitation doesn't stop anyone.
                None => Ok(()),
            }
        })
    }
}

async fn befriend(state: &AppState, accepted: InviteAccepted) -> anyhow::Result<()> {
    let Some(inviter) = accepted.inviter_id else {
        return Ok(());
    };
    if !state.settings().get::<InvitesSettings>().befriend_inviter || inviter == accepted.profile_id
    {
        return Ok(());
    }
    let mut tx = state.db().rw().begin().await?;
    if una_graph::block_between(&mut tx, inviter, accepted.profile_id)
        .await?
        .either()
    {
        return Ok(());
    }
    // Either may have gone since the sign-up, which would leave the other a
    // friend nothing takes away again. A new member may still be waiting
    // for approval.
    let both_here = sqlx::query_scalar!(
        r#"SELECT count(*) = 2 AS "here!" FROM profiles
           WHERE (id = $1 AND status = 'active') OR (id = $2 AND status IN ('active', 'pending'))"#,
        inviter.get(),
        accepted.profile_id.get(),
    )
    .fetch_one(&mut *tx)
    .await?;
    if !both_here {
        return Ok(());
    }
    // The follows go unannounced: neither chose them, and the inviter is
    // told of the new member by `tell_inviter`.
    una_graph::befriend_in(&mut tx, inviter, accepted.profile_id).await?;
    tx.commit().await?;
    Ok(())
}
