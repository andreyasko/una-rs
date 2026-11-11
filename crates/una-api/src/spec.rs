//! What the routes' annotations leave out of the API document, added once
//! for every operation: how to authenticate, the problem every error is,
//! and the codes a problem can carry.

use una_kernel::http::SESSION_COOKIE;
use utoipa::openapi::path::Operation;
use utoipa::openapi::schema::{Object, ObjectBuilder, Schema, Type};
use utoipa::openapi::security::{
    ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityRequirement, SecurityScheme,
};
use utoipa::openapi::{Components, Content, OpenApi, Ref, RefOr, Response};

use crate::problem_codes::PROBLEM_CODES;

/// Completes the document:
///
/// - Security schemes, and every operation's security. An operation whose
///   route names none requires a session; open ones say so in their route
///   (`security((), ("session" = []), ("bearer" = []))`).
/// - A `default` problem response on every operation, and `401` on those
///   that require a session.
/// - `ProblemCode`, the enum of every `code`, which `Problem.code` refers to.
pub(crate) fn complete(mut doc: OpenApi) -> OpenApi {
    let components = doc.components.get_or_insert_with(Components::default);
    add_components(components);
    for item in doc.paths.paths.values_mut() {
        for operation in [
            &mut item.get,
            &mut item.put,
            &mut item.post,
            &mut item.delete,
            &mut item.patch,
        ]
        .into_iter()
        .flatten()
        {
            complete_operation(operation);
        }
    }
    doc
}

fn complete_operation(operation: &mut Operation) {
    let anonymous = SecurityRequirement::default();
    let open = match &operation.security {
        Some(requirements) => requirements.contains(&anonymous),
        None => {
            operation.security = Some(vec![
                SecurityRequirement::new("session", Vec::<String>::new()),
                SecurityRequirement::new("bearer", Vec::<String>::new()),
            ]);
            false
        }
    };
    let responses = &mut operation.responses.responses;
    if !open {
        responses.entry("401".to_owned()).or_insert_with(|| {
            problem("Not signed in, or the session has ended: `unauthenticated`, `invalid_token`.")
        });
    }
    responses
        .entry("default".to_owned())
        .or_insert_with(|| problem("Any other error, as a problem document."));
}

fn problem(description: &str) -> RefOr<Response> {
    let content = Content::new(Some(Ref::from_schema_name("Problem")));
    RefOr::T(
        Response::builder()
            .description(description)
            .content("application/problem+json", content)
            .build(),
    )
}

fn add_components(components: &mut Components) {
    components.add_security_scheme(
        "session",
        SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::with_description(
            SESSION_COOKIE,
            "The browser session from signing in. Unsafe requests must also send \
             `X-CSRF-Token` with the value of the `una_csrf` cookie, from an allowed `Origin`.",
        ))),
    );
    let mut bearer = Http::new(HttpAuthScheme::Bearer);
    bearer.description =
        Some("An opaque session token from signing in with `client: \"native\"`.".to_owned());
    components.add_security_scheme("bearer", SecurityScheme::Http(bearer));
    components.schemas.insert(
        "ProblemCode".to_owned(),
        RefOr::T(Schema::Object(
            ObjectBuilder::new()
                .schema_type(Type::String)
                .description(Some(
                    "What went wrong, for clients to localize. Field errors carry their own codes.",
                ))
                .enum_values(Some(PROBLEM_CODES.iter().copied()))
                .build(),
        )),
    );
    if let Some(RefOr::T(Schema::Object(Object { properties, .. }))) =
        components.schemas.get_mut("Problem")
    {
        properties.insert(
            "code".to_owned(),
            RefOr::Ref(Ref::from_schema_name("ProblemCode")),
        );
    }
}
