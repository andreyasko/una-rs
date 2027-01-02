mod account;

pub(crate) use account::SECURITY_SETTINGS;
pub use account::{
    AccountStanding, CONFIRM_WINDOW_SECS, Me, StandingAction, me_of, recently_confirmed, rights_of,
};
pub use profiles::{ListClass, ProfileImage, check_shows, profile_to_edit, set_profile_image};
pub(crate) use profiles::{move_sessions, take_profile_roles};
mod auth;
mod email_code;
mod external;
mod links;

mod elevation;
mod oauth;
mod profiles;
mod unsubscribe;

pub use oauth::{OAuthClient, OAuthSettings};

use axum::http::header::{SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use una_core::Id;
use una_kernel::http::{ClientIp, Json};
use una_kernel::{
    AppState, BlockSpec, FieldHint, FormAdditions, FormExtension, FormMethod, FormRequest,
    FormSpec, ItemParams, NoParams, NoticeLink, Registrar, Widget,
};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::Identity;
use crate::model::SessionKind;
use crate::service::{ClientInfo, NewSession};
use crate::viewer::session_cookies;

/// The site's terms and privacy policy, which signing in or up agrees to.
const AGREEMENT: &[NoticeLink] = &[
    NoticeLink {
        name: "terms",
        path: "/terms",
        label_key: "form.identity.notice.terms",
    },
    NoticeLink {
        name: "privacy",
        path: "/privacy",
        label_key: "form.identity.notice.privacy",
    },
];

/// Forms and blocks pages can use.
pub(crate) fn layout(r: &mut Registrar<'_>) {
    sign_up_and_in_forms(r);
    finishing_forms(r);
    account_forms(r);
    for (form, field) in NEW_PASSWORDS {
        r.extend_form(form, NewPassword(field));
    }
    blocks(r);
}

/// The forms that set a new password, and its field in each.
const NEW_PASSWORDS: [(&str, &str); 3] = [
    ("identity.register", "password"),
    ("identity.reset_password", "password"),
    ("identity.password", "new_password"),
];

/// Adds to a form's password property how long a new one may be
/// (`minLength`, `maxLength`), so a client can show the rule and check it
/// as it is typed: the minimum is the site's setting, not part of the type.
struct NewPassword(&'static str);

impl FormExtension for NewPassword {
    fn extend<'a>(
        &'a self,
        state: &'a AppState,
        _request: FormRequest<'a>,
    ) -> BoxFuture<'a, una_core::Result<FormAdditions>> {
        let min = state
            .settings()
            .get::<crate::IdentitySettings>()
            .min_password_length;
        let property = serde_json::json!({
            "minLength": min,
            "maxLength": crate::service::MAX_PASSWORD_CHARS,
        });
        Box::pin(async move {
            Ok(FormAdditions {
                properties: vec![(self.0.to_owned(), property)],
                ..FormAdditions::default()
            })
        })
    }
}

fn sign_up_and_in_forms(r: &mut Registrar<'_>) {
    r.form(
        FormSpec::new::<auth::RegisterRequest>(
            "identity.register",
            "Create an account.",
            FormMethod::Post,
            "/auth/register",
            None,
            const {
                &[
                    FieldHint::new("display_name", Widget::Text),
                    FieldHint::new("handle", Widget::Text),
                    FieldHint::new("email", Widget::Email),
                    FieldHint::new("password", Widget::Password),
                    FieldHint::new("locale", Widget::Hidden),
                    FieldHint::new("client", Widget::Hidden),
                    FieldHint::new("invite", Widget::Hidden),
                ]
            },
        )
        .notice("form.identity.register.notice", AGREEMENT)
        .switch(
            "form.identity.register.switch",
            &[NoticeLink {
                name: "sign_in",
                path: "/login",
                label_key: "form.identity.register.switch.sign_in",
            }],
        ),
    );
    r.form(
        FormSpec::new::<auth::LoginRequest>(
            "identity.login",
            "Sign in.",
            FormMethod::Post,
            "/auth/login",
            None,
            const {
                &[
                    FieldHint::new("email", Widget::Email),
                    FieldHint::new("password", Widget::Password)
                        .link("form.identity.login.password.link", "/forgot-password"),
                    FieldHint::new("client", Widget::Hidden),
                ]
            },
        )
        .notice("form.identity.login.notice", AGREEMENT)
        .switch(
            "form.identity.login.switch",
            &[NoticeLink {
                name: "sign_up",
                path: "/register",
                label_key: "form.identity.login.switch.sign_up",
            }],
        )
        // No line to a form that refuses everyone (`registration_closed`).
        .switch_when(|state| {
            state
                .settings()
                .get::<crate::IdentitySettings>()
                .allow_registration
        }),
    );
}

/// Forms that finish signing in or up, or what an emailed link asks for.
fn finishing_forms(r: &mut Registrar<'_>) {
    r.form(FormSpec::new::<auth::TwoFactorRequest>(
        "identity.two_factor",
        "Finish signing in with an authenticator or recovery code.",
        FormMethod::Post,
        "/auth/2fa/verify",
        None,
        const {
            &[
                FieldHint::new("code", Widget::Text),
                FieldHint::new("challenge", Widget::Hidden),
            ]
        },
    ));
    r.form(
        FormSpec::new::<external::ExternalSignupRequest>(
            "identity.external_signup",
            "Finish signing up through a sign-in provider: what the provider didn't give.",
            FormMethod::Post,
            "/auth/external/complete",
            None,
            const {
                &[
                    FieldHint::new("display_name", Widget::Text),
                    FieldHint::new("handle", Widget::Text),
                    FieldHint::new("email", Widget::Email),
                    FieldHint::new("token", Widget::Hidden),
                    FieldHint::new("locale", Widget::Hidden),
                    FieldHint::new("invite", Widget::Hidden),
                ]
            },
        )
        // The same agreement as signing up with a password.
        .notice("form.identity.register.notice", AGREEMENT),
    );
    r.form(FormSpec::new::<auth::TokenRequest>(
        "identity.verify_email",
        "Confirm an email address from the emailed link.",
        FormMethod::Post,
        "/auth/email/verify",
        None,
        const { &[FieldHint::new("token", Widget::Hidden)] },
    ));
    r.form(FormSpec::new::<unsubscribe::UnsubscribeRequest>(
        "identity.unsubscribe",
        "Switch off the emails an emailed unsubscribe link was sent with.",
        FormMethod::Post,
        "/email/unsubscribe",
        None,
        const { &[FieldHint::new("token", Widget::Hidden)] },
    ));
    r.form(FormSpec::new::<auth::ForgotPasswordRequest>(
        "identity.forgot_password",
        "Email a link to set a new password.",
        FormMethod::Post,
        "/auth/password/forgot",
        None,
        const { &[FieldHint::new("email", Widget::Email)] },
    ));
    r.form(FormSpec::new::<auth::ResetPasswordRequest>(
        "identity.reset_password",
        "Set a new password from the emailed link.",
        FormMethod::Post,
        "/auth/password/reset",
        None,
        const {
            &[
                FieldHint::new("password", Widget::Password),
                FieldHint::new("token", Widget::Hidden),
            ]
        },
    ));
}

/// Forms that change the account and its profiles.
fn account_forms(r: &mut Registrar<'_>) {
    r.form(
        FormSpec::new::<account::ChangeEmailRequest>(
            "identity.email",
            "Change the account's email; the new address is confirmed by email.",
            FormMethod::Post,
            "/me/email",
            None,
            const {
                &[
                    FieldHint::new("email", Widget::Email),
                    FieldHint::new("current_password", Widget::Password),
                ]
            },
        )
        .source("/me/email"),
    );
    r.form(FormSpec::new::<account::ChangePasswordRequest>(
        "identity.password",
        "Change the account's password; other sessions are signed out.",
        FormMethod::Post,
        "/me/password",
        None,
        const {
            &[
                FieldHint::new("current_password", Widget::Password),
                FieldHint::new("new_password", Widget::Password),
            ]
        },
    ));
    r.form(FormSpec::new::<account::DeleteAccountRequest>(
        "identity.delete_account",
        "Delete the account and sign it out everywhere.",
        FormMethod::Post,
        "/me/delete",
        None,
        const {
            &[
                FieldHint::new("current_password", Widget::Password),
                FieldHint::new("delete_content", Widget::Toggle),
            ]
        },
    ));
    r.form(FormSpec::new::<profiles::CreateProfileRequest>(
        "identity.new_profile",
        "Add a profile to the account: a person or an organization.",
        FormMethod::Post,
        "/profiles",
        Some(crate::permissions::PROFILES_CREATE),
        const {
            &[
                FieldHint::new("kind", Widget::Select),
                FieldHint::new("display_name", Widget::Text),
                FieldHint::new("handle", Widget::Text),
                FieldHint::new("visible_to", Widget::Select),
                FieldHint::new("contactable_by", Widget::Select),
            ]
        },
    ));
    r.form(
        FormSpec::new::<profiles::UpdateProfileRequest>(
            "identity.profile",
            "Edit a profile.",
            FormMethod::Patch,
            "/profiles/{id}",
            None,
            const {
                &[
                    FieldHint::new("display_name", Widget::Text).required(),
                    FieldHint::new("handle", Widget::Text),
                    FieldHint::new("about", Widget::Textarea),
                    FieldHint::new("visible_to", Widget::Select),
                    FieldHint::new("contactable_by", Widget::Select),
                ]
            },
        )
        .source("/profiles/{id}/editable"),
    );
}

fn blocks(r: &mut Registrar<'_>) {
    r.block(BlockSpec::new::<NoParams>(
        "identity.dashboard",
        "The member's dashboard: their profile and a count from each module (friends, posts, groups ...).",
        "/me/dashboard",
        false,
    ));
    r.block(BlockSpec::new::<NoParams>(
        "identity.sessions",
        "The account's signed-in sessions, each with a way to end it.",
        "/me/sessions",
        false,
    ));
    r.block(
        BlockSpec::new::<profiles::PeopleListBlock>(
            "identity.people",
            "People on the site, newest first, or the featured ones.",
            "/people",
            true,
        )
        .searchable(),
    );
    r.block(
        BlockSpec::new::<ItemParams>(
            "identity.profile",
            "A profile's card.",
            "/profiles/{id}",
            false,
        )
        .item_of("identity.people"),
    );
}

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(auth::register))
        .routes(routes!(auth::login))
        .routes(routes!(email_code::send))
        .routes(routes!(email_code::verify))
        .routes(routes!(oauth::get_client))
        .routes(routes!(oauth::authorize))
        .routes(routes!(oauth::token))
        .routes(routes!(auth::verify_two_factor))
        .routes(routes!(external::start))
        .routes(routes!(external::callback))
        .routes(routes!(external::complete))
        .routes(routes!(auth::logout))
        .routes(routes!(auth::verify_email))
        .routes(routes!(auth::resend_verification))
        .routes(routes!(auth::forgot_password))
        .routes(routes!(auth::reset_password))
        .routes(routes!(account::me, account::update_me))
        .routes(routes!(
            unsubscribe::unsubscribe_page,
            unsubscribe::unsubscribe
        ))
        .routes(routes!(crate::dashboard::dashboard))
        .routes(routes!(account::my_permission))
        .routes(routes!(account::set_active_profile))
        .routes(routes!(account::change_password))
        .routes(routes!(account::get_email, account::change_email))
        .routes(routes!(account::cancel_email_change))
        .routes(routes!(account::delete_account))
        .routes(routes!(account::list_sessions))
        .routes(routes!(account::revoke_session))
        .routes(routes!(account::revoke_other_sessions))
        .routes(routes!(account::start_totp))
        .routes(routes!(account::confirm_totp))
        .routes(routes!(account::disable_totp))
        .routes(routes!(account::renew_recovery_codes))
        .routes(routes!(account::confirm))
        .routes(routes!(account::send_confirmation_email))
        .routes(routes!(links::list_external_identities))
        .routes(routes!(links::remove_external_identity))
        .routes(routes!(
            elevation::list_elevations,
            elevation::open_elevation
        ))
        .routes(routes!(elevation::close_elevation))
        .routes(routes!(profiles::create_profile))
        .routes(routes!(
            profiles::get_profile,
            profiles::update_profile,
            profiles::delete_profile
        ))
        .routes(routes!(profiles::get_profile_by_handle))
        .routes(routes!(profiles::get_editable_profile))
        .routes(routes!(profiles::list_people))
        .routes(routes!(
            profiles::dismiss_profile,
            profiles::undismiss_profile
        ))
        .routes(routes!(profiles::list_dismissed))
        .routes(routes!(
            profiles::feature_profile,
            profiles::unfeature_profile
        ))
}

/// Which kind of session to create.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    /// Browser: session cookie plus CSRF token.
    #[default]
    Web,
    /// Native app or other client: bearer token in the response body.
    Native,
}

impl From<ClientKind> for SessionKind {
    fn from(kind: ClientKind) -> Self {
        match kind {
            ClientKind::Web => Self::Web,
            ClientKind::Native => Self::Native,
        }
    }
}

impl From<SessionKind> for ClientKind {
    fn from(kind: SessionKind) -> Self {
        match kind {
            SessionKind::Web => Self::Web,
            SessionKind::Native => Self::Native,
        }
    }
}

/// A new session. Web clients get cookies and `csrf_token`; native
/// clients get `token` to send as `Authorization: Bearer <token>`.
#[derive(Debug, Serialize, ToSchema)]
pub struct SessionInfo {
    pub session_id: Id,
    pub expires_at: DateTime<Utc>,
    /// Send as `X-CSRF-Token` on unsafe requests. Web sessions only.
    pub csrf_token: Option<String>,
    /// Native sessions only.
    pub token: Option<String>,
}

/// The body describing `session` and, for web sessions, its cookies.
pub(crate) fn session_parts(
    state: &AppState,
    session: NewSession,
) -> (SessionInfo, Vec<axum::http::HeaderValue>) {
    match session.kind {
        SessionKind::Web => {
            let csrf = state.ext::<Identity>().keys.csrf_token(session.id);
            let cookies = session_cookies(state, &session, &csrf);
            let info = SessionInfo {
                session_id: session.id,
                expires_at: session.expires_at,
                csrf_token: Some(csrf),
                token: None,
            };
            (info, cookies)
        }
        SessionKind::Native => {
            let info = SessionInfo {
                session_id: session.id,
                expires_at: session.expires_at,
                csrf_token: None,
                token: Some(session.token),
            };
            (info, Vec::new())
        }
    }
}

/// A JSON response with `Set-Cookie` headers.
pub(crate) fn with_cookies<T: Serialize>(
    status: StatusCode,
    body: T,
    cookies: Vec<axum::http::HeaderValue>,
) -> Response {
    let mut response = (status, Json(body)).into_response();
    for cookie in cookies {
        response.headers_mut().append(SET_COOKIE, cookie);
    }
    response
}

pub(crate) fn client_info(ip: ClientIp, headers: &HeaderMap) -> ClientInfo {
    ClientInfo {
        ip: ip.0.map(|ip| ip.to_string()),
        user_agent: headers
            .get(USER_AGENT)
            .and_then(|v| v.to_str().ok())
            .map(|ua| ua.chars().take(300).collect()),
    }
}
