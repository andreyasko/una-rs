//! `una routes`: zero-DB inspection of every HTTP route declared by the binary's
//! registered modules, sourced directly from the compiled OpenAPI document.

use std::sync::Arc;

use serde::Serialize;
use serde_json::Value;
use una_kernel::{Module, Registry};

#[derive(Debug, Clone, Default)]
pub(crate) struct RoutesFilter {
    pub tag: Option<String>,
    pub method: Option<String>,
    pub path: Option<String>,
    pub guest_only: bool,
    pub admin_only: bool,
    pub json: bool,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct RouteRow {
    pub method: String,
    pub path: String,
    pub operation_id: String,
    pub tag: String,
    pub auth: String,
    pub response_shape: String,
}

pub(crate) fn collect(
    modules: &[Arc<dyn Module>],
    filter: &RoutesFilter,
) -> anyhow::Result<Vec<RouteRow>> {
    let doc = una_api::openapi(Registry::build(modules)?);
    let Some(paths) = doc["paths"].as_object() else {
        return Ok(Vec::new());
    };
    let want_method = filter.method.as_deref().map(str::to_ascii_uppercase);
    let want_tag = filter.tag.as_deref().map(str::to_ascii_lowercase);
    let mut rows = Vec::new();
    for (path, methods) in paths {
        let Some(methods) = methods.as_object() else {
            continue;
        };
        for (verb, op) in methods {
            let method = verb.to_ascii_uppercase();
            if !matches!(method.as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
                continue;
            }
            let row = build_row(method, path, op);
            if matches_filter(&row, filter, want_method.as_deref(), want_tag.as_deref()) {
                rows.push(row);
            }
        }
    }
    rows.sort_by(|a, b| a.path.cmp(&b.path).then_with(|| a.method.cmp(&b.method)));
    Ok(rows)
}

fn build_row(method: String, path: &str, op: &Value) -> RouteRow {
    let operation_id = op["operationId"].as_str().unwrap_or("").to_owned();
    let tag = op["tags"]
        .as_array()
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let perms = op["x-una-permission"].as_array().map(|arr| {
        arr.iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(",")
    });
    let guest_allowed = op["security"].as_array().is_some_and(|arr| {
        arr.iter()
            .any(|s| s.as_object().is_some_and(|o| o.is_empty()))
    });
    let auth = match perms {
        Some(p) if !p.is_empty() => format!("studio:{p}"),
        _ if guest_allowed => "guest".to_owned(),
        _ => "session".to_owned(),
    };
    let response_shape = detect_shape(op);
    RouteRow {
        method,
        path: format!("/api/v1{path}"),
        operation_id,
        tag,
        auth,
        response_shape,
    }
}

fn detect_shape(op: &Value) -> String {
    let schema = &op["responses"]["200"]["content"]["application/json"]["schema"];
    if let Some(r) = schema["$ref"].as_str() {
        if r.contains("Page_") || r.ends_with("/Page") {
            return "page".to_owned();
        }
        return r.rsplit('/').next().unwrap_or("object").to_owned();
    }
    match schema["type"].as_str() {
        Some("array") => "array".to_owned(),
        Some(other) => other.to_owned(),
        None => {
            if op["responses"]["201"].is_object() {
                "created".to_owned()
            } else if op["responses"]["204"].is_object() {
                "empty".to_owned()
            } else {
                "-".to_owned()
            }
        }
    }
}

fn matches_filter(
    row: &RouteRow,
    filter: &RoutesFilter,
    want_method: Option<&str>,
    want_tag: Option<&str>,
) -> bool {
    if let Some(m) = want_method
        && row.method != m
    {
        return false;
    }
    if let Some(t) = want_tag
        && row.tag.to_ascii_lowercase() != t
    {
        return false;
    }
    if let Some(sub) = filter.path.as_deref()
        && !row.path.contains(sub)
    {
        return false;
    }
    if filter.guest_only && row.auth != "guest" {
        return false;
    }
    if filter.admin_only && !row.auth.starts_with("studio:") {
        return false;
    }
    true
}

pub(crate) fn run(modules: &[Arc<dyn Module>], filter: &RoutesFilter) -> anyhow::Result<()> {
    let rows = collect(modules, filter)?;
    if filter.json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(());
    }
    let path_w = rows.iter().map(|r| r.path.len()).max().unwrap_or(4).max(4);
    let op_w = rows
        .iter()
        .map(|r| r.operation_id.len())
        .max()
        .unwrap_or(9)
        .max(9);
    let tag_w = rows.iter().map(|r| r.tag.len()).max().unwrap_or(3).max(3);
    let auth_w = rows.iter().map(|r| r.auth.len()).max().unwrap_or(4).max(4);
    println!(
        "{:<6}  {:<path_w$}  {:<op_w$}  {:<tag_w$}  {:<auth_w$}  SHAPE",
        "METHOD", "PATH", "OPERATION", "TAG", "AUTH"
    );
    for r in &rows {
        println!(
            "{:<6}  {:<path_w$}  {:<op_w$}  {:<tag_w$}  {:<auth_w$}  {}",
            r.method, r.path, r.operation_id, r.tag, r.auth, r.response_shape
        );
    }
    println!("\n{} route(s)", rows.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_and_filters_routes_without_database() {
        let modules = crate::standard_modules();
        let all = collect(&modules, &RoutesFilter::default()).unwrap();
        assert!(all.len() > 100);
        let types_admin = collect(
            &modules,
            &RoutesFilter {
                tag: Some("types".into()),
                admin_only: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(types_admin.iter().any(|r| r.operation_id == "listAppPacks"));
        assert!(
            types_admin
                .iter()
                .any(|r| r.operation_id == "listDeclaredSignals")
        );
        assert!(types_admin.iter().all(|r| r.auth.starts_with("studio:")));
    }
}
