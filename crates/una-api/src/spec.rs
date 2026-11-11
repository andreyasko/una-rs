//! What the routes' annotations leave out of the API document, added once
//! for every operation: how to authenticate, the problem every error is,
//! the codes a problem can carry, the headers every route honours, the
//! version prefix, and one way of saying a value can be null.

use una_kernel::http::SESSION_COOKIE;
use utoipa::openapi::path::Operation;
use utoipa::openapi::schema::{Object, ObjectBuilder, Schema, Type};
use utoipa::openapi::security::{
    ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityRequirement, SecurityScheme,
};
use utoipa::openapi::{Components, Content, OpenApi, Ref, RefOr, Response};

use serde_json::{Map, Value, json};

use crate::API_PREFIX;
use crate::problem_codes::PROBLEM_CODES;

/// The finished document: [`complete`], then what's simpler to say in JSON.
pub(crate) fn finish(doc: OpenApi) -> Value {
    let mut doc = serde_json::to_value(complete(doc)).expect("the API document serializes");
    versioned(&mut doc);
    headers(&mut doc);
    nullable(&mut doc);
    always_sent(&mut doc);
    doc
}

/// Completes the document:
///
/// - Security schemes, and every operation's security. An operation whose
///   route names none requires a session; open ones say so in their route
///   (`security((), ("session" = []), ("bearer" = []))`).
/// - A `default` problem response on every operation, and `401` on those
///   that require a session.
/// - `ProblemCode`, the enum of every `code`, which `Problem.code` refers to.
fn complete(mut doc: OpenApi) -> OpenApi {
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

/// Paths relative to `servers`, which carries the version prefix, so a
/// generated client takes the site's address and nothing else.
fn versioned(doc: &mut Value) {
    if let Some(paths) = doc["paths"].as_object_mut() {
        *paths = std::mem::take(paths)
            .into_iter()
            .map(|(path, item)| match path.strip_prefix(API_PREFIX) {
                Some(rest) => (rest.to_owned(), item),
                None => (path, item),
            })
            .collect();
    }
    doc["servers"] = json!([{
        "url": API_PREFIX,
        "description": "Version 1 of the API, on the site's own address.",
    }]);
}

const UNSAFE: [&str; 4] = ["post", "put", "patch", "delete"];

/// The headers every route honours, as reusable components:
///
/// - GETs answered with JSON take `If-None-Match`, answer with an `ETag`,
///   and may answer `304`.
/// - Writes take `Idempotency-Key`, except sign-in routes (`/auth/…`), and a
///   replayed answer says so with `Idempotent-Replayed`.
/// - Any error may carry `Retry-After`.
fn headers(doc: &mut Value) {
    let components = &mut doc["components"];
    components["parameters"] = json!({
        "IdempotencyKey": {
            "name": "Idempotency-Key",
            "in": "header",
            "required": false,
            "description": "A key the client makes up for this write, so that sending it again after a \
                            dropped connection answers as the first time did instead of doing it twice. \
                            Kept for a day per session; signed-in requests only. The same key with a \
                            different method, path or body answers `422 idempotency_key_reused`; one \
                            still running answers `409 idempotency_in_progress`.",
            "schema": { "type": "string", "minLength": 1, "maxLength": 255, "pattern": "^[!-~]+$" },
        },
        "IfNoneMatch": {
            "name": "If-None-Match",
            "in": "header",
            "required": false,
            "description": "The `ETag` of the copy the client has; `304` when it's current.",
            "schema": { "type": "string" },
        },
    });
    components["headers"] = json!({
        "ETag": {
            "description": "A weak tag of this answer, for `If-None-Match`.",
            "schema": { "type": "string" },
        },
        "IdempotentReplayed": {
            "description": "Present when this is the stored answer to an earlier request with the same `Idempotency-Key`.",
            "schema": { "type": "string", "enum": ["true"] },
        },
        "RetryAfter": {
            "description": "Seconds to wait before trying again: with `429`, and with `409 idempotency_in_progress`.",
            "schema": { "type": "integer", "minimum": 1 },
        },
    });
    let Some(paths) = doc["paths"].as_object_mut() else {
        return;
    };
    for (path, item) in paths {
        let Some(item) = item.as_object_mut() else {
            continue;
        };
        for (method, operation) in item {
            let get = method == "get";
            if !get && !UNSAFE.contains(&method.as_str()) {
                continue;
            }
            let responses = &mut operation["responses"];
            if let Some(default) = responses.get_mut("default") {
                default["headers"]["Retry-After"] = header_ref("RetryAfter");
            }
            if get {
                if responses["200"]["content"]["application/json"].is_null() {
                    continue;
                }
                responses["200"]["headers"]["ETag"] = header_ref("ETag");
                responses["304"] = json!({
                    "description": "Not Modified: the copy named by `If-None-Match` is current.",
                    "headers": { "ETag": header_ref("ETag") },
                });
                add_parameter(operation, "IfNoneMatch");
            } else if !path.starts_with("/auth/") {
                if let Some(responses) = responses.as_object_mut() {
                    for (status, response) in responses {
                        if status.starts_with('2') {
                            response["headers"]["Idempotent-Replayed"] =
                                header_ref("IdempotentReplayed");
                        }
                    }
                }
                add_parameter(operation, "IdempotencyKey");
            }
        }
    }
}

fn header_ref(name: &str) -> Value {
    json!({ "$ref": format!("#/components/headers/{name}") })
}

fn add_parameter(operation: &mut Value, name: &str) {
    let parameter = json!({ "$ref": format!("#/components/parameters/{name}") });
    match operation["parameters"].as_array_mut() {
        Some(parameters) => parameters.push(parameter),
        None => operation["parameters"] = json!([parameter]),
    }
}

/// Keywords that describe a value rather than constrain it; they stay
/// outside the `oneOf` when a schema becomes nullable.
const ANNOTATIONS: [&str; 8] = [
    "description",
    "title",
    "default",
    "example",
    "examples",
    "deprecated",
    "readOnly",
    "writeOnly",
];

/// One way of saying a value can be null: `oneOf: [<schema>, {type: null}]`.
/// utoipa writes `type: [<type>, "null"]` for plain values and puts `null`
/// first in a `oneOf` for references.
fn nullable(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for child in object.values_mut() {
                nullable(child);
            }
            if let Some(Value::Array(types)) = object.get("type")
                && types.iter().any(|t| t == "null")
            {
                let mut rest: Vec<Value> = types.iter().filter(|t| *t != "null").cloned().collect();
                let mut inner = Map::new();
                let mut outer = Map::new();
                for (key, child) in std::mem::take(object) {
                    if ANNOTATIONS.contains(&key.as_str()) {
                        outer.insert(key, child);
                    } else if key == "enum" {
                        let values: Vec<Value> = child
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|v| !v.is_null())
                            .cloned()
                            .collect();
                        inner.insert(key, Value::Array(values));
                    } else if key != "type" {
                        inner.insert(key, child);
                    }
                }
                let kind = if rest.len() == 1 {
                    rest.remove(0)
                } else {
                    Value::Array(rest)
                };
                inner.insert("type".to_owned(), kind);
                outer.insert(
                    "oneOf".to_owned(),
                    json!([Value::Object(inner), { "type": "null" }]),
                );
                *object = outer;
            } else if let Some(Value::Array(branches)) = object.get_mut("oneOf") {
                if let Some(at) = branches.iter().position(|b| b["type"] == "null")
                    && at + 1 != branches.len()
                {
                    let null = branches.remove(at);
                    branches.push(null);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(nullable),
        _ => {}
    }
}

/// Whether a schema allows null.
fn allows_null(schema: &Value) -> bool {
    schema["oneOf"]
        .as_array()
        .is_some_and(|b| b.iter().any(|b| b["type"] == "null"))
}

/// In answers, a property is either always sent (required, and null when
/// there's nothing) or left out when empty (never null): the server
/// serializes every `Option` field, and only skips empty lists and default
/// designs. So every nullable property of a schema only answers use is
/// required. Schemas requests use too keep their properties optional, since
/// a request may leave them out.
fn always_sent(doc: &mut Value) {
    let mut sent = std::collections::BTreeSet::new();
    let mut pending: Vec<String> = Vec::new();
    for item in doc["paths"]
        .as_object()
        .into_iter()
        .flat_map(|p| p.values())
    {
        for operation in item.as_object().into_iter().flat_map(|i| i.values()) {
            collect_refs(&operation["requestBody"], &mut pending);
            collect_refs(&operation["parameters"], &mut pending);
        }
    }
    while let Some(name) = pending.pop() {
        if sent.insert(name.clone()) {
            collect_refs(&doc["components"]["schemas"][&name], &mut pending);
        }
    }
    let Some(schemas) = doc["components"]["schemas"].as_object_mut() else {
        return;
    };
    for (name, schema) in schemas {
        if !sent.contains(name) {
            require_nullable(schema);
        }
    }
}

fn collect_refs(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(object) => {
            if let Some(name) = object
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|r| r.strip_prefix("#/components/schemas/"))
            {
                out.push(name.to_owned());
            }
            object.values().for_each(|v| collect_refs(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| collect_refs(v, out)),
        _ => {}
    }
}

/// Marks the nullable properties of `schema`, and of the objects inline in
/// it, as required.
fn require_nullable(schema: &mut Value) {
    match schema {
        Value::Object(object) => {
            let nullable: Vec<String> = object
                .get("properties")
                .and_then(Value::as_object)
                .map(|p| {
                    p.iter()
                        .filter(|(_, s)| allows_null(s))
                        .map(|(name, _)| name.clone())
                        .collect()
                })
                .unwrap_or_default();
            if !nullable.is_empty() {
                let required = object
                    .entry("required")
                    .or_insert_with(|| Value::Array(Vec::new()));
                if let Value::Array(required) = required {
                    for name in nullable {
                        if !required.iter().any(|r| *r == name) {
                            required.push(Value::String(name));
                        }
                    }
                }
            }
            object.values_mut().for_each(require_nullable);
        }
        Value::Array(items) => items.iter_mut().for_each(require_nullable),
        _ => {}
    }
}
