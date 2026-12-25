//! Governance safety floor for agents:
//! - Compiled policy rules (`enforced` Rust guards vs `advisory` prompt notes)
//! - Pre-reserved daily token budgets & high-severity action ceilings
//! - Digest-bound tool approval queue with dry-run rehearsal
//! - Global Emergency Stop halting active/queued runs and pending approvals

use std::collections::BTreeMap;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use una_core::{Error, FieldError, Id, Result};
use una_kernel::AppState;
use utoipa::ToSchema;

use crate::AgentsSettings;
use crate::tools::ToolSeverity;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "agent_rule_mode", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum AgentRuleMode {
    Enforced,
    Advisory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "agent_approval_status", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum AgentApprovalStatus {
    Pending,
    /// Approved, and its tool is running: nobody can decide it again.
    Running,
    Approved,
    Rejected,
    Cancelled,
}

/// An enforced rule compiled into a real Rust policy check (never prompt text).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompiledRule {
    DenyTool(String),
    MaxSeverity(ToolSeverity),
    DenyPattern(String),
    RequireApprovalTool(String),
}

/// Validates and compiles a rule declaration. Enforced rules MUST compile into
/// one of the supported Rust guards or fail with `422 invalid_input`.
pub fn compile_rule(
    mode: AgentRuleMode,
    kind: &str,
    config: &Value,
    guidance: &str,
) -> std::result::Result<Option<CompiledRule>, Vec<FieldError>> {
    match mode {
        AgentRuleMode::Advisory => {
            if kind != "advisory" {
                return Err(vec![FieldError::new(
                    "kind",
                    "invalid_rule_kind",
                    "Advisory rules must use kind `advisory`.",
                )]);
            }
            let text = guidance.trim();
            if text.is_empty() || text.chars().count() > 1000 {
                return Err(vec![FieldError::new(
                    "guidance",
                    "invalid_length",
                    "Advisory guidance must be 1 to 1000 characters.",
                )]);
            }
            Ok(None)
        }
        AgentRuleMode::Enforced => match kind {
            "deny_tool" => {
                let tool = config["tool"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 80)
                    .ok_or_else(|| {
                        vec![FieldError::new(
                            "config_json",
                            "invalid_rule_config",
                            "deny_tool requires a non-empty `tool` string.",
                        )]
                    })?;
                Ok(Some(CompiledRule::DenyTool(tool.to_owned())))
            }
            "require_approval_tool" => {
                let tool = config["tool"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 80)
                    .ok_or_else(|| {
                        vec![FieldError::new(
                            "config_json",
                            "invalid_rule_config",
                            "require_approval_tool requires a non-empty `tool` string.",
                        )]
                    })?;
                Ok(Some(CompiledRule::RequireApprovalTool(tool.to_owned())))
            }
            "max_severity" => {
                let max = config["max"]
                    .as_str()
                    .and_then(ToolSeverity::parse)
                    .ok_or_else(|| {
                        vec![FieldError::new(
                            "config_json",
                            "invalid_rule_config",
                            "max_severity requires `max` in read, low, medium, high, critical.",
                        )]
                    })?;
                Ok(Some(CompiledRule::MaxSeverity(max)))
            }
            "deny_pattern" => {
                let pat = config["substring"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.chars().count() <= 120)
                    .ok_or_else(|| {
                        vec![FieldError::new(
                            "config_json",
                            "invalid_rule_config",
                            "deny_pattern requires a non-empty `substring` string.",
                        )]
                    })?;
                Ok(Some(CompiledRule::DenyPattern(pat.to_lowercase())))
            }
            _ => Err(vec![FieldError::new(
                "kind",
                "invalid_rule_kind",
                "Enforced rules must compile to deny_tool, max_severity, deny_pattern, or require_approval_tool.",
            )]),
        },
    }
}

/// Active enforced and advisory rules loaded at the start of an agent run.
#[derive(Debug, Clone, Default)]
pub(crate) struct PolicySnapshot {
    pub(crate) enforced: Vec<(String, CompiledRule)>,
    pub(crate) advisory: Vec<String>,
}

pub(crate) async fn load_policies(state: &AppState) -> Result<PolicySnapshot> {
    let rows = sqlx::query!(
        r#"SELECT name, mode AS "mode: AgentRuleMode", kind, config, guidance
           FROM agent_rules
           WHERE enabled
           ORDER BY id"#
    )
    .fetch_all(state.db().ro())
    .await?;
    let mut snapshot = PolicySnapshot::default();
    for row in rows {
        match row.mode {
            AgentRuleMode::Advisory => {
                let g = row.guidance.trim();
                if !g.is_empty() {
                    snapshot.advisory.push(format!("{}: {g}", row.name));
                }
            }
            AgentRuleMode::Enforced => {
                if let Ok(Some(compiled)) =
                    compile_rule(row.mode, &row.kind, &row.config, &row.guidance)
                {
                    snapshot.enforced.push((row.name, compiled));
                }
            }
        }
    }
    Ok(snapshot)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GateDecision {
    Allow,
    Deny(String),
    RequireApproval(String),
}

/// Evaluates compiled enforced rules and fixed tool severity against a tool call.
pub(crate) fn evaluate_tool_call(
    policy: &PolicySnapshot,
    settings: &AgentsSettings,
    tool_name: &str,
    severity: ToolSeverity,
    input: Option<&Value>,
) -> GateDecision {
    let mut needs_approval: Option<String> = None;
    let raw_lower = input.map(|v| v.to_string().to_lowercase());
    for (rule_name, rule) in &policy.enforced {
        match rule {
            CompiledRule::DenyTool(blocked) if blocked == tool_name => {
                return GateDecision::Deny(format!(
                    "Blocked by enforced rule `{rule_name}` (tool `{tool_name}` is denied)."
                ));
            }
            CompiledRule::MaxSeverity(max) if severity > *max => {
                return GateDecision::Deny(format!(
                    "Blocked by enforced rule `{rule_name}` (severity `{}` exceeds max `{}`).",
                    severity.as_str(),
                    max.as_str()
                ));
            }
            CompiledRule::DenyPattern(sub)
                if severity > ToolSeverity::Read
                    && raw_lower
                        .as_deref()
                        .is_some_and(|s| s.contains(sub.as_str())) =>
            {
                return GateDecision::Deny(format!(
                    "Blocked by enforced rule `{rule_name}` (disallowed content pattern)."
                ));
            }
            CompiledRule::RequireApprovalTool(target) if target == tool_name => {
                needs_approval = Some(format!("Approval required by enforced rule `{rule_name}`."));
            }
            _ => {}
        }
    }
    if needs_approval.is_none() && settings.require_approval_for_high && severity.is_high_risk() {
        needs_approval = Some(format!(
            "Approval required for `{}` severity tool `{tool_name}`.",
            severity.as_str()
        ));
    }
    match needs_approval {
        Some(reason) => GateDecision::RequireApproval(reason),
        None => GateDecision::Allow,
    }
}

/// Returns `503 agent_stopped` if the Global Emergency Stop is active.
pub(crate) fn ensure_not_stopped(state: &AppState) -> Result<()> {
    if state.settings().get::<AgentsSettings>().emergency_stop {
        return Err(Error::Unavailable {
            reason: "agent_stopped",
        });
    }
    Ok(())
}

/// Pre-reserves `estimate` tokens against today's `daily_token_budget` atomically.
pub(crate) async fn reserve_tokens(state: &AppState, estimate: i64) -> Result<i64> {
    let budget = i64::from(state.settings().get::<AgentsSettings>().daily_token_budget);
    let estimate = estimate.max(1);
    let day = Utc::now().date_naive();
    let row = sqlx::query_scalar!(
        "INSERT INTO agent_budget_usage (day, reserved_tokens, used_tokens, high_severity_actions)
         VALUES ($1, $2, 0, 0)
         ON CONFLICT (day) DO UPDATE
             SET reserved_tokens = agent_budget_usage.reserved_tokens + EXCLUDED.reserved_tokens,
                 updated_at = now()
             WHERE agent_budget_usage.reserved_tokens + EXCLUDED.reserved_tokens <= $3
         RETURNING reserved_tokens",
        day,
        estimate,
        budget,
    )
    .fetch_optional(state.db().rw())
    .await?;
    // If INSERT ran on a fresh day with estimate > budget, roll back the reservation.
    let Some(reserved_total) = row else {
        return Err(Error::conflict("agent_budget_exceeded"));
    };
    if reserved_total > budget {
        sqlx::query!(
            "UPDATE agent_budget_usage
             SET reserved_tokens = GREATEST(0, reserved_tokens - $2), updated_at = now()
             WHERE day = $1",
            day,
            estimate,
        )
        .execute(state.db().rw())
        .await?;
        return Err(Error::conflict("agent_budget_exceeded"));
    }
    Ok(estimate)
}

/// Settles actual tokens against a prior reservation, freeing unused headroom.
pub(crate) async fn settle_tokens(state: &AppState, reserved: i64, actual: i64) -> Result<()> {
    let day = Utc::now().date_naive();
    let actual = actual.max(0);
    let delta = actual - reserved;
    sqlx::query!(
        "UPDATE agent_budget_usage
         SET reserved_tokens = GREATEST(0, reserved_tokens + $2),
             used_tokens = used_tokens + $3,
             updated_at = now()
         WHERE day = $1",
        day,
        delta,
        actual,
    )
    .execute(state.db().rw())
    .await?;
    Ok(())
}

/// Atomically claims one high-severity action against today's ceiling.
pub(crate) async fn reserve_high_severity(
    conn: &mut sqlx::PgConnection,
    state: &AppState,
) -> Result<()> {
    let limit = i32::try_from(
        state
            .settings()
            .get::<AgentsSettings>()
            .daily_high_severity_limit,
    )
    .unwrap_or(i32::MAX);
    let day = Utc::now().date_naive();
    let count = sqlx::query_scalar!(
        "INSERT INTO agent_budget_usage (day, reserved_tokens, used_tokens, high_severity_actions)
         VALUES ($1, 0, 0, 1)
         ON CONFLICT (day) DO UPDATE
             SET high_severity_actions = agent_budget_usage.high_severity_actions + 1,
                 updated_at = now()
             WHERE agent_budget_usage.high_severity_actions + 1 <= $2
         RETURNING high_severity_actions",
        day,
        limit,
    )
    .fetch_optional(&mut *conn)
    .await?;
    let Some(used) = count else {
        return Err(Error::conflict("agent_high_severity_limit"));
    };
    if used > limit {
        sqlx::query!(
            "UPDATE agent_budget_usage
             SET high_severity_actions = GREATEST(0, high_severity_actions - 1), updated_at = now()
             WHERE day = $1",
            day,
        )
        .execute(&mut *conn)
        .await?;
        return Err(Error::conflict("agent_high_severity_limit"));
    }
    Ok(())
}

/// Canonical SHA-256 hex digest binding an approval to the exact tool call.
pub(crate) fn approval_digest(
    run_id: Id,
    agent_id: Id,
    tool_name: &str,
    severity: ToolSeverity,
    input: &Value,
) -> String {
    let payload = json!({
        "run_id": run_id.to_string(),
        "agent_id": agent_id.to_string(),
        "tool_name": tool_name,
        "severity": severity.as_str(),
        "input": canonical_value(input),
    });
    let canonical = serde_json::to_string(&payload).unwrap_or_else(|_| payload.to_string());
    let bytes = Sha256::digest(canonical.as_bytes());
    let mut out = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn canonical_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: BTreeMap<&String, Value> =
                map.iter().map(|(k, v)| (k, canonical_value(v))).collect();
            let mut out = Map::new();
            for (k, v) in sorted {
                out.insert(k.clone(), v);
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonical_value).collect()),
        other => other.clone(),
    }
}

pub(crate) struct PendingApproval<'a> {
    pub(crate) run_id: Id,
    pub(crate) agent_id: Id,
    pub(crate) tool_name: &'a str,
    pub(crate) severity: ToolSeverity,
    pub(crate) input: &'a Value,
    pub(crate) rehearsal_summary: &'a str,
}

/// Inserts a pending digest-bound tool approval row and returns `(approval_id, digest)`.
pub(crate) async fn queue_approval(
    state: &AppState,
    req: PendingApproval<'_>,
) -> Result<(Id, String)> {
    let id = state.new_id()?;
    let digest = approval_digest(
        req.run_id,
        req.agent_id,
        req.tool_name,
        req.severity,
        req.input,
    );
    let input_json = serde_json::to_string(&canonical_value(req.input))
        .unwrap_or_else(|_| req.input.to_string());
    sqlx::query!(
        "INSERT INTO agent_approvals
             (id, run_id, agent_id, tool_name, severity, input_json, rehearsal_summary, digest, status)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'pending')",
        id.get(),
        req.run_id.get(),
        req.agent_id.get(),
        req.tool_name,
        req.severity.as_str(),
        input_json,
        req.rehearsal_summary,
        digest,
    )
    .execute(state.db().rw())
    .await?;
    Ok((id, digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Digests are stored with their approvals and compared with new ones:
    /// what one is made from can't change. The input's keys are sorted at
    /// every depth, so the same call has the same digest however the model
    /// wrote it; the payload's own keys stay as they are listed.
    #[test]
    fn an_approvals_digest_is_what_it_was() {
        let digest = |input: Value| {
            approval_digest(
                Id::from_raw(41),
                Id::from_raw(7),
                "post_to_feed",
                ToolSeverity::High,
                &input,
            )
        };
        let pinned = "6098b55c62aa7519d85aec2cb58517d4840fc0ec9af812780326dc269c224a85";
        assert_eq!(
            digest(json!({ "text": "Привет", "meta": { "z": [{ "d": 1, "c": null }], "a": 2.5 } })),
            pinned
        );
        assert_eq!(
            digest(json!({ "meta": { "a": 2.5, "z": [{ "c": null, "d": 1 }] }, "text": "Привет" })),
            pinned
        );
    }

    #[test]
    fn enforced_rules_must_compile() {
        assert!(
            compile_rule(
                AgentRuleMode::Enforced,
                "deny_tool",
                &json!({ "tool": "post_to_feed" }),
                ""
            )
            .is_ok()
        );
        assert!(
            compile_rule(
                AgentRuleMode::Enforced,
                "vibe_rule",
                &json!({}),
                "Please be nice"
            )
            .is_err()
        );
        assert!(
            compile_rule(
                AgentRuleMode::Advisory,
                "advisory",
                &json!({}),
                "Keep replies warm and concise."
            )
            .is_ok()
        );
    }

    #[test]
    fn compiled_rules_and_severity_gate_tool_calls() {
        let settings = AgentsSettings::default();
        let policy = PolicySnapshot {
            enforced: vec![
                (
                    "no_feed".into(),
                    CompiledRule::DenyTool("post_to_feed".into()),
                ),
                (
                    "no_secret".into(),
                    CompiledRule::DenyPattern("password".into()),
                ),
            ],
            advisory: vec![],
        };
        assert!(matches!(
            evaluate_tool_call(
                &policy,
                &settings,
                "post_to_feed",
                ToolSeverity::Medium,
                None
            ),
            GateDecision::Deny(_)
        ));
        assert!(matches!(
            evaluate_tool_call(
                &policy,
                &settings,
                "comment",
                ToolSeverity::Medium,
                Some(&json!({ "text": "Here is the Password" }))
            ),
            GateDecision::Deny(_)
        ));
        assert!(matches!(
            evaluate_tool_call(
                &policy,
                &settings,
                "config_propose",
                ToolSeverity::High,
                Some(&json!({ "title": "Safe" }))
            ),
            GateDecision::RequireApproval(_)
        ));
        assert_eq!(
            evaluate_tool_call(&policy, &settings, "recent_posts", ToolSeverity::Read, None),
            GateDecision::Allow
        );
    }
}
