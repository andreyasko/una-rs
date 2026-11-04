//! What agents can do: read and search the site and post, comment and react
//! as their own profile. Every tool is a request to the site's own API made
//! in-process with the agent's session, so an agent can do exactly what its
//! profile may, its quotas apply, and nothing reaches the database directly.

use axum::body::Body;
use axum::http::{Method, Request, header};
use serde_json::{Value, json};
use tower::ServiceExt;
use una_kernel::AppState;

use crate::provider::ToolDef;

/// What a tool sends back to the model, at most.
const MAX_RESULT_CHARS: usize = 12_000;
/// Responses larger than this are refused rather than read.
const MAX_RESPONSE_BYTES: usize = 1 << 20;

/// Every tool, for Studio's picker and the model.
pub(crate) fn catalog() -> Vec<ToolDef> {
    let id = json!({ "type": "string", "description": "An item's id, as other tools return it." });
    let text = |what: &str| json!({ "type": "string", "description": what, "maxLength": 5000 });
    vec![
        ToolDef {
            name: "search",
            description: "Search posts, discussions and other content on the site by words in them. Returns matching items with their ids.",
            schema: json!({ "type": "object", "properties": { "query": { "type": "string", "maxLength": 200 } }, "required": ["query"], "additionalProperties": false }),
        },
        ToolDef {
            name: "recent_posts",
            description: "The latest published posts, newest first.",
            schema: json!({ "type": "object", "properties": { "limit": { "type": "integer", "minimum": 1, "maximum": 20 } }, "additionalProperties": false }),
        },
        ToolDef {
            name: "read_post",
            description: "One post with its full text.",
            schema: json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        },
        ToolDef {
            name: "read_discussion",
            description: "One discussion with its opening text.",
            schema: json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        },
        ToolDef {
            name: "read_comments",
            description: "The comments or replies on an item, oldest first.",
            schema: json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        },
        ToolDef {
            name: "read_profile",
            description: "A person's or group's public profile.",
            schema: json!({ "type": "object", "properties": { "id": id }, "required": ["id"], "additionalProperties": false }),
        },
        ToolDef {
            name: "post_to_feed",
            description: "Post a short text to your own timeline, as you. Use sparingly.",
            schema: json!({ "type": "object", "properties": { "text": text("What to post.") }, "required": ["text"], "additionalProperties": false }),
        },
        ToolDef {
            name: "comment",
            description: "Comment on an item, or reply to a comment with `parent_id`, as you.",
            schema: json!({ "type": "object", "properties": { "id": id, "text": text("The comment."), "parent_id": { "type": "string" } }, "required": ["id", "text"], "additionalProperties": false }),
        },
        ToolDef {
            name: "react",
            description: "React to an item, as you: like, love, laugh, wow, sad or angry.",
            schema: json!({ "type": "object", "properties": { "id": id, "kind": { "type": "string", "maxLength": 24 } }, "required": ["id", "kind"], "additionalProperties": false }),
        },
    ]
}

/// Whether `name` is a tool agents may be given.
pub(crate) fn exists(name: &str) -> bool {
    catalog().iter().any(|t| t.name == name)
}

/// What a tool call does to the site: a request to the API.
struct Call {
    method: Method,
    path: String,
    body: Option<Value>,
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

/// Checks a call's input against what the tool takes; the model's input
/// is never trusted, and invalid input never reaches the API.
fn plan(name: &str, input: &Value) -> Result<Call, String> {
    if !input.is_object() {
        return Err("the input must be an object".into());
    }
    let get = |path: String| Call {
        method: Method::GET,
        path,
        body: None,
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
            }
        }
        "react" => Call {
            method: Method::PUT,
            path: format!("/api/v1/content/{}/reaction", id(input, "id")?),
            body: Some(json!({ "kind": string(input, "kind", 24)? })),
        },
        _ => return Err(format!("there's no tool called {name}")),
    })
}

/// Runs one call as the agent; returns what to tell the model and whether it failed.
pub(crate) async fn run(
    state: &AppState,
    token: &str,
    allowed: &[String],
    name: &str,
    input: Option<&Value>,
) -> (String, bool) {
    if !allowed.iter().any(|t| t == name) {
        return (format!("You don't have the `{name}` tool."), true);
    }
    let Some(input) = input else {
        return (
            "The arguments weren't valid JSON. Send them again as one JSON object.".into(),
            true,
        );
    };
    let call = match plan(name, input) {
        Ok(call) => call,
        Err(problem) => return (format!("Invalid input: {problem}."), true),
    };
    let Some(api) = state.internal_api() else {
        return ("The site isn't ready to take requests yet.".into(), true);
    };
    let mut request = Request::builder()
        .method(call.method)
        .uri(&call.path)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::USER_AGENT, "una-agent");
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
        // Problems carry a stable code; the model can act on it.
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
    }
}
