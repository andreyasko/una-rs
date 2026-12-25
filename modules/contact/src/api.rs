use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use una_acl::Acl;
use una_core::validate::Checks;
use una_core::{FieldError, Result, Validate};
use una_identity::MaybeViewer;
use una_kernel::http::{ApiResult, ClientIp, Problem, Valid};
use una_kernel::{AppState, rate};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::messages::{self, CheckedMessage, Recipient, Writer};
use crate::permissions;

pub(crate) fn routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(send_contact_message))
}

/// Messages one address may send in [`PERIOD`], and everyone together.
const PER_ADDRESS: u32 = 5;
const PER_SITE: u32 = 100;
const PERIOD: Duration = Duration::from_hours(1);

/// What someone writes to the site. Lengths are in characters, without the
/// spaces around.
#[derive(Debug, Deserialize, ToSchema)]
pub struct NewContactMessage {
    /// Who writes, on one line.
    #[schema(min_length = 1, max_length = 150)]
    pub name: String,
    /// Where the site may answer.
    pub email: String,
    /// What it's about, on one line.
    #[schema(min_length = 5, max_length = 250)]
    pub subject: String,
    /// Plain text.
    #[schema(min_length = 10, max_length = 5000)]
    pub body: String,
}

impl Validate for NewContactMessage {
    type Checked = CheckedMessage;

    fn validate(self) -> std::result::Result<CheckedMessage, Vec<FieldError>> {
        let mut checks = Checks::default();
        let email = checks.take(una_identity::validate_email(&self.email).map_err(|e| vec![e]));
        let message = CheckedMessage {
            name: text(&mut checks, "name", &self.name, 1, 150),
            email: email.unwrap_or_default(),
            subject: text(&mut checks, "subject", &self.subject, 5, 250),
            body: text(&mut checks, "body", &self.body, 10, 5_000),
        };
        checks.finish(message)
    }
}

/// `text` trimmed, once it is `min` to `max` characters and holds none it
/// can't. Only the body has more than one line: a break or a tab pasted into
/// another field, where nobody sees it, is the space it looks like.
fn text(checks: &mut Checks, field: &str, text: &str, min: usize, max: usize) -> String {
    let breaks = ['\n', '\t', '\u{2028}', '\u{2029}'];
    let mut text = text.trim().replace("\r\n", "\n").replace('\r', "\n");
    if field != "body" {
        text = text.replace(breaks, " ");
    }
    let odd = |c: char| c.is_control() && !breaks.contains(&c);
    if !(min..=max).contains(&text.chars().count()) {
        checks.fail(
            field,
            "invalid_length",
            format!("Use {min} to {max} characters."),
        );
    } else if text.contains(odd) {
        checks.fail(field, "invalid_characters", "Use no control characters.");
    }
    text
}

/// Sends the site a message. It is emailed to the address the site set for
/// them, or else to its first administrator, and to nobody else. Five an
/// hour may be sent from one address, and a hundred to the site.
#[utoipa::path(
    post, path = "/contact", tag = "contact", operation_id = "sendContactMessage", security((), ("session" = []), ("bearer" = [])),
    request_body = NewContactMessage,
    responses(
        (status = 202, description = "Received."),
        (status = 403, description = "`permission_denied`, or `contact_closed`: the site has nobody to send it to.", body = Problem, content_type = "application/problem+json"),
        (status = 422, body = Problem, content_type = "application/problem+json"),
        (status = 429, body = Problem, content_type = "application/problem+json"),
    ),
)]
async fn send_contact_message(
    State(state): State<AppState>,
    viewer: MaybeViewer,
    ip: ClientIp,
    headers: HeaderMap,
    Valid(message): Valid<NewContactMessage>,
) -> ApiResult<StatusCode> {
    state
        .ext::<Acl>()
        .check(&viewer.roles(), permissions::SEND)?;
    let to = Recipient::find(&state).await?;
    let from = match viewer.account_id() {
        Some(account) => Writer::Account(account),
        None => Writer::Guest(repeat_key(&headers, &message)),
    };
    if messages::sent_already(&state, &from).await? {
        return Ok(StatusCode::ACCEPTED);
    }
    limit(&state, &ip).await?;
    messages::send(&state, from, &message, to).await?;
    Ok(StatusCode::ACCEPTED)
}

/// What a guest's message sent again has in common with the first: its
/// `Idempotency-Key` and its words. The kernel keeps keys for signed-in
/// people alone, and clients send any keyed write again whose answer was
/// lost.
fn repeat_key(headers: &HeaderMap, message: &CheckedMessage) -> Option<Vec<u8>> {
    let key = headers.get("idempotency-key")?;
    let mut hash = Sha256::new();
    for part in [
        key.as_bytes(),
        message.name.as_bytes(),
        message.email.as_bytes(),
        message.subject.as_bytes(),
        message.body.as_bytes(),
    ] {
        hash.update(part);
        // In none of them, so that no two messages run together the same.
        hash.update([0]);
    }
    Some(hash.finalize().to_vec())
}

/// Counts a message against its address, and then against the site's, which
/// keeps many addresses together from filling its mailbox.
async fn limit(state: &AppState, ip: &ClientIp) -> Result<()> {
    let address = format!("contact.send:{}", ip.key());
    rate::hit(state.db(), &address, PER_ADDRESS, PERIOD).await?;
    rate::hit(state.db(), "contact.send", PER_SITE, PERIOD).await
}
