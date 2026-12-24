//! Open tool registry and execution for agents.
//!
//! Built-in tools and external modules register typed [`ToolSpec`] entries with
//! a fixed [`ToolSeverity`] (`read`, `low`, `medium`, `high`, `critical`) and a
//! `personal_data` declaration. Models cannot downgrade tool severity. Built-in
//! tools execute through the site's in-process API router, so ACLs, quotas and
//! audit rules apply identically: under the agent's Bearer session, except that
//! an approved call to the admin API runs as the person who approved it
//! ([`Approver`]).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::request::Builder;
use axum::http::{Method, Request, header};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tower::ServiceExt;
use una_admin::permissions;
use una_identity::{MaybeViewer, Viewer};
use una_kernel::AppState;
use una_kernel::http::ClientIp;
use utoipa::ToSchema;

use crate::provider::ToolDef;
use crate::run::Agent;

/// What a tool sends back to the model, at most.
const MAX_RESULT_CHARS: usize = 12_000;
/// Responses larger than this are refused rather than read.
const MAX_RESPONSE_BYTES: usize = 1 << 20;

/// Fixed-at-registration risk severity for a tool; models cannot downgrade it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ToolSeverity {
    Read,
    Low,
    Medium,
    High,
    Critical,
}

impl ToolSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "read" => Some(Self::Read),
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            "critical" => Some(Self::Critical),
            _ => None,
        }
    }

    pub fn is_high_risk(self) -> bool {
        matches!(self, Self::High | Self::Critical)
    }
}

/// Who approved a call, as they were when they did.
#[derive(Debug, Clone)]
pub struct Approver {
    pub viewer: Viewer,
    pub ip: ClientIp,
}

/// Runtime context passed to a custom tool handler.
pub struct ToolInvocation<'a> {
    pub state: &'a AppState,
    /// The agent's own session: what the tool does with it, the agent did.
    pub token: &'a str,
    pub input: &'a Value,
    /// Who approved this call, when it waited for approval. A tool that
    /// changes how the site is run does it with this person's permissions,
    /// never the agent's; one that speaks for the agent (a post, a comment)
    /// stays the agent's.
    pub approver: Option<&'a Approver>,
}

/// Async handler for a registered tool returning `(output_text, failed)`.
pub type ToolHandler =
    Arc<dyn for<'a> Fn(ToolInvocation<'a>) -> BoxFuture<'a, (String, bool)> + Send + Sync>;

/// Metadata and execution handler for one registered agent tool.
#[derive(Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub severity: ToolSeverity,
    /// True when the tool reads personal data (requires permission + audit).
    pub personal_data: bool,
    pub schema: Value,
    pub handler: ToolHandler,
}

impl ToolSpec {
    pub(crate) fn to_def(&self) -> ToolDef {
        ToolDef {
            name: self.name,
            description: self.description,
            schema: self.schema.clone(),
        }
    }
}

/// Extension holding every registered built-in and module-provided tool.
#[derive(Default)]
pub struct ToolRegistry {
    order: RwLock<Vec<&'static str>>,
    tools: RwLock<HashMap<&'static str, ToolSpec>>,
}

impl ToolRegistry {
    pub fn with_builtins() -> Self {
        let registry = Self::default();
        for spec in builtin_specs() {
            registry.register(spec);
        }
        registry
    }

    /// Registers a tool (or replaces an existing registration by name).
    pub fn register(&self, spec: ToolSpec) {
        let name = spec.name;
        let mut map = self.tools.write().unwrap_or_else(|e| e.into_inner());
        let is_new = !map.contains_key(name);
        map.insert(name, spec);
        if is_new {
            self.order
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .push(name);
        }
    }

    pub fn get(&self, name: &str) -> Option<ToolSpec> {
        self.tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    pub fn list(&self) -> Vec<ToolSpec> {
        let order = self.order.read().unwrap_or_else(|e| e.into_inner());
        let map = self.tools.read().unwrap_or_else(|e| e.into_inner());
        order.iter().filter_map(|n| map.get(n).cloned()).collect()
    }

    pub fn exists(&self, name: &str) -> bool {
        self.tools
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(name)
    }
}

/// All registered tools for Studio's picker and the model.
pub(crate) fn catalog(state: &AppState) -> Vec<ToolSpec> {
    state
        .try_ext::<ToolRegistry>()
        .map(|r| r.list())
        .unwrap_or_else(builtin_specs)
}

/// Whether `name` is a registered tool agents may be given.
pub(crate) fn exists(state: &AppState, name: &str) -> bool {
    state
        .try_ext::<ToolRegistry>()
        .map(|r| r.exists(name))
        .unwrap_or_else(|| builtin_specs().iter().any(|t| t.name == name))
}

/// Looks up a single registered tool spec.
pub(crate) fn lookup(state: &AppState, name: &str) -> Option<ToolSpec> {
    state
        .try_ext::<ToolRegistry>()
        .and_then(|r| r.get(name))
        .or_else(|| builtin_specs().into_iter().find(|t| t.name == name))
}

fn api_tool(
    name: &'static str,
    description: &'static str,
    severity: ToolSeverity,
    personal_data: bool,
    schema: Value,
) -> ToolSpec {
    ToolSpec {
        name,
        description,
        severity,
        personal_data,
        schema,
        handler: Arc::new(move |inv| Box::pin(run_api_tool(inv, name))),
    }
}

fn builtin_specs() -> Vec<ToolSpec> {
    let id = json!({ "type": "string", "description": "An item's id, as other tools return it." });
    let text = |what: &str| json!({ "type": "string", "description": what, "maxLength": 5000 });
    vec![
        api_tool(
            "search",
            "Search posts, discussions and other content on the site by words in them. Returns matching items with their ids.",
            ToolSeverity::Read,
            false,
            json!({ "type": "object", "properties": { "query": { "type": "string", "maxLength": 200 } }, "required": ["query"], "additionalProperties": false }),
        ),
        api_tool(
            "recent_posts",
            "The latest published posts, newest first.",
            ToolSeverity::Read,
            false,
            json!({ "type": "object", "properties": { "limit": { "type": "integer", "minimum": 1, "maximum": 20 } }, "additionalProperties": false }),
        ),
        api_tool(
            "read_post",
            "One post with its full text.",
            ToolSeverity::Read,
            false,
            json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        ),
        api_tool(
            "read_discussion",
            "One discussion with its opening text.",
            ToolSeverity::Read,
            false,
            json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        ),
        api_tool(
            "read_comments",
            "The comments or replies on an item, oldest first.",
            ToolSeverity::Read,
            false,
            json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        ),
        api_tool(
            "read_profile",
            "A person's or group's public profile.",
            ToolSeverity::Read,
            false,
            json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        ),
        api_tool(
            "react",
            "React to an item, as you: like, love, laugh, wow, sad or angry.",
            ToolSeverity::Low,
            false,
            json!({ "type": "object", "properties": { "id": id, "kind": { "type": "string", "maxLength": 24 } }, "required": ["id", "kind"], "additionalProperties": false }),
        ),
        api_tool(
            "post_to_feed",
            "Post a short text to your own timeline, as you. Use sparingly.",
            ToolSeverity::Medium,
            false,
            json!({ "type": "object", "properties": { "text": text("What to post.") }, "required": ["text"], "additionalProperties": false }),
        ),
        api_tool(
            "comment",
            "Comment on an item, or reply to a comment with `parent_id`, as you.",
            ToolSeverity::Medium,
            false,
            json!({ "type": "object", "properties": { "id": id, "text": text("The comment."), "parent_id": { "type": "string" } }, "required": ["id", "text"], "additionalProperties": false }),
        ),
    ]
    .into_iter()
    .chain(admin_tool_specs(id.clone()))
    .chain(pack_tool_specs(id))
    .collect()
}

fn pack_tool_specs(id: Value) -> Vec<ToolSpec> {
    vec![
        api_tool(
            "pack_catalog",
            "List declarative App Packs (drafts and installed versions) and available starter recipes.",
            ToolSeverity::Read,
            false,
            json!({
                "type": "object",
                "properties": {
                    "pack_key": { "type": "string", "maxLength": 48 },
                    "status": { "type": "string", "enum": ["draft", "installed", "superseded", "discarded"] }
                },
                "additionalProperties": false
            }),
        ),
        api_tool(
            "pack_draft",
            "Stage a declarative App Pack draft bundling zero-DDL custom types and budgeted signals for operator review.",
            ToolSeverity::Medium,
            false,
            json!({
                "type": "object",
                "properties": {
                    "pack_key": { "type": "string", "maxLength": 48 },
                    "label_en": { "type": "string", "maxLength": 80 },
                    "label_ru": { "type": "string", "maxLength": 80 },
                    "description_en": { "type": "string", "maxLength": 400 },
                    "description_ru": { "type": "string", "maxLength": 400 },
                    "manifest": { "type": "object" }
                },
                "required": ["pack_key", "label_en", "label_ru", "manifest"],
                "additionalProperties": false
            }),
        ),
        api_tool(
            "pack_install",
            "Install a reviewed App Pack draft atomically by its exact SHA-256 digest.",
            ToolSeverity::High,
            false,
            json!({
                "type": "object",
                "properties": {
                    "id": id,
                    "digest": { "type": "string", "minLength": 64, "maxLength": 64 }
                },
                "required": ["id", "digest"],
                "additionalProperties": false
            }),
        ),
    ]
}

fn admin_tool_specs(id: Value) -> Vec<ToolSpec> {
    vec![
        api_tool(
            "config_propose",
            "Stage a draft site configuration revision for operator review and approval. Never publishes without operator confirmation.",
            ToolSeverity::High,
            false,
            json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string", "maxLength": 120 },
                    "summary": { "type": "string", "maxLength": 500 },
                    "operations": { "type": "array", "minItems": 1, "maxItems": 32 }
                },
                "required": ["title", "operations"],
                "additionalProperties": false
            }),
        ),
        api_tool(
            "type_catalog",
            "List runtime custom content types (drafts and published versions) registered on the site.",
            ToolSeverity::Read,
            false,
            json!({
                "type": "object",
                "properties": {
                    "type_key": { "type": "string", "maxLength": 40 },
                    "status": { "type": "string", "enum": ["draft", "published", "superseded", "discarded"] }
                },
                "additionalProperties": false
            }),
        ),
        api_tool(
            "type_draft",
            "Create a draft runtime custom content type manifest (zero-DDL schema with typed indexed slots) for operator review.",
            ToolSeverity::Medium,
            false,
            json!({
                "type": "object",
                "properties": {
                    "type_key": { "type": "string", "maxLength": 40 },
                    "label_en": { "type": "string", "maxLength": 80 },
                    "label_ru": { "type": "string", "maxLength": 80 },
                    "plural_en": { "type": "string", "maxLength": 80 },
                    "plural_ru": { "type": "string", "maxLength": 80 },
                    "description_en": { "type": "string", "maxLength": 400 },
                    "description_ru": { "type": "string", "maxLength": 400 },
                    "fields": { "type": "array", "minItems": 1, "maxItems": 32 }
                },
                "required": ["type_key", "label_en", "label_ru", "plural_en", "plural_ru", "fields"],
                "additionalProperties": false
            }),
        ),
        api_tool(
            "type_publish",
            "Publish a reviewed runtime custom content type draft by its exact SHA-256 digest.",
            ToolSeverity::High,
            false,
            json!({
                "type": "object",
                "properties": {
                    "id": id,
                    "digest": { "type": "string", "minLength": 64, "maxLength": 64 }
                },
                "required": ["id", "digest"],
                "additionalProperties": false
            }),
        ),
    ]
}

/// What a built-in API tool call does to the site: a request to the API.
struct Call {
    method: Method,
    path: String,
    body: Option<Value>,
    /// The Studio permission an admin route asks for. Such a call, once
    /// approved, is made as the approver, who must hold it.
    admin: Option<&'static str>,
}

fn string<'a>(input: &'a Value, field: &str, max: usize) -> Result<&'a str, String> {
    input[field]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.chars().count() <= max)
        .ok_or_else(|| format!("`{field}` must be a non-empty string of at most {max} characters"))
}

/// Ids are digits; anything else would reach other paths.
fn id(input: &Value, field: &str) -> Result<String, String> {
    let value = match &input[field] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Err(format!("`{field}` must be an id")),
    };
    if !value.is_empty() && value.len() <= 20 && value.bytes().all(|b| b.is_ascii_digit()) {
        Ok(value)
    } else {
        Err(format!("`{field}` must be an id"))
    }
}

/// Paragraphs of plain text as the rich text the site takes, escaped.
fn paragraphs(text: &str) -> String {
    text.split("\n\n")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|p| {
            let escaped = p
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
                .replace('\n', "<br>");
            format!("<p>{escaped}</p>")
        })
        .collect()
}

/// Checks a built-in call's input against what the tool takes; the model's input
/// is never trusted, and invalid input never reaches the API.
fn plan(name: &str, input: &Value) -> Result<Call, String> {
    if !input.is_object() {
        return Err("the input must be an object".into());
    }
    let get = |path: String| Call {
        method: Method::GET,
        path,
        body: None,
        admin: None,
    };
    Ok(match name {
        "search" => {
            let query = string(input, "query", 200)?;
            let query: String = query
                .bytes()
                .map(|b| {
                    if b.is_ascii_alphanumeric() {
                        (b as char).to_string()
                    } else {
                        format!("%{b:02X}")
                    }
                })
                .collect();
            get(format!("/api/v1/search/content?q={query}&limit=10"))
        }
        "recent_posts" => {
            let limit = input["limit"].as_u64().unwrap_or(10).clamp(1, 20);
            get(format!("/api/v1/posts?limit={limit}"))
        }
        "read_post" => get(format!("/api/v1/posts/{}", id(input, "id")?)),
        "read_discussion" => get(format!("/api/v1/discussions/{}", id(input, "id")?)),
        "read_comments" => get(format!(
            "/api/v1/content/{}/comments?limit=30",
            id(input, "id")?
        )),
        "read_profile" => get(format!("/api/v1/profiles/{}", id(input, "id")?)),
        "post_to_feed" => Call {
            method: Method::POST,
            path: "/api/v1/feed-posts".into(),
            body: Some(json!({ "body_html": paragraphs(string(input, "text", 5000)?) })),
            admin: None,
        },
        "comment" => {
            let parent = match &input["parent_id"] {
                Value::Null => None,
                _ => Some(id(input, "parent_id")?),
            };
            Call {
                method: Method::POST,
                path: format!("/api/v1/content/{}/comments", id(input, "id")?),
                body: Some(json!({ "body": string(input, "text", 5000)?, "parent_id": parent })),
                admin: None,
            }
        }
        "react" => Call {
            method: Method::PUT,
            path: format!("/api/v1/content/{}/reaction", id(input, "id")?),
            body: Some(json!({ "kind": string(input, "kind", 24)? })),
            admin: None,
        },
        "config_propose" | "type_catalog" | "type_draft" | "type_publish" => {
            plan_admin_tool(name, input)?
        }
        "pack_catalog" | "pack_draft" | "pack_install" => plan_pack_tool(name, input)?,
        _ => return Err(format!("there's no tool called {name}")),
    })
}

fn plan_pack_tool(name: &str, input: &Value) -> Result<Call, String> {
    match name {
        "pack_catalog" => {
            let mut params = Vec::new();
            if let Some(key) = input["pack_key"].as_str().filter(|s| !s.trim().is_empty()) {
                if !key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                {
                    return Err("`pack_key` must be snake_case".into());
                }
                params.push(format!("pack_key={key}"));
            }
            if let Some(status) = input["status"].as_str() {
                if !matches!(status, "draft" | "installed" | "superseded" | "discarded") {
                    return Err("`status` must be draft, installed, superseded or discarded".into());
                }
                params.push(format!("status={status}"));
            }
            let path = if params.is_empty() {
                "/api/v1/admin/packs".into()
            } else {
                format!("/api/v1/admin/packs?{}", params.join("&"))
            };
            Ok(Call {
                method: Method::GET,
                path,
                body: None,
                admin: Some(permissions::APPS),
            })
        }
        "pack_draft" => {
            if !input["manifest"].is_object() {
                return Err("`manifest` must be an object".into());
            }
            Ok(Call {
                method: Method::POST,
                path: "/api/v1/admin/packs".into(),
                body: Some(json!({
                    "pack_key": string(input, "pack_key", 48)?,
                    "label_en": string(input, "label_en", 80)?,
                    "label_ru": string(input, "label_ru", 80)?,
                    "description_en": input["description_en"].as_str().unwrap_or(""),
                    "description_ru": input["description_ru"].as_str().unwrap_or(""),
                    "manifest": input["manifest"],
                })),
                admin: Some(permissions::APPS),
            })
        }
        "pack_install" => {
            let pack_id = id(input, "id")?;
            let digest = string(input, "digest", 64)?;
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("`digest` must be a 64-character hex digest".into());
            }
            Ok(Call {
                method: Method::POST,
                path: format!("/api/v1/admin/packs/{pack_id}/install"),
                body: Some(json!({ "digest": digest })),
                admin: Some(permissions::APPS),
            })
        }
        _ => Err(format!("there's no tool called {name}")),
    }
}

fn plan_admin_tool(name: &str, input: &Value) -> Result<Call, String> {
    match name {
        "config_propose" => {
            let title = string(input, "title", 120)?;
            let summary = input["summary"].as_str().unwrap_or("").trim();
            if summary.chars().count() > 500 {
                return Err("`summary` must be at most 500 characters".into());
            }
            let ops = input["operations"]
                .as_array()
                .filter(|a| !a.is_empty() && a.len() <= 32)
                .ok_or_else(|| {
                    "`operations` must be a non-empty array of 1 to 32 operations".to_owned()
                })?;
            Ok(Call {
                method: Method::POST,
                path: "/api/v1/admin/revisions".into(),
                body: Some(json!({ "title": title, "summary": summary, "operations": ops })),
                admin: Some(permissions::CONFIGURATION),
            })
        }
        "type_catalog" => {
            let mut params = Vec::new();
            if let Some(key) = input["type_key"].as_str().filter(|s| !s.trim().is_empty()) {
                if !key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
                {
                    return Err("`type_key` must be snake_case".into());
                }
                params.push(format!("type_key={key}"));
            }
            if let Some(status) = input["status"].as_str() {
                if !matches!(status, "draft" | "published" | "superseded" | "discarded") {
                    return Err("`status` must be draft, published, superseded or discarded".into());
                }
                params.push(format!("status={status}"));
            }
            let path = if params.is_empty() {
                "/api/v1/admin/types".into()
            } else {
                format!("/api/v1/admin/types?{}", params.join("&"))
            };
            Ok(Call {
                method: Method::GET,
                path,
                body: None,
                admin: Some(permissions::STRUCTURE),
            })
        }
        "type_draft" => {
            let fields = input["fields"]
                .as_array()
                .filter(|a| !a.is_empty() && a.len() <= 32)
                .ok_or_else(|| "`fields` must be a non-empty array of 1 to 32 fields".to_owned())?;
            Ok(Call {
                method: Method::POST,
                path: "/api/v1/admin/types".into(),
                body: Some(json!({
                    "type_key": string(input, "type_key", 40)?,
                    "label_en": string(input, "label_en", 80)?,
                    "label_ru": string(input, "label_ru", 80)?,
                    "plural_en": string(input, "plural_en", 80)?,
                    "plural_ru": string(input, "plural_ru", 80)?,
                    "description_en": input["description_en"].as_str().unwrap_or(""),
                    "description_ru": input["description_ru"].as_str().unwrap_or(""),
                    "fields": fields,
                })),
                admin: Some(permissions::STRUCTURE),
            })
        }
        "type_publish" => {
            let manifest_id = id(input, "id")?;
            let digest = string(input, "digest", 64)?;
            if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("`digest` must be a 64-character hex digest".into());
            }
            Ok(Call {
                method: Method::POST,
                path: format!("/api/v1/admin/types/{manifest_id}/publish"),
                body: Some(json!({ "digest": digest })),
                admin: Some(permissions::STRUCTURE),
            })
        }
        _ => Err(format!("there's no tool called {name}")),
    }
}

/// Dry-run rehearses a tool call without executing side effects, returning a
/// human-readable summary for operator approval review.
pub(crate) fn rehearse(name: &str, input: &Value) -> Result<String, String> {
    match plan(name, input) {
        Ok(call) => Ok(format!(
            "Dry-run valid: {} {} ({name})",
            call.method, call.path
        )),
        Err(problem) => Err(problem),
    }
}

/// The Studio permission whoever approves this call must hold themselves, for
/// a built-in tool that uses the admin API.
pub(crate) fn admin_permission(name: &str, input: &Value) -> Option<&'static str> {
    plan(name, input).ok()?.admin
}

async fn run_api_tool(inv: ToolInvocation<'_>, name: &str) -> (String, bool) {
    let call = match plan(name, inv.input) {
        Ok(call) => call,
        Err(problem) => return (format!("Invalid input: {problem}."), true),
    };
    let Some(api) = inv.state.internal_api() else {
        return ("The site isn't ready to take requests yet.".into(), true);
    };
    let mut request = Request::builder()
        .method(call.method)
        .uri(&call.path)
        .header(header::USER_AGENT, "una-agent");
    request = match inv.approver.filter(|_| call.admin.is_some()) {
        Some(approver) => as_approver(request, approver),
        None => request.header(header::AUTHORIZATION, format!("Bearer {}", inv.token)),
    };
    let body = match call.body {
        Some(body) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        }
        None => Body::empty(),
    };
    let Ok(request) = request.body(body) else {
        return ("That request couldn't be made.".into(), true);
    };
    let Ok(response) = api.0.clone().oneshot(request).await;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), MAX_RESPONSE_BYTES)
        .await
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if !status.is_success() {
        let code = body["code"].as_str().unwrap_or("error");
        return (format!("The site refused ({status}, {code})."), true);
    }
    let mut text = if body.is_null() {
        "Done.".to_owned()
    } else {
        body.to_string()
    };
    if text.chars().count() > MAX_RESULT_CHARS {
        text = text.chars().take(MAX_RESULT_CHARS).collect::<String>() + " …(cut)";
    }
    (text, false)
}

/// Makes a request the approver's: their session, which has just confirmed
/// it's them, and the address they decided from, for the audit log.
fn as_approver(request: Builder, approver: &Approver) -> Builder {
    let request = request.extension(MaybeViewer(Some(approver.viewer.clone())));
    match approver.ip.0 {
        Some(ip) => request.extension(ConnectInfo(SocketAddr::new(ip, 0))),
        None => request,
    }
}

/// Runs one call as the agent, or as its `approver` where the tool uses the
/// admin API; returns what to tell the model and whether it failed.
pub(crate) async fn run(
    state: &AppState,
    agent: &Agent,
    name: &str,
    input: Option<&Value>,
    approver: Option<&Approver>,
) -> (String, bool) {
    if !agent.tools.iter().any(|t| t == name) {
        return (format!("You don't have the `{name}` tool."), true);
    }
    let Some(input) = input else {
        return (
            "The arguments weren't valid JSON. Send them again as one JSON object.".into(),
            true,
        );
    };
    let Some(spec) = lookup(state, name) else {
        return (
            format!("Invalid input: there's no tool called {name}."),
            true,
        );
    };
    (spec.handler)(ToolInvocation {
        state,
        token: &agent.token,
        input,
        approver,
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_checked_before_anything_runs() {
        assert!(plan("read_post", &json!({ "id": "../admin" })).is_err());
        assert!(plan("read_post", &json!({ "id": 42 })).is_ok());
        assert!(plan("comment", &json!({ "id": "1" })).is_err());
        assert!(plan("nope", &json!({})).is_err());
        let search = plan("search", &json!({ "query": "a&b=c" })).unwrap();
        assert_eq!(search.path, "/api/v1/search/content?q=a%26b%3Dc&limit=10");
        let post = plan("post_to_feed", &json!({ "text": "<b>hi</b>" })).unwrap();
        assert_eq!(
            post.body.unwrap()["body_html"],
            "<p>&lt;b&gt;hi&lt;/b&gt;</p>"
        );
        assert!(
            rehearse(
                "config_propose",
                &json!({
                    "title": "Enable invite-only",
                    "operations": [{"kind": "set_setting", "group": "feature_switches", "value_json": "{}"}]
                })
            )
            .is_ok()
        );
    }

    #[test]
    fn calls_to_the_admin_api_name_the_permission_they_need() {
        let digest = "a".repeat(64);
        for (name, input, permission) in [
            (
                "config_propose",
                json!({ "title": "T", "operations": [{}] }),
                Some(permissions::CONFIGURATION),
            ),
            (
                "type_publish",
                json!({ "id": "1", "digest": digest }),
                Some(permissions::STRUCTURE),
            ),
            (
                "pack_install",
                json!({ "id": "1", "digest": digest }),
                Some(permissions::APPS),
            ),
            ("type_catalog", json!({}), Some(permissions::STRUCTURE)),
            ("pack_catalog", json!({}), Some(permissions::APPS)),
            ("post_to_feed", json!({ "text": "hi" }), None),
            ("react", json!({ "id": "1", "kind": "like" }), None),
        ] {
            let call = plan(name, &input).unwrap();
            assert_eq!(call.admin, permission, "{name}");
            assert_eq!(
                call.path.starts_with("/api/v1/admin/"),
                call.admin.is_some(),
                "{name}"
            );
        }
    }

    #[test]
    fn tool_severities_are_strictly_ordered() {
        assert!(ToolSeverity::Read < ToolSeverity::Low);
        assert!(ToolSeverity::Low < ToolSeverity::Medium);
        assert!(ToolSeverity::Medium < ToolSeverity::High);
        assert!(ToolSeverity::High < ToolSeverity::Critical);
        assert!(ToolSeverity::High.is_high_risk());
        assert!(!ToolSeverity::Medium.is_high_risk());
    }
}
