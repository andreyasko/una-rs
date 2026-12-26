//! What the routes' annotations leave out of the API document, added once
//! for every operation: how to authenticate, the problem every error is,
//! the codes a problem can carry, the headers every route honours, the
//! version prefix, and one way of saying a value can be null. What the
//! document must look like for Swift and Kotlin generators to read it is in
//! `docs/api-clients.md`.

use una_kernel::http::{Deprecation, SESSION_COOKIE};
use utoipa::openapi::path::Operation;
use utoipa::openapi::schema::{Object, ObjectBuilder, Schema, Type};
use utoipa::openapi::security::{
    ApiKey, ApiKeyValue, Http, HttpAuthScheme, SecurityRequirement, SecurityScheme,
};
use utoipa::openapi::{Components, Content, OpenApi, Ref, RefOr, Response};

use serde_json::{Map, Value, json};

use una_kernel::PayloadSpec;
use una_kernel::layout::BlockSpec;

use crate::API_PREFIX;
use crate::problem_codes::PROBLEM_CODES;

/// What modules declare besides routes, which the document describes.
pub(crate) struct Declared<'a> {
    pub blocks: &'a [BlockSpec],
    pub notifications: &'a [PayloadSpec],
    pub sync_types: &'a [PayloadSpec],
    /// Codes declared with `Registrar::problem_code`, published with
    /// [`PROBLEM_CODES`] in `ProblemCode`.
    pub problem_codes: &'a [&'static str],
}

/// The finished document: [`complete`], then what's simpler to say in JSON.
pub(crate) fn finish(doc: OpenApi, declared: &Declared<'_>) -> Value {
    let mut doc = serde_json::to_value(complete(doc, declared.problem_codes)).unwrap_or_default();
    doc["info"]["license"]["identifier"] = json!("MIT");
    page_items(&mut doc);
    versioned(&mut doc);
    block_data(&mut doc, declared.blocks);
    payloads(
        &mut doc,
        declared.notifications,
        Payloads {
            base: "Notification",
            tag: "kind",
            nullable: false,
            listing: "x-una-notifications",
        },
    );
    payloads(
        &mut doc,
        declared.sync_types,
        Payloads {
            base: "Change",
            tag: "type",
            nullable: true,
            listing: "x-una-sync-types",
        },
    );
    unions(&mut doc);
    headers(&mut doc);
    deprecation_headers(&mut doc);
    responses(&mut doc);
    nullable(&mut doc);
    always_sent(&mut doc);
    canonical_extensions(&mut doc);
    doc
}

/// Puts an object's `x-*` keys last, in name order. utoipa keeps an
/// operation's extensions in a hash map, so two of them (an operation's
/// `x-una-permission` and `x-una-secret`) would come out in another order
/// on every run, and `openapi.json` would never be the same twice.
fn canonical_extensions(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.keys().filter(|k| k.starts_with("x-")).nth(1).is_some() {
                let mut names: Vec<String> = map
                    .keys()
                    .filter(|k| k.starts_with("x-"))
                    .cloned()
                    .collect();
                names.sort();
                for name in names {
                    if let Some(extension) = map.shift_remove(&name) {
                        map.insert(name, extension);
                    }
                }
            }
            map.values_mut().for_each(canonical_extensions);
        }
        Value::Array(list) => list.iter_mut().for_each(canonical_extensions),
        _ => {}
    }
}

/// Completes the document:
///
/// - Security schemes, and every operation's security. An operation whose
///   route names none requires a session; open ones say so in their route
///   (`security((), ("session" = []), ("bearer" = []))`).
/// - A `default` problem response on every operation, `401` on those that
///   require a session, and the `503` any of them answers when the server
///   can't take the request now.
/// - `ProblemCode`, the enum of every `code`, which `Problem.code` refers to.
fn complete(mut doc: OpenApi, declared_codes: &[&'static str]) -> OpenApi {
    let components = doc.components.get_or_insert_with(Components::default);
    add_components(components, &problem_codes(declared_codes));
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
    // `deprecated` comes only from the marker, so the document and the
    // headers `layers::with_deprecations` sends say the same.
    if let Some(Ok(deprecation)) = Deprecation::of(operation) {
        operation.deprecated = Some(utoipa::openapi::Deprecated::True);
        let note = format!(
            "Deprecated since {}; stops working on {}. See {}.",
            deprecation.deprecated, deprecation.sunset, deprecation.link
        );
        operation.description = Some(match operation.description.take() {
            Some(text) if !text.is_empty() => format!("{text}\n\n{note}"),
            _ => note,
        });
    }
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
        responses
            .entry("401".to_owned())
            .or_insert_with(|| problem(NOT_SIGNED_IN));
    }
    responses
        .entry("503".to_owned())
        .or_insert_with(|| problem(UNAVAILABLE));
    responses
        .entry("default".to_owned())
        .or_insert_with(|| problem(ANY_PROBLEM));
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

/// The platform's codes in their order, then the ones modules declared that
/// it doesn't have, in theirs: the platform's document is the same whether
/// or not one of its modules also declares a code.
fn problem_codes(declared: &[&'static str]) -> Vec<&'static str> {
    let mut codes = PROBLEM_CODES.to_vec();
    for code in declared {
        if !codes.contains(code) {
            codes.push(code);
        }
    }
    codes
}

fn add_components(components: &mut Components, problem_codes: &[&'static str]) {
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
    let mut agent_key = Http::new(HttpAuthScheme::Bearer);
    agent_key.description =
        Some("An agent's webhook key, from its settings. Not a session.".to_owned());
    components.add_security_scheme("agentKey", SecurityScheme::Http(agent_key));
    components.add_security_scheme(
        "stripeSignature",
        SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
            "Stripe-Signature",
            "Stripe's signature of a webhook's body with the endpoint's signing secret. Not a session.",
        ))),
    );
    components.schemas.insert(
        "ProblemCode".to_owned(),
        RefOr::T(Schema::Object(
            ObjectBuilder::new()
                .schema_type(Type::String)
                .description(Some(
                    "What went wrong, for clients to localize. Field errors carry their own codes.",
                ))
                .enum_values(Some(problem_codes.iter().copied()))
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
/// - Writes take `Idempotency-Key`, except those the middleware never
///   records ([`recorded`]), and a replayed answer says so with
///   `Idempotent-Replayed`.
/// - `429`, `503`, and `409` on a write that takes a key, carry
///   `Retry-After`.
fn headers(doc: &mut Value) {
    let components = &mut doc["components"];
    components["parameters"] = json!({
        "IdempotencyKey": {
            "name": "Idempotency-Key",
            "in": "header",
            "required": false,
            "description": "A key the client makes up for this write, so that sending it again after a \
                            dropped connection answers as the first time did instead of doing it twice. \
                            Signed-in requests only. Kept for a week (the server's \
                            `http.idempotency_key_days`, never less) per account: sent again from any \
                            session of the account, one signed in since included, it answers as the \
                            first time; another account's same key is a key of its own. The same key \
                            acting as another profile answers `422 idempotency_key_other_profile`; with a \
                            different method, path, query or body, `422 idempotency_key_reused`; \
                            one still running answers `409 idempotency_in_progress`. Server errors, \
                            conflicts and rate limits aren't kept, so those can be retried, and neither \
                            are `403 confirmation_required` and `403 two_factor_required`, so the same \
                            key runs the write once the step is taken.",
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
            "description": "Seconds to wait before trying again: with `429`, with `503`, and with `409 idempotency_in_progress`.",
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
                default["headers"]["Idempotent-Replayed"] = header_ref("IdempotentReplayed");
            }
            for status in ["429", "503"] {
                if let Some(response) = responses.get_mut(status) {
                    response["headers"]["Retry-After"] = header_ref("RetryAfter");
                }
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
            } else if recorded(path, operation) {
                let responses = &mut operation["responses"];
                if let Some(responses) = responses.as_object_mut() {
                    for (status, response) in responses {
                        // Server errors, conflicts and rate limits aren't stored.
                        let stored = status.starts_with('2')
                            || (status.starts_with('4')
                                && !["408", "409", "425", "429"].contains(&status.as_str()));
                        if stored {
                            response["headers"]["Idempotent-Replayed"] =
                                header_ref("IdempotentReplayed");
                        }
                        if status == "409" {
                            response["headers"]["Retry-After"] = header_ref("RetryAfter");
                        }
                    }
                }
                add_parameter(operation, "IdempotencyKey");
            }
        }
    }
}

/// Every answer of a deprecated operation carries `Deprecation`, `Sunset`
/// and `Link` (docs/api-versioning.md). A pass of its own after
/// [`headers`], which adds the `304` that carries them too. The header
/// components are there only while something is deprecated.
fn deprecation_headers(doc: &mut Value) {
    const HEADERS: [&str; 3] = ["Deprecation", "Sunset", "Link"];
    let mut any = false;
    let Some(paths) = doc["paths"].as_object_mut() else {
        return;
    };
    for operation in paths
        .values_mut()
        .filter_map(Value::as_object_mut)
        .flat_map(|item| item.values_mut())
    {
        if operation.get("deprecated") != Some(&Value::Bool(true)) {
            continue;
        }
        let Some(responses) = operation["responses"].as_object_mut() else {
            continue;
        };
        for response in responses.values_mut() {
            for name in HEADERS {
                response["headers"][name] = header_ref(name);
            }
        }
        any = true;
    }
    if !any {
        return;
    }
    let headers = &mut doc["components"]["headers"];
    headers["Deprecation"] = json!({
        "description": "When this operation was deprecated: `@` and Unix seconds (RFC 9745).",
        "schema": { "type": "string", "pattern": "^@[0-9]+$" },
    });
    headers["Sunset"] = json!({
        "description": "The date after which this operation may stop working, an HTTP date (RFC 8594). The date alone changes nothing: the operation answers as before until a release that removes it, and from then on answers `410` with the code `gone`.",
        "schema": { "type": "string" },
    });
    headers["Link"] = json!({
        "description": "The changelog entry that says what to use instead, with `rel=\"deprecation\"`.",
        "schema": { "type": "string" },
    });
}

/// Whether `una_kernel::idempotency` records this write. It skips sign-in
/// routes and answers that set cookies, which carry credentials; routes
/// marked `x-una-secret`, whose body or answer is a secret; uploads,
/// which stream their bodies; streamed answers; and requests that carry no
/// session, such as an agent's webhook with its own key.
fn recorded(path: &str, operation: &Value) -> bool {
    let has = |content: &Value, prefix: &str| {
        content
            .as_object()
            .is_some_and(|c| c.keys().any(|kind| kind.starts_with(prefix)))
    };
    let streamed = operation["responses"]
        .as_object()
        .is_some_and(|r| r.values().any(|r| has(&r["content"], "text/event-stream")));
    let session = operation["security"].as_array().is_some_and(|s| {
        s.iter()
            .any(|r| !r["session"].is_null() || !r["bearer"].is_null())
    });
    session
        && !streamed
        && !has(&operation["requestBody"]["content"], "multipart/")
        && !path.starts_with("/auth/")
        && path != "/me/delete"
        && operation[una_kernel::http::SECRET_EXTENSION] != json!(true)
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

/// One way of saying a value can be null, the one client generators read
/// (`docs/api-clients.md`): `type: [<type>, "null"]` where the schema has a
/// type, and `oneOf: [{$ref}, {type: "null"}]`, null last, for a reference,
/// which can't carry a type. utoipa writes the first, and puts `null` first
/// in the second.
fn nullable(value: &mut Value) {
    match value {
        Value::Object(object) => {
            object.values_mut().for_each(nullable);
            let Some(Value::Array(branches)) = object.get_mut("oneOf") else {
                return;
            };
            let Some(at) = branches.iter().position(|b| b["type"] == "null") else {
                return;
            };
            if branches.len() == 2 && branches[1 - at]["type"].is_string() {
                let Value::Object(mut inner) = branches.swap_remove(1 - at) else {
                    return;
                };
                let kind = inner.remove("type").unwrap_or_default();
                object.remove("oneOf");
                object.insert("type".to_owned(), json!([kind, "null"]));
                for (key, child) in inner {
                    object.entry(key).or_insert(child);
                }
            } else if at + 1 != branches.len() {
                let null = branches.remove(at);
                branches.push(null);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(nullable),
        _ => {}
    }
}

/// Whether a schema allows null.
fn allows_null(schema: &Value) -> bool {
    let listed = |key: &str| {
        schema[key]
            .as_array()
            .is_some_and(|b| b.iter().any(|b| b["type"] == "null" || b == "null"))
    };
    listed("oneOf") || listed("type")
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

/// A page's items refer to the item's schema. utoipa repeats a generic's
/// parameter inline, which gives each client two unrelated types for the
/// same thing.
fn page_items(doc: &mut Value) {
    let Some(schemas) = doc["components"]["schemas"].as_object_mut() else {
        return;
    };
    let pages: Vec<String> = schemas
        .keys()
        .filter(|name| name.starts_with("Page_"))
        .cloned()
        .collect();
    for page in pages {
        let item = &page["Page_".len()..];
        if schemas.get(item) == Some(&schemas[&page]["properties"]["items"]["items"]) {
            schemas[&page]["properties"]["items"]["items"] =
                json!({ "$ref": format!("#/components/schemas/{item}") });
        }
    }
}

const ANY_PROBLEM: &str = "Any other error, as a problem document.";
const NOT_SIGNED_IN: &str =
    "Not signed in, or the session has ended: `unauthenticated`, `invalid_token`.";
const UNAVAILABLE: &str = "The server can't take the request now: `overloaded` (too many at once), \
                           `timeout` (no answer in time; a write may have happened), \
                           `ids_unavailable`. Try again after `Retry-After`.";

/// Every response has a description, which OpenAPI requires and generators
/// insist on, and the problem responses every operation shares are
/// components, not a copy per operation.
fn responses(doc: &mut Value) {
    let mut shared = Map::new();
    let Some(paths) = doc["paths"].as_object_mut() else {
        return;
    };
    for operation in paths
        .values_mut()
        .filter_map(Value::as_object_mut)
        .flat_map(|item| item.values_mut())
    {
        let Some(responses) = operation["responses"].as_object_mut() else {
            continue;
        };
        for (status, response) in responses {
            let name = match response["description"].as_str() {
                // A deprecated operation's answers carry its headers, so
                // they stay its own and out of the shared ones.
                Some(ANY_PROBLEM | NOT_SIGNED_IN | UNAVAILABLE)
                    if response.pointer("/headers/Deprecation").is_some() =>
                {
                    continue;
                }
                Some(ANY_PROBLEM) => "Problem",
                Some(NOT_SIGNED_IN) => "Unauthenticated",
                Some(UNAVAILABLE) => "Unavailable",
                Some(text) if !text.is_empty() => continue,
                _ => {
                    let reason = status
                        .parse::<u16>()
                        .ok()
                        .and_then(|code| axum::http::StatusCode::from_u16(code).ok())
                        .and_then(|code| code.canonical_reason())
                        .unwrap_or("Answer");
                    response["description"] = json!(format!("{reason}."));
                    continue;
                }
            };
            let whole = std::mem::replace(
                response,
                json!({ "$ref": format!("#/components/responses/{name}") }),
            );
            shared.entry(name).or_insert(whole);
        }
    }
    doc["components"]["responses"] = Value::Object(shared);
}

/// `posts.list` → `PostsList`.
fn pascal(name: &str) -> String {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (first, rest) = part.split_at(1);
            format!("{}{rest}", first.to_ascii_uppercase())
        })
        .collect()
}

fn schema_ref(name: &str) -> Value {
    json!({ "$ref": format!("#/components/schemas/{name}") })
}

/// A union as generators can read it (`docs/api-clients.md`): its members
/// are named schemas, and a `discriminator` maps the tag's values to them.
fn union(description: Option<Value>, tag: &str, members: &[(String, String)]) -> Value {
    let mapping: Map<String, Value> = members
        .iter()
        .map(|(value, name)| (value.clone(), json!(format!("#/components/schemas/{name}"))))
        .collect();
    let mut union = json!({
        "oneOf": members.iter().map(|(_, name)| schema_ref(name)).collect::<Vec<_>>(),
        "discriminator": { "propertyName": tag, "mapping": mapping },
    });
    if let Some(description) = description {
        union["description"] = description;
    }
    union
}

/// The property of `member` that holds exactly one value: a tag.
fn tag_of(member: &Value) -> Option<(String, String)> {
    member["properties"]
        .as_object()?
        .iter()
        .find_map(
            |(name, schema)| match schema["enum"].as_array()?.as_slice() {
                [Value::String(value)] => Some((name.clone(), value.clone())),
                _ => None,
            },
        )
}

/// Tagged enums (`#[serde(tag = "…")]`) come out of utoipa as a `oneOf` of
/// unnamed objects. Each member becomes a schema named after the union and
/// its tag (`TargetRoute`), and the union gets its discriminator.
fn unions(doc: &mut Value) {
    let Some(schemas) = doc["components"]["schemas"].as_object_mut() else {
        return;
    };
    let names: Vec<String> = schemas.keys().cloned().collect();
    for name in names {
        let Some(members) = schemas[&name]["oneOf"].as_array() else {
            continue;
        };
        let tags: Vec<(String, String)> = members.iter().filter_map(tag_of).collect();
        let Some((tag, _)) = tags.first().cloned() else {
            continue;
        };
        if tags.len() != members.len() || members.len() < 2 || tags.iter().any(|(t, _)| *t != tag) {
            continue;
        }
        let members = members.clone();
        let named: Vec<(String, String)> = tags
            .into_iter()
            .map(|(_, value)| {
                let member = format!("{name}{}", pascal(&value));
                (value, member)
            })
            .collect();
        for ((_, member), schema) in named.iter().zip(members) {
            schemas.insert(member.clone(), schema);
        }
        let description = schemas[&name].get("description").cloned();
        schemas.insert(name, union(description, &tag, &named));
    }
}

/// `x-una-blocks` lists every block type with the GET route it reads, and
/// `ResolvedBlock` becomes a union on `kind` whose `data` is that route's
/// answer, so clients get each block's data typed. A server newer than a
/// client can send kinds the client's union doesn't have.
fn block_data(doc: &mut Value, blocks: &[BlockSpec]) {
    doc["x-una-blocks"] = blocks
        .iter()
        .map(|b| {
            (
                b.kind.to_owned(),
                json!({ "endpoint": b.endpoint, "paged": b.paged }),
            )
        })
        .collect::<Map<String, Value>>()
        .into();
    let base = doc["components"]["schemas"]["ResolvedBlock"].clone();
    if !base["properties"].is_object() {
        return;
    }
    // Built into the layout module: the block's own text, and a menu.
    let mut kinds: Vec<(String, Value)> = vec![
        (
            "layout.menu".to_owned(),
            json!({ "type": "array", "items": schema_ref("MenuItem") }),
        ),
        ("layout.text".to_owned(), schema_ref("TextBlockData")),
        ("layout.intro".to_owned(), schema_ref("IntroBlockData")),
    ];
    for block in blocks {
        let answer = &doc["paths"][block.endpoint]["get"]["responses"]["200"]["content"]["application/json"]
            ["schema"];
        if !answer.is_null() {
            kinds.push((block.kind.to_owned(), answer.clone()));
        }
    }
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    let schemas = &mut doc["components"]["schemas"];
    schemas["TextBlockData"] = json!({
        "type": "object",
        "description": "A text block's own text, and its translations by locale.",
        "required": ["body_html"],
        "properties": {
            "body_html": { "type": "string" },
            "translations": { "type": "object", "additionalProperties": { "type": "string" } },
        },
    });
    let words = json!({
        "type": "object",
        "required": ["title", "slogan"],
        "properties": {
            "title": { "type": "string" },
            "slogan": { "type": "string" },
            "action": { "type": "string", "description": "The button's label; the default's when it isn't here." },
        },
    });
    schemas["IntroBlockData"] = json!({
        "type": "object",
        "description": "A landing's intro: plain text with the site's name in place, its picture and button, and whether the viewer is signed in (a member is shown the way to their dashboard), with the words in other languages by locale.",
        "required": ["title", "slogan", "illustration", "picture", "action", "signed_in"],
        "properties": {
            "title": { "type": "string" },
            "slogan": { "type": "string" },
            "illustration": { "type": "boolean", "description": "Whether to draw `picture`." },
            "picture": { "type": "string", "enum": ["shapes", "phone"], "description": "Basic shapes, or a phone with a sample feed beside the words." },
            "action": {
                "description": "The button under the words, if there is one. `href` is a path on this site or an http or https address.",
                "oneOf": [
                    {
                        "type": "object",
                        "required": ["label", "href"],
                        "properties": { "label": { "type": "string" }, "href": { "type": "string" } },
                    },
                    { "type": "null" },
                ],
            },
            "signed_in": { "type": "boolean" },
            "translations": { "type": "object", "additionalProperties": words },
        },
    });
    let mut members = Vec::new();
    for (kind, data) in kinds {
        let name = format!("{}Block", pascal(&kind));
        if !schemas[&name].is_null() {
            continue;
        }
        let mut member = base.clone();
        member["properties"]["kind"] = json!({ "type": "string", "enum": [kind] });
        let description = member["properties"]["data"]["description"].take();
        member["properties"]["data"] =
            json!({ "description": description, "oneOf": [data, { "type": "null" }] });
        schemas[&name] = member;
        members.push((kind, name));
    }
    schemas["ResolvedBlock"] = union(base.get("description").cloned(), "kind", &members);
}

/// How a schema with a named payload becomes a union.
struct Payloads {
    /// The schema that carries the payload in `data`.
    base: &'static str,
    /// Its property that names the payload.
    tag: &'static str,
    /// `data` can be null (a sync tombstone has none).
    nullable: bool,
    /// The extension that lists the names with their descriptions.
    listing: &'static str,
}

/// `base` becomes a union on `tag` with a member per declared payload,
/// whose `data` is that payload's type: `SocialCommentNotification`,
/// `ActivityChange`. A server newer than a client can send names the
/// client's union doesn't have.
fn payloads(doc: &mut Value, specs: &[PayloadSpec], how: Payloads) {
    let Payloads {
        base,
        tag,
        nullable,
        listing,
    } = how;
    let whole = doc["components"]["schemas"][base].clone();
    if specs.is_empty() || !whole["properties"].is_object() {
        return;
    }
    doc[listing] = specs
        .iter()
        .map(|s| (s.kind.to_owned(), json!({ "description": s.description })))
        .collect::<Map<String, Value>>()
        .into();
    let schemas = &mut doc["components"]["schemas"];
    let mut specs: Vec<&PayloadSpec> = specs.iter().collect();
    specs.sort_by_key(|s| s.kind);
    let mut members = Vec::new();
    for spec in specs {
        for (name, schema) in spec.schemas() {
            if schemas[&name].is_null() {
                schemas[&name] = schema;
            }
        }
        let name = format!("{}{base}", pascal(spec.kind));
        if !schemas[&name].is_null() {
            continue;
        }
        let mut member = whole.clone();
        member["properties"][tag] = json!({ "type": "string", "enum": [spec.kind] });
        let data = schema_ref(&spec.schema_name());
        let description = member["properties"]["data"]["description"].take();
        member["properties"]["data"] = if nullable {
            json!({ "description": description, "oneOf": [data, { "type": "null" }] })
        } else {
            data
        };
        member["description"] = json!(spec.description);
        schemas[&name] = member;
        members.push((spec.kind.to_owned(), name));
    }
    schemas[base] = union(whole.get("description").cloned(), tag, &members);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn extensions_come_last_in_name_order() {
        let mut doc = json!({
            "paths": { "/a": { "post": {
                "x-una-secret": true,
                "operationId": "a",
                "x-una-permission": ["studio.configuration"],
            } } },
        });
        super::canonical_extensions(&mut doc);
        let keys: Vec<&String> = doc["paths"]["/a"]["post"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        assert_eq!(keys, ["operationId", "x-una-permission", "x-una-secret"]);
    }
}
