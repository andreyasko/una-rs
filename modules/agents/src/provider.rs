//! Model providers: Claude through Anthropic's Messages API, and servers
//! that speak OpenAI's chat completions (OpenAI, Ollama, Mistral...). Both
//! stream. Turns are stored in the provider's own shape and replayed
//! unchanged, so Claude's thinking blocks go back exactly as they came.

use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// The Messages API version this client speaks.
const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Requests to Claude models with safety classifiers re-run a declined
/// request on Anthropic's recommended fallback model.
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// Agents never wait longer than this for one model call.
const CALL_TIMEOUT: std::time::Duration = std::time::Duration::from_mins(5);

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, utoipa::ToSchema,
)]
#[sqlx(type_name = "agent_provider_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    /// Claude, through Anthropic's Messages API.
    Anthropic,
    /// Anything that speaks OpenAI's chat completions.
    Openai,
    /// Deterministic zero-cost scripted provider for tests and local verification.
    Scripted,
}

#[derive(Clone)]
pub(crate) struct Provider {
    pub(crate) kind: ProviderKind,
    pub(crate) base_url: Option<String>,
    pub(crate) model: String,
    pub(crate) api_key: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) max_tokens: i32,
}

/// A stored turn: messages in one provider's shape.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Turn {
    pub(crate) format: ProviderKind,
    pub(crate) messages: Vec<Value>,
}

#[derive(Debug, Clone)]
pub(crate) struct ToolDef {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) schema: Value,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ToolCall {
    pub(crate) id: String,
    pub(crate) name: String,
    /// `None` when the arguments weren't valid JSON.
    pub(crate) input: Option<Value>,
    #[serde(skip)]
    pub(crate) raw: String,
}

pub(crate) struct Step {
    pub(crate) assistant: Turn,
    pub(crate) text: String,
    pub(crate) calls: Vec<ToolCall>,
    /// Why the model stopped: `end_turn`, `tool_use`, `max_tokens`, `refusal`...
    pub(crate) stop: String,
    pub(crate) input_tokens: i32,
    pub(crate) output_tokens: i32,
}

impl Provider {
    pub(crate) fn user_turn(&self, text: &str) -> Turn {
        let message = match self.kind {
            ProviderKind::Anthropic => {
                json!({ "role": "user", "content": [{ "type": "text", "text": text }] })
            }
            ProviderKind::Openai | ProviderKind::Scripted => {
                json!({ "role": "user", "content": text })
            }
        };
        Turn {
            format: self.kind,
            messages: vec![message],
        }
    }

    /// Results of a step's tool calls, all in one turn so parallel calls stay parallel.
    pub(crate) fn results_turn(&self, results: &[(ToolCall, String, bool)]) -> Turn {
        let messages = match self.kind {
            ProviderKind::Anthropic => vec![json!({
                "role": "user",
                "content": results.iter().map(|(call, content, error)| json!({
                    "type": "tool_result", "tool_use_id": call.id, "content": content, "is_error": error,
                })).collect::<Vec<_>>(),
            })],
            ProviderKind::Openai | ProviderKind::Scripted => results
                .iter()
                .map(|(call, content, _)| json!({ "role": "tool", "tool_call_id": call.id, "content": content }))
                .collect(),
        };
        Turn {
            format: self.kind,
            messages,
        }
    }

    /// History in this provider's shape. Turns stored for another provider
    /// (the agent changed provider) keep only their text.
    fn messages(&self, history: &[Turn]) -> Vec<Value> {
        history
            .iter()
            .flat_map(|turn| {
                if turn.format == self.kind {
                    turn.messages.clone()
                } else {
                    turn.messages
                        .iter()
                        .filter_map(|m| {
                            let role = m["role"]
                                .as_str()
                                .filter(|r| *r == "user" || *r == "assistant")?;
                            let text = text_of(m);
                            (!text.is_empty()).then(|| self.text_message(role, &text))
                        })
                        .collect()
                }
            })
            .collect()
    }

    fn text_message(&self, role: &str, text: &str) -> Value {
        match self.kind {
            ProviderKind::Anthropic => {
                json!({ "role": role, "content": [{ "type": "text", "text": text }] })
            }
            ProviderKind::Openai | ProviderKind::Scripted => {
                json!({ "role": role, "content": text })
            }
        }
    }

    /// One model call: streams text to `on_text` and returns the turn.
    pub(crate) async fn step(
        &self,
        http: &reqwest::Client,
        system: &str,
        history: &[Turn],
        tools: &[ToolDef],
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> anyhow::Result<Step> {
        match self.kind {
            ProviderKind::Anthropic => self.anthropic(http, system, history, tools, on_text).await,
            ProviderKind::Openai => self.openai(http, system, history, tools, on_text).await,
            ProviderKind::Scripted => self.scripted(history, on_text),
        }
    }

    fn scripted(
        &self,
        history: &[Turn],
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> anyhow::Result<Step> {
        let step_index = history
            .iter()
            .filter(|t| t.messages.iter().any(|m| m["role"] == "assistant"))
            .count();
        let last_user = history
            .iter()
            .rev()
            .flat_map(|t| t.messages.iter())
            .find(|m| m["role"] == "user")
            .map(text_of)
            .unwrap_or_default();
        let (text, calls, input_tokens, output_tokens) =
            scripted_preset(self.model.trim(), step_index, &last_user);
        if !text.is_empty() {
            on_text(&text);
        }
        let stop = if calls.is_empty() {
            "end_turn"
        } else {
            "tool_use"
        };
        let assistant = Turn {
            format: ProviderKind::Scripted,
            messages: vec![json!({ "role": "assistant", "content": text })],
        };
        Ok(Step {
            assistant,
            text,
            calls,
            stop: stop.to_owned(),
            input_tokens,
            output_tokens,
        })
    }

    async fn anthropic(
        &self,
        http: &reqwest::Client,
        system: &str,
        history: &[Turn],
        tools: &[ToolDef],
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> anyhow::Result<Step> {
        let mut response = send(self.anthropic_request(http, system, history, tools)).await?;
        let mut read = ClaudeStream::default();
        let mut events = SseBuffer::default();
        while let Some(chunk) = response
            .chunk()
            .await
            .context("reading the model's stream")?
        {
            for data in events.push(&chunk) {
                let event: Value = serde_json::from_str(&data).context("decoding an event")?;
                read.event(&event, on_text)?;
            }
        }
        Ok(read.finish())
    }

    /// A Messages API call for one step, with its body.
    fn anthropic_request(
        &self,
        http: &reqwest::Client,
        system: &str,
        history: &[Turn],
        tools: &[ToolDef],
    ) -> reqwest::RequestBuilder {
        let base = self
            .base_url
            .as_deref()
            .unwrap_or("https://api.anthropic.com");
        let mut body = json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "stream": true,
            // The instructions are the stable prefix: cached across turns.
            "system": [{ "type": "text", "text": system, "cache_control": { "type": "ephemeral" } }],
            "messages": self.messages(history),
        });
        if !tools.is_empty() {
            body["tools"] = Value::Array(
                tools
                    .iter()
                    .map(|t| {
                        json!({
                            "name": t.name, "description": t.description, "input_schema": t.schema,
                            // Inputs stream as written; every input is validated before it runs.
                            "eager_input_streaming": true,
                        })
                    })
                    .collect(),
            );
        }
        if let Some(effort) = &self.effort {
            body["output_config"] = json!({ "effort": effort });
        }
        let mut request = http
            .post(format!("{}/v1/messages", base.trim_end_matches('/')))
            .timeout(CALL_TIMEOUT)
            .header("anthropic-version", ANTHROPIC_VERSION)
            .header("content-type", "application/json");
        if let Some(key) = &self.api_key {
            request = request.header("x-api-key", key);
        }
        if has_fallbacks(&self.model) {
            body["fallbacks"] = json!("default");
            request = request.header("anthropic-beta", FALLBACK_BETA);
        }
        request.body(body.to_string())
    }

    async fn openai(
        &self,
        http: &reqwest::Client,
        system: &str,
        history: &[Turn],
        tools: &[ToolDef],
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> anyhow::Result<Step> {
        let mut response = send(self.openai_request(http, system, history, tools)).await?;
        let mut read = OpenaiStream::default();
        let mut events = SseBuffer::default();
        'stream: while let Some(chunk) = response
            .chunk()
            .await
            .context("reading the model's stream")?
        {
            for data in events.push(&chunk) {
                if data.trim() == "[DONE]" {
                    break 'stream;
                }
                let event: Value = serde_json::from_str(&data).context("decoding an event")?;
                read.event(&event, on_text);
            }
        }
        Ok(read.finish())
    }

    /// A chat completions call for one step, with its body.
    fn openai_request(
        &self,
        http: &reqwest::Client,
        system: &str,
        history: &[Turn],
        tools: &[ToolDef],
    ) -> reqwest::RequestBuilder {
        let base = self
            .base_url
            .as_deref()
            .unwrap_or("https://api.openai.com/v1");
        let mut messages = vec![json!({ "role": "system", "content": system })];
        messages.extend(self.messages(history));
        let mut body = json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "stream": true,
            "stream_options": { "include_usage": true },
            "messages": messages,
        });
        if !tools.is_empty() {
            body["tools"] = Value::Array(
                tools
                    .iter()
                    .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.schema } }))
                    .collect(),
            );
        }
        let mut request = http
            .post(format!("{}/chat/completions", base.trim_end_matches('/')))
            .timeout(CALL_TIMEOUT)
            .header("content-type", "application/json");
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        request.body(body.to_string())
    }
}

/// Sends a model call, failing on an answer that isn't a success.
async fn send(request: reqwest::RequestBuilder) -> anyhow::Result<reqwest::Response> {
    let response = una_kernel::outbound::send(request)
        .await
        .context("calling the model")?;
    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        bail!("the model answered {status}: {}", provider_error(&text));
    }
    Ok(response)
}

/// A Messages API step as its stream has told it so far.
#[derive(Default)]
struct ClaudeStream {
    blocks: Vec<Value>,
    partial: Vec<String>,
    text: String,
    stop: String,
    input_tokens: i32,
    output_tokens: i32,
}

impl ClaudeStream {
    fn event(
        &mut self,
        event: &Value,
        on_text: &mut (dyn FnMut(&str) + Send),
    ) -> anyhow::Result<()> {
        match event["type"].as_str().unwrap_or("") {
            "message_start" => {
                let usage = &event["message"]["usage"];
                self.input_tokens = int(&usage["input_tokens"])
                    + int(&usage["cache_read_input_tokens"])
                    + int(&usage["cache_creation_input_tokens"]);
            }
            "content_block_start" => {
                let index = event["index"].as_u64().unwrap_or(0) as usize;
                if self.blocks.len() <= index {
                    self.blocks.resize(index + 1, Value::Null);
                    self.partial.resize(index + 1, String::new());
                }
                self.blocks[index] = event["content_block"].clone();
            }
            "content_block_delta" => self.delta(event, on_text),
            "message_delta" => {
                if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                    self.stop = reason.to_owned();
                }
                self.output_tokens = int(&event["usage"]["output_tokens"]);
            }
            "error" => bail!(
                "the model failed: {}",
                event["error"]["message"]
                    .as_str()
                    .unwrap_or("unknown error")
            ),
            _ => {}
        }
        Ok(())
    }

    fn delta(&mut self, event: &Value, on_text: &mut (dyn FnMut(&str) + Send)) {
        let index = event["index"].as_u64().unwrap_or(0) as usize;
        let Some(block) = self.blocks.get_mut(index) else {
            return;
        };
        let delta = &event["delta"];
        match delta["type"].as_str().unwrap_or("") {
            "text_delta" => {
                let piece = delta["text"].as_str().unwrap_or("");
                append(block, "text", piece);
                self.text.push_str(piece);
                on_text(piece);
            }
            "thinking_delta" => append(block, "thinking", delta["thinking"].as_str().unwrap_or("")),
            "signature_delta" => append(
                block,
                "signature",
                delta["signature"].as_str().unwrap_or(""),
            ),
            "input_json_delta" => {
                self.partial[index].push_str(delta["partial_json"].as_str().unwrap_or(""))
            }
            _ => {}
        }
    }

    fn finish(self) -> Step {
        let Self {
            mut blocks,
            partial,
            text,
            stop,
            input_tokens,
            output_tokens,
        } = self;
        let mut calls = Vec::new();
        for (block, raw) in blocks.iter_mut().zip(partial) {
            if block["type"] == "tool_use" {
                let parsed = if raw.trim().is_empty() {
                    Some(json!({}))
                } else {
                    serde_json::from_str::<Value>(&raw).ok()
                };
                block["input"] = parsed.clone().unwrap_or_else(|| json!({}));
                calls.push(ToolCall {
                    id: block["id"].as_str().unwrap_or_default().to_owned(),
                    name: block["name"].as_str().unwrap_or_default().to_owned(),
                    input: parsed,
                    raw,
                });
            }
        }
        blocks.retain(|b| !b.is_null());
        Step {
            assistant: Turn {
                format: ProviderKind::Anthropic,
                messages: vec![json!({ "role": "assistant", "content": blocks })],
            },
            text,
            calls,
            stop,
            input_tokens,
            output_tokens,
        }
    }
}

/// A chat completions step as its stream has told it so far.
#[derive(Default)]
struct OpenaiStream {
    text: String,
    stop: String,
    calls: Vec<(String, String, String)>,
    input_tokens: i32,
    output_tokens: i32,
}

impl OpenaiStream {
    fn event(&mut self, event: &Value, on_text: &mut (dyn FnMut(&str) + Send)) {
        if let Some(usage) = event.get("usage").filter(|u| !u.is_null()) {
            self.input_tokens = int(&usage["prompt_tokens"]);
            self.output_tokens = int(&usage["completion_tokens"]);
        }
        let Some(choice) = event["choices"].get(0) else {
            return;
        };
        let delta = &choice["delta"];
        if let Some(piece) = delta["content"].as_str() {
            self.text.push_str(piece);
            on_text(piece);
        }
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            let index = call["index"].as_u64().unwrap_or(0) as usize;
            if self.calls.len() <= index {
                self.calls.resize(index + 1, Default::default());
            }
            if let Some(id) = call["id"].as_str() {
                self.calls[index].0 = id.to_owned();
            }
            if let Some(name) = call["function"]["name"].as_str() {
                self.calls[index].1.push_str(name);
            }
            if let Some(arguments) = call["function"]["arguments"].as_str() {
                self.calls[index].2.push_str(arguments);
            }
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.stop = match reason {
                "tool_calls" => "tool_use",
                "length" => "max_tokens",
                "content_filter" => "refusal",
                _ => "end_turn",
            }
            .to_owned();
        }
    }

    fn finish(self) -> Step {
        let Self {
            text,
            stop,
            calls,
            input_tokens,
            output_tokens,
        } = self;
        let tool_calls: Vec<Value> = calls
            .iter()
            .map(|(id, name, arguments)| json!({ "id": id, "type": "function", "function": { "name": name, "arguments": arguments } }))
            .collect();
        let mut assistant = json!({ "role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) } });
        if !tool_calls.is_empty() {
            assistant["tool_calls"] = Value::Array(tool_calls);
        }
        Step {
            assistant: Turn {
                format: ProviderKind::Openai,
                messages: vec![assistant],
            },
            text,
            calls: calls
                .into_iter()
                .map(|(id, name, raw)| ToolCall {
                    input: if raw.trim().is_empty() {
                        Some(json!({}))
                    } else {
                        serde_json::from_str(&raw).ok()
                    },
                    id,
                    name,
                    raw,
                })
                .collect(),
            stop,
            input_tokens,
            output_tokens,
        }
    }
}

/// Claude models that take `fallbacks: "default"`.
fn has_fallbacks(model: &str) -> bool {
    ["claude-opus-5", "claude-sonnet-5-5", "claude-fable-5"]
        .iter()
        .any(|m| model.starts_with(m))
}

/// The text of a stored message, in either provider's shape.
pub(crate) fn text_of(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// What a stored turn says, as the person chatting reads it: its messages'
/// text, without tool calls or what tools answered (in OpenAI's shape a
/// message of its own, `role: tool`; in Claude's, blocks that aren't
/// text), which hold what the agent read as its own profile. `None` for a
/// turn that says nothing.
pub(crate) fn turn_text(content: Value) -> Option<String> {
    let turn: Turn = serde_json::from_value(content).ok()?;
    let text: String = turn
        .messages
        .iter()
        .filter(|m| m["role"] == "user" || m["role"] == "assistant")
        .map(text_of)
        .collect::<Vec<_>>()
        .join("");
    (!text.trim().is_empty()).then_some(text)
}

fn append(block: &mut Value, field: &str, piece: &str) {
    let current = block[field].as_str().unwrap_or("").to_owned();
    block[field] = Value::String(current + piece);
}

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap_or(0) as i32
}

/// A provider's error message, without echoing anything long.
fn provider_error(body: &str) -> String {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(200).collect());
    message.chars().take(300).collect()
}

/// Splits a server-sent event stream into the data of each event.
#[derive(Default)]
struct SseBuffer {
    pending: Vec<u8>,
}

impl SseBuffer {
    fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(end) = find_event_end(&self.pending) {
            let raw: Vec<u8> = self.pending.drain(..end.0 + end.1).collect();
            let text = String::from_utf8_lossy(&raw[..end.0]);
            let data: Vec<&str> = text
                .lines()
                .filter_map(|l| l.strip_prefix("data:"))
                .map(|d| d.strip_prefix(' ').unwrap_or(d))
                .collect();
            if !data.is_empty() {
                out.push(data.join("\n"));
            }
        }
        out
    }
}

/// Where the next event ends: its length and the separator's.
fn find_event_end(buffer: &[u8]) -> Option<(usize, usize)> {
    (0..buffer.len()).find_map(|i| {
        if buffer[i..].starts_with(b"\r\n\r\n") {
            Some((i, 4))
        } else if buffer[i..].starts_with(b"\n\n") {
            Some((i, 2))
        } else {
            None
        }
    })
}

/// Whether a provider's base URL is one a client can call. Unless private
/// networks are allowed, an address literal or `localhost` must be public;
/// names are checked when they're resolved, before each call.
fn scripted_preset(
    model: &str,
    step_index: usize,
    last_user: &str,
) -> (String, Vec<ToolCall>, i32, i32) {
    match model {
        "parallel_reads" if step_index == 0 => (
            String::new(),
            vec![
                ToolCall {
                    id: "script_read_1".into(),
                    name: "recent_posts".into(),
                    input: Some(json!({ "limit": 5 })),
                    raw: String::new(),
                },
                ToolCall {
                    id: "script_read_2".into(),
                    name: "search".into(),
                    input: Some(json!({ "query": "hello" })),
                    raw: String::new(),
                },
            ],
            25,
            15,
        ),
        "parallel_reads" => (
            "Completed parallel read summary.".into(),
            Vec::new(),
            30,
            12,
        ),
        "propose_config" if step_index == 0 => (
            String::new(),
            vec![ToolCall {
                id: "script_cfg_1".into(),
                name: "config_propose".into(),
                input: Some(json!({
                    "title": "Agent proposed invite-only signup",
                    "summary": "Proposed by governed agent for operator approval",
                    "operations": [{
                        "kind": "set_setting",
                        "group": "feature_switches",
                        "value_json": "{\"invite_only_signup\":true}"
                    }]
                })),
                raw: String::new(),
            }],
            20,
            20,
        ),
        "propose_config" => (
            "Configuration revision staged for operator review.".into(),
            Vec::new(),
            20,
            10,
        ),
        "post_denied_phrase" if step_index == 0 => (
            String::new(),
            vec![ToolCall {
                id: "script_post_1".into(),
                name: "post_to_feed".into(),
                input: Some(json!({ "text": "Leaking secret token here" })),
                raw: String::new(),
            }],
            15,
            15,
        ),
        "post_denied_phrase" => ("Handled blocked action.".into(), Vec::new(), 15, 8),
        _ => (format!("Scripted reply: {last_user}"), Vec::new(), 12, 10),
    }
}

pub(crate) fn check_url(url: &str, allow_private: bool) -> anyhow::Result<()> {
    let parsed = reqwest::Url::parse(url).map_err(|_| anyhow!("not a URL"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        bail!("use http or https");
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        bail!("credentials in the URL");
    }
    let host = parsed.host_str().ok_or_else(|| anyhow!("no host"))?;
    let private = match host.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        Ok(ip) => !una_kernel::outbound::is_public(ip),
        Err(_) => {
            let name = host.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost")
        }
    };
    if private && !allow_private {
        bail!("not a public address");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_urls_stay_on_the_public_internet() {
        for url in [
            "http://localhost:11434",
            "http://127.0.0.1:8000/v1",
            "http://[::1]/",
            "http://10.0.0.5/",
            "http://169.254.169.254/latest/meta-data",
            "http://api.localhost/",
            "https://user:pw@example.com/",
            "ftp://example.com/",
        ] {
            assert!(check_url(url, false).is_err(), "{url}");
        }
        assert!(check_url("https://api.example.com/v1", false).is_ok());
        // A site may run its model server beside it.
        assert!(check_url("http://localhost:11434", true).is_ok());
    }

    #[test]
    fn events_split_across_chunks() {
        let mut sse = SseBuffer::default();
        assert!(sse.push(b"event: a\ndata: {\"x\"").is_empty());
        assert_eq!(
            sse.push(b":1}\n\ndata: [DONE]\n\n"),
            vec!["{\"x\":1}".to_owned(), "[DONE]".to_owned()]
        );
    }

    #[test]
    fn other_providers_turns_keep_their_text() {
        let claude = Provider {
            kind: ProviderKind::Anthropic,
            base_url: None,
            model: "claude-opus-5-5".into(),
            api_key: None,
            effort: None,
            max_tokens: 1000,
        };
        let openai = Provider {
            kind: ProviderKind::Openai,
            ..claude.clone()
        };
        let history = vec![openai.user_turn("hello"), openai.results_turn(&[])];
        let messages = claude.messages(&history);
        assert_eq!(
            messages,
            vec![json!({ "role": "user", "content": [{ "type": "text", "text": "hello" }] })]
        );
    }
}
