//! A sign-in at a provider, from its start to its callback: the state,
//! nonce and PKCE verifier sent, kept in `external_flows` for ten minutes
//! and used once, and bound to the client that started it by a secret
//! only that client holds (`flow`). What the provider's id token says of
//! the person becomes an [`ExternalIdentity`].

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use una_core::{Error, Id};
use una_kernel::AppState;
use una_kernel::SignInProviderKind as Kind;
use una_kernel::jose::Claims;
use una_kernel::outbound::Url;
use utoipa::ToSchema;

use super::Metadata;
use super::config::Provider;
use crate::Identity;
use crate::crypto;
use crate::model::SessionKind;

/// How long a started sign-in waits for its callback.
pub const FLOW_TTL: Duration = Duration::from_secs(10 * 60);
/// How long a sign-up waits for its form after the callback.
pub const SIGNUP_TTL: Duration = Duration::from_secs(30 * 60);
/// The longest `code`, `state` or `flow` a callback takes.
pub const MAX_PARAM_LEN: usize = 4096;

/// What a sign-in at a provider is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    /// Signing in, or up.
    #[default]
    SignIn,
    /// Confirming it's the signed-in account's owner, as `/me/confirm`
    /// does with a password: the session may make sensitive changes for
    /// ten minutes. The provider is asked to sign the person in afresh.
    Confirm,
    /// Linking the provider's person to the signed-in account, from a
    /// session confirmed in the last ten minutes: the account then signs
    /// in through the provider too. Who the person is comes from the
    /// provider alone, never from an email that matches.
    Link,
}

impl Purpose {
    fn as_str(self) -> &'static str {
        match self {
            Self::SignIn => "sign_in",
            Self::Confirm => "confirm",
            Self::Link => "link",
        }
    }

    /// Whether a flow of this purpose belongs to a session: only the
    /// session that started it finishes it.
    pub(crate) fn of_a_session(self) -> bool {
        matches!(self, Self::Confirm | Self::Link)
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "sign_in" => Some(Self::SignIn),
            "confirm" => Some(Self::Confirm),
            "link" => Some(Self::Link),
            _ => None,
        }
    }
}

/// A sign-in to start.
pub(crate) struct NewFlow<'a> {
    pub provider: &'a Provider,
    pub metadata: &'a Metadata,
    pub purpose: Purpose,
    pub client: SessionKind,
    pub redirect_uri: String,
    /// A confirmation's or a link's account and session.
    pub session: Option<(Id, Id)>,
    pub invite: Option<String>,
}

/// A started sign-in: where to send the person, and the secret the client
/// keeps until the callback.
pub(crate) struct Started {
    pub authorize_url: String,
    pub flow: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
}

/// The PKCE challenge of a verifier (S256).
pub(crate) fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

/// Records a sign-in and builds the provider's authorization URL: the
/// code flow with the state, nonce and S256 challenge; a confirmation
/// also asks the provider to sign the person in again (`max_age=0`, and
/// `prompt=login` where the kind documents it: not Google, which takes
/// only `none`, `consent` and `select_account`). Whether it did is the
/// id token's `auth_time`, which the callback holds to `started_at`.
pub(crate) async fn start(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
    new: NewFlow<'_>,
) -> una_core::Result<Started> {
    let flow_state = crypto::random_token()?;
    let nonce = crypto::random_token()?;
    let verifier = crypto::random_token()?;
    let binding = crypto::random_token()?;
    let mut url =
        Url::parse(&new.metadata.authorization_endpoint).map_err(|_| Error::Unavailable {
            reason: "provider_unavailable",
        })?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &new.provider.client_id)
            .append_pair("redirect_uri", &new.redirect_uri)
            .append_pair("scope", &new.provider.scopes.join(" "))
            .append_pair("state", &flow_state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &challenge(&verifier))
            .append_pair("code_challenge_method", "S256");
        if new.purpose == Purpose::Confirm {
            if new.provider.kind != Kind::Google {
                query.append_pair("prompt", "login");
            }
            query.append_pair("max_age", "0");
        }
    }
    let sealed = state.ext::<Identity>().keys.seal(verifier.as_bytes())?;
    let (account_id, session_id) = new.session.unzip();
    let expires_at = sqlx::query_scalar!(
        "INSERT INTO external_flows (id, state_hash, binding_hash, provider, purpose, client, nonce,
                                     verifier_sealed, redirect_uri, account_id, session_id, invite, expires_at,
                                     started_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, now() + make_interval(secs => $13), $14)
         RETURNING expires_at",
        state.new_id()?.get(),
        crypto::hash_token(&flow_state),
        crypto::hash_token(&binding),
        new.provider.id,
        new.purpose.as_str(),
        new.client as SessionKind,
        nonce,
        sealed,
        new.redirect_uri,
        account_id.map(Id::get),
        session_id.map(Id::get),
        new.invite,
        FLOW_TTL.as_secs_f64(),
        state.clock().now(),
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(Started {
        authorize_url: url.into(),
        flow: binding,
        expires_at,
    })
}

/// A sign-in its callback took. Its `Debug` leaves out the nonce, the
/// verifier and the invitation code.
pub(crate) struct Flow {
    pub id: Id,
    pub purpose: Purpose,
    pub client: SessionKind,
    pub nonce: String,
    pub verifier: String,
    pub redirect_uri: String,
    pub account_id: Option<Id>,
    pub session_id: Option<Id>,
    pub invite: Option<String>,
    /// When `start` recorded it, by the server's clock.
    pub started_at: chrono::DateTime<chrono::Utc>,
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flow")
            .field("id", &self.id)
            .field("purpose", &self.purpose)
            .field("client", &self.client)
            .field("nonce", &"[redacted]")
            .field("verifier", &"[redacted]")
            .field("redirect_uri", &self.redirect_uri)
            .field("account_id", &self.account_id)
            .field("session_id", &self.session_id)
            .field("invite", &self.invite.as_ref().map(|_| "[redacted]"))
            .field("started_at", &self.started_at)
            .finish()
    }
}

fn state_invalid() -> Error {
    Error::unauthenticated_because("external_state_invalid")
}

/// Takes the sign-in `state` names for its callback: it must be unused,
/// not expired, for `provider`, and bound to the `binding` the client
/// presents; a confirmation or a link must come from the session that
/// started it. It is marked used whether it passes or not, so it is tried
/// once.
pub(crate) async fn take(
    state: &AppState,
    provider: &str,
    flow_state: &str,
    binding: &str,
    session: Option<Id>,
) -> una_core::Result<Flow> {
    let mut tx = state.db().rw().begin().await?;
    let Some(row) = sqlx::query!(
        r#"SELECT id AS "id: Id", binding_hash, provider, purpose, client AS "client: SessionKind", nonce,
                  verifier_sealed, redirect_uri, account_id AS "account_id: Id",
                  session_id AS "session_id: Id", invite, started_at,
                  (used_at IS NULL AND expires_at > now()) AS "open!"
           FROM external_flows WHERE state_hash = $1 FOR UPDATE"#,
        crypto::hash_token(flow_state),
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Err(state_invalid());
    };
    if row.open {
        sqlx::query!(
            "UPDATE external_flows SET used_at = now() WHERE id = $1",
            row.id.get()
        )
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let bound: bool = row.binding_hash.ct_eq(&crypto::hash_token(binding)).into();
    let purpose = Purpose::parse(&row.purpose).ok_or_else(state_invalid)?;
    let from_its_session =
        !purpose.of_a_session() || (session.is_some() && session == row.session_id);
    if !row.open || !bound || row.provider != provider || !from_its_session {
        return Err(state_invalid());
    }
    let verifier = state.ext::<Identity>().keys.open(&row.verifier_sealed)?;
    Ok(Flow {
        id: row.id,
        purpose,
        client: row.client,
        nonce: row.nonce,
        verifier: String::from_utf8(verifier).map_err(|_| state_invalid())?,
        redirect_uri: row.redirect_uri,
        account_id: row.account_id,
        session_id: row.session_id,
        invite: row.invite,
        started_at: row.started_at,
    })
}

/// A person as a provider names them, from its id token (and userinfo,
/// for the email when the token has none).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct ExternalIdentity {
    pub provider: String,
    pub subject: String,
    /// Microsoft's tenant (`tid`); `None` for other providers.
    pub tenant: Option<String>,
    pub email: Option<String>,
    /// The provider says it verified the email.
    pub email_verified: bool,
    /// Verified, and the provider's word on it is taken (`trust_email`).
    pub trusted: bool,
    pub name: Option<String>,
    pub locale: Option<String>,
}

fn token_invalid() -> Error {
    Error::unauthenticated_because("external_token_invalid")
}

/// Whether a claim says verified: `true`, or the text `"true"` (as Apple
/// sends it).
fn says_true(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true",
        _ => false,
    }
}

fn text(claims: &Map<String, Value>, name: &str) -> Option<String> {
    claims
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

impl ExternalIdentity {
    /// The person a verified id token names. `userinfo`, when read, gives
    /// the email (and whether it's verified) if the token has none; its
    /// `sub` must be the token's, as OpenID Connect Core 5.3.2 says.
    pub(crate) fn of(
        provider: &Provider,
        claims: &Claims,
        userinfo: Option<&Map<String, Value>>,
    ) -> una_core::Result<Self> {
        let all = &claims.all;
        // Names, exactly as the provider gives them: never trimmed, so two
        // people's can't become one.
        let exact = |name: &str| {
            all.get(name)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let subject = exact(&provider.subject_claim)
            .filter(|s| s.chars().count() <= 255)
            .ok_or_else(token_invalid)?;
        // An `oid` names someone only within its tenant: a Microsoft token
        // without a usable `tid` names nobody.
        let tenant = match provider.kind {
            Kind::Microsoft => Some(
                exact("tid")
                    .filter(|t| t.chars().count() <= 64)
                    .ok_or_else(token_invalid)?,
            ),
            _ => None,
        };
        let mut email = text(all, "email");
        // Entra ID's email is whatever the tenant says, and any tenant may
        // say any address; it is verified only when `xms_edov` (an
        // optional claim) says the address's domain is the tenant's, or
        // the address is a Microsoft or Google account's.
        let verified_claim = match provider.kind {
            Kind::Microsoft => "xms_edov",
            _ => "email_verified",
        };
        let mut email_verified = says_true(all.get(verified_claim));
        if email.is_none()
            && let Some(info) = userinfo
        {
            // Both must name someone, and the same one.
            let sub = info.get("sub").and_then(Value::as_str);
            if sub.is_none() || sub != claims.sub.as_deref() {
                return Err(token_invalid());
            }
            email = text(info, "email");
            email_verified = says_true(info.get(verified_claim));
        }
        // An address this server wouldn't take is none.
        let email = email.and_then(|e| crate::service::validate_email(&e).ok());
        let email_verified = email.is_some() && email_verified;
        let name = text(all, "name").or_else(|| {
            let parts: Vec<String> = ["given_name", "family_name"]
                .iter()
                .filter_map(|claim| text(all, claim))
                .collect();
            (!parts.is_empty()).then(|| parts.join(" "))
        });
        Ok(Self {
            provider: provider.id.clone(),
            subject,
            tenant,
            trusted: email_verified && provider.trust_email,
            email,
            email_verified,
            name,
            locale: text(all, "locale"),
        })
    }

    /// The identity sealed, for a sign-up waiting for its form.
    pub(crate) fn seal(&self, state: &AppState) -> una_core::Result<Vec<u8>> {
        let json = serde_json::to_vec(self).map_err(anyhow::Error::from)?;
        Ok(state.ext::<Identity>().keys.seal(&json)?)
    }

    pub(crate) fn open(state: &AppState, sealed: &[u8]) -> una_core::Result<Self> {
        let json = state.ext::<Identity>().keys.open(sealed)?;
        Ok(serde_json::from_slice(&json).map_err(anyhow::Error::from)?)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_challenge_is_s256_of_the_verifier() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn only_true_says_verified() {
        for (value, verified) in [
            (json!(true), true),
            (json!("true"), true),
            (json!(false), false),
            (json!("false"), false),
            (json!("yes"), false),
            (json!(1), false),
        ] {
            assert_eq!(says_true(Some(&value)), verified, "{value}");
        }
        assert!(!says_true(None));
    }
}
