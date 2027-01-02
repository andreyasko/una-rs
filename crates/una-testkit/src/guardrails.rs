//! The checks that keep una-rs fast and its document honest as modules are
//! added (AGENTS.md, "Performance rules"), for any list of modules: this
//! repository runs them over its own in `bin/una/tests/guardrails.rs`, and a
//! site runs them over the modules it adds.
//!
//! - [`Guardrails::list_routes_have_budgets`] and [`budgets_hold`]: every
//!   paginated route costs a fixed number of queries, a page of 3 items as
//!   many as a page of 1 and no more than its budget, with the caches on
//!   and off.
//! - [`Guardrails::bare_arrays_are_short_lists`]: a GET answering a bare
//!   array is a known short list.
//! - [`Guardrails::documented_security_holds`]: a guest gets `401` from
//!   exactly the operations the document says need a session.
//! - [`Guardrails::deprecations_give_notice`]: a deprecated operation
//!   carries its dates, six months apart.
//! - [`Guardrails::problem_codes_are_listed`] and [`options_are_always_sent`]:
//!   what the source returns and sends matches the document.
//! - [`kept_cards_have_triggers`] and [`foreign_keys_are_indexed`]: the
//!   database has the triggers and indexes those rules need.
//! - [`erasure_is_declared`]: every column that refers to an account or a
//!   profile says what becomes of it when that is deleted.
//! - [`export_is_declared`]: every such column, and every content kind's
//!   table, says where a member's export has it, or why it hasn't.
//! - [`workspaces_are_declared`]: every table says which workspace a row of
//!   it is in, or why it is in none.
//! - [`role_names_are_not_checked`]: checks ask for a permission, never
//!   for a role by name.
//! - [`permission_defaults_are_not_read`]: nothing reads who holds a
//!   permission by default in place of asking the ACL.
//! - [`Guardrails::admin_routes_name_permissions`] and
//!   [`Guardrails::admin_routes_need_what_they_name`]: every admin route
//!   names the permission it needs, and needs it.
//!
//! A site checks only the operations its modules add, with
//! [`Guardrails::added`]: the platform's are checked where they are written,
//! with the budgets and exceptions kept there.
//!
//! Each check panics with everything it found wrong, as an assertion does.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use una_kernel::http::Deprecation;
use una_kernel::{Module, Registry};

use crate::{Auth, TestApp};

/// Foreign keys of the platform's tables that may go without an index, each
/// with its reason. [`foreign_keys_are_indexed`] always allows these: a
/// site's database has the platform's tables, and they are the platform's
/// to fix.
pub const PLATFORM_UNINDEXED_FOREIGN_KEYS: &[(&str, &str)] = &[
    // A handful of rows.
    ("menu_items.parent_id", "menus are small"),
    ("pages.submenu", "pages are few"),
    ("site_images.media_id", "one row per branding slot"),
    ("agents.profile_id", "agents are few"),
    ("agents.provider_id", "agents are few"),
    // Set only on direct conversations, which `conversations_direct` leads with.
    (
        "conversations.direct_low",
        "covered by conversations_direct",
    ),
];

const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// An admin route's `#[utoipa::path]` extension naming what opens it
/// (`una_admin::PERMISSION_EXTENSION`).
pub const PERMISSION_EXTENSION: &str = "x-una-permission";
/// What an admin route names for any Studio permission
/// (`una_admin::ANY_STUDIO`).
pub const ANY_STUDIO: &str = "studio";

/// An API document and which of its operations the checks look at.
pub struct Guardrails {
    document: Value,
    /// `(method, path)` of the operations checked; `None` for all of them.
    checked: Option<BTreeSet<(String, String)>>,
}

/// One operation of the document.
pub(crate) struct Operation<'a> {
    pub(crate) method: &'a str,
    pub(crate) path: &'a str,
    pub(crate) body: &'a Value,
}

impl Operation<'_> {
    pub(crate) fn id(&self) -> &str {
        self.body["operationId"].as_str().unwrap_or("?")
    }

    fn name(&self) -> String {
        format!("{} {}", self.method.to_uppercase(), self.path)
    }
}

impl Guardrails {
    /// The document of `modules`, as the server builds it, with every
    /// operation checked.
    pub fn new(modules: &[Arc<dyn Module>]) -> Self {
        Self::from_document(document(modules))
    }

    /// The document of `modules`, checking only the operations that
    /// `base`'s document doesn't have: what a site checks when `modules`
    /// are the platform's and its own and `base` the platform's.
    pub fn added(modules: &[Arc<dyn Module>], base: &[Arc<dyn Module>]) -> Self {
        let base = Self::new(base);
        let theirs: BTreeSet<(String, String)> = base
            .operations()
            .iter()
            .map(|o| (o.method.to_owned(), o.path.to_owned()))
            .collect();
        let mut checks = Self::new(modules);
        let added = checks
            .operations()
            .iter()
            .map(|o| (o.method.to_owned(), o.path.to_owned()))
            .filter(|key| !theirs.contains(key))
            .collect();
        checks.checked = Some(added);
        checks
    }

    /// A document as it is, every operation checked: for testing the
    /// checks themselves.
    pub fn from_document(document: Value) -> Self {
        Self {
            document,
            checked: None,
        }
    }

    pub fn document(&self) -> &Value {
        &self.document
    }

    pub(crate) fn operations(&self) -> Vec<Operation<'_>> {
        let mut found = Vec::new();
        let Some(paths) = self.document["paths"].as_object() else {
            return found;
        };
        for (path, item) in paths {
            let Some(item) = item.as_object() else {
                continue;
            };
            for (method, body) in item {
                if !METHODS.contains(&method.as_str()) {
                    continue;
                }
                let checked = self
                    .checked
                    .as_ref()
                    .is_none_or(|c| c.contains(&(method.clone(), path.clone())));
                if checked {
                    found.push(Operation { method, path, body });
                }
            }
        }
        found
    }

    /// The operation ids of the checked GET routes whose answer has
    /// `schema`'s shape.
    fn gets_answering(&self, shape: impl Fn(&Value) -> bool) -> BTreeSet<String> {
        self.operations()
            .iter()
            .filter(|o| o.method == "get")
            .filter(|o| shape(&o.body["responses"]["200"]["content"]["application/json"]["schema"]))
            .map(|o| o.id().to_owned())
            .collect()
    }

    /// The operation ids of every checked GET route answering a `Page<T>`.
    pub fn paginated_operations(&self) -> BTreeSet<String> {
        self.gets_answering(|schema| {
            schema["$ref"]
                .as_str()
                .is_some_and(|s| s.starts_with("#/components/schemas/Page_"))
        })
    }

    /// Every list route has a query budget among `budgeted` (operation
    /// ids), and every one of those is a list route.
    pub fn list_routes_have_budgets<'a>(&self, budgeted: impl IntoIterator<Item = &'a str>) {
        let routes = self.paginated_operations();
        let budgeted: BTreeSet<String> = budgeted.into_iter().map(str::to_owned).collect();
        let missing: Vec<_> = routes.difference(&budgeted).collect();
        let stale: Vec<_> = budgeted.difference(&routes).collect();
        assert!(
            missing.is_empty(),
            "list routes without a query budget: {missing:?}. Give each a `Budget`, with data \
             seeded so its page has at least 3 items, and name it here."
        );
        assert!(
            stale.is_empty(),
            "budgets name routes that are not list routes here: {stale:?}"
        );
    }

    /// Every GET route answering a bare array is in `short_lists`, each
    /// with what bounds it, and every one listed still answers an array. A
    /// list that grows with a site's people or content is a `Page<T>` with
    /// a cursor and a query budget instead; an array is for a set the
    /// site's setup fixes, or one capped where its handler reads it.
    pub fn bare_arrays_are_short_lists(&self, short_lists: &[(&str, &str)]) {
        let arrays = self.gets_answering(|schema| schema["type"] == "array");
        let known: BTreeSet<String> = short_lists.iter().map(|(op, _)| (*op).to_owned()).collect();
        let unknown: Vec<_> = arrays.difference(&known).collect();
        let stale: Vec<_> = known.difference(&arrays).collect();
        assert!(
            unknown.is_empty(),
            "routes answering a bare array: {unknown:?}. A list that can grow takes \
             `PageRequest` and answers `Page<T>`; a short fixed one is listed as a short list \
             with what bounds it."
        );
        assert!(
            stale.is_empty(),
            "short lists name routes that no longer answer an array: {stale:?}"
        );
    }

    /// What's wrong with the checked operations' deprecations: an operation
    /// marked `deprecated` without `x-una-deprecation` (Rust's
    /// `#[deprecated]` on a handler does that, and it sends no headers) or
    /// the reverse, a marker that isn't one, and a sunset less than six
    /// months after the deprecation unless `short_notice` names it as
    /// `METHOD /path`.
    pub fn deprecation_faults(&self, short_notice: &[(&str, &str)]) -> Vec<String> {
        let mut faults = Vec::new();
        for operation in self.operations() {
            let name = operation.name();
            let deprecated = operation.body["deprecated"] == true;
            let Some(marker) = operation.body.get(Deprecation::EXTENSION) else {
                if deprecated {
                    faults.push(format!(
                        "{name} is deprecated without `{}`",
                        Deprecation::EXTENSION
                    ));
                }
                continue;
            };
            if !deprecated {
                faults.push(format!(
                    "{name} has `{}` but isn't deprecated",
                    Deprecation::EXTENSION
                ));
            }
            match Deprecation::parse(marker) {
                Err(e) => faults.push(format!("{name}: {e}")),
                Ok(d) if !d.gives_notice() && !short_notice.iter().any(|(op, _)| *op == name) => {
                    faults.push(format!(
                        "{name} is deprecated on {} and stops on {}: less than {} months",
                        d.deprecated,
                        d.sunset,
                        Deprecation::NOTICE_MONTHS
                    ));
                }
                Ok(_) => {}
            }
        }
        faults
    }

    /// Deprecation is declared in the route's `#[utoipa::path]` with
    /// `extensions(("x-una-deprecation" = json!({...})))`, which the
    /// document's `deprecated` and the `Deprecation`, `Sunset` and `Link`
    /// headers are both made from, and clients get six months to move.
    /// `short_notice` lists operations given less, as `METHOD /path`, each
    /// with why.
    pub fn deprecations_give_notice(&self, short_notice: &[(&str, &str)]) {
        let faults = self.deprecation_faults(short_notice);
        assert!(faults.is_empty(), "{faults:#?}");
        for (operation, why) in short_notice {
            assert!(!why.is_empty(), "{operation} needs a reason");
        }
    }

    /// Every operation's documented security is what it does: a guest gets
    /// `401` from exactly the operations whose security doesn't allow
    /// anonymous access, so clients know which calls need a session without
    /// trying. An open route says so with
    /// `security((), ("session" = []), ("bearer" = []))`. One that takes
    /// another credential names its scheme, and its `401` is its own: only a
    /// route that wants a session answers `unauthenticated`.
    pub async fn documented_security_holds(&self, app: &TestApp) {
        let servers = self.document["servers"][0]["url"]
            .as_str()
            .expect("the document names its server");
        let mut wrong = Vec::new();
        for operation in self.operations() {
            let method: Method = operation.method.to_uppercase().parse().unwrap();
            let security = operation.body["security"]
                .as_array()
                .unwrap_or_else(|| panic!("{} states no security", operation.name()));
            let open = security
                .iter()
                .any(|r| r.as_object().is_some_and(|r| r.is_empty()));
            let relative: String = operation
                .path
                .split('/')
                .map(|s| if s.starts_with('{') { "1" } else { s })
                .collect::<Vec<_>>()
                .join("/");
            let uri = format!("{servers}{relative}");
            let body = (method != Method::GET).then(|| json!({}));
            let reply = app.call(method.clone(), &uri, &Auth::None, body).await;
            let refused = reply.status == StatusCode::UNAUTHORIZED;
            let session = security.iter().any(|r| !r["session"].is_null());
            let wants_session = refused && reply.body["code"] == "unauthenticated";
            if refused == open || (!open && session != wants_session) {
                wrong.push(format!(
                    "{method} {} ({}): documented {}, answered {}",
                    operation.path,
                    operation.id(),
                    if open { "open" } else { "signed-in only" },
                    reply.status,
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// What's wrong with the permissions the checked admin routes name
    /// (docs/access-model.md, "Permissions"): every operation under
    /// `/admin/` names, in its `x-una-permission`, a non-empty list of the
    /// permissions any one of which opens it, each `studio` (any Studio
    /// permission) or one `declared`, a part of Studio among them. A staff
    /// route elsewhere that a Studio app calls (invitation requests) may
    /// name one too, by the same rules, and is then checked as an admin
    /// route is.
    pub fn permission_faults(&self, declared: &BTreeSet<&str>) -> Vec<String> {
        let mut faults = Vec::new();
        for operation in self.operations() {
            let name = format!("{} ({})", operation.name(), operation.id());
            let named = operation.body.get(PERMISSION_EXTENSION);
            if !operation.path.starts_with("/admin/") && named.is_none() {
                continue;
            }
            let Some(named) = named else {
                faults.push(format!(
                    "{name} names no permission: add `extensions((\"{PERMISSION_EXTENSION}\" = json!([\"studio.<part>\"])))`"
                ));
                continue;
            };
            let list: Option<Vec<&str>> = named
                .as_array()
                .and_then(|a| a.iter().map(Value::as_str).collect());
            match list {
                None => faults.push(format!(
                    "{name}: `{PERMISSION_EXTENSION}` is a list of permission keys"
                )),
                Some(list) if list.is_empty() => faults.push(format!("{name} names an empty list")),
                Some(list) => {
                    for permission in &list {
                        if *permission != ANY_STUDIO && !declared.contains(permission) {
                            faults.push(format!(
                                "{name} names `{permission}`, which no module declares"
                            ));
                        }
                    }
                    // Every admin route is some part of Studio's, so that
                    // Studio roles can open it; a member permission may
                    // open it besides.
                    if !list
                        .iter()
                        .any(|p| *p == ANY_STUDIO || una_kernel::is_studio(p))
                    {
                        faults.push(format!(
                            "{name} names no part of Studio: add the `studio.<part>` its app belongs to"
                        ));
                    }
                }
            }
        }
        faults
    }

    /// Every admin route names the permission it needs
    /// ([`Guardrails::permission_faults`]), and Studio's launcher can be
    /// filtered by them.
    pub fn admin_routes_name_permissions(&self, declared: &BTreeSet<&str>) {
        let faults = self.permission_faults(declared);
        assert!(faults.is_empty(), "{faults:#?}");
    }

    /// Every checked admin route, and every other route that names its
    /// permissions (`x-una-permission`), needs what it names: an account holding
    /// every Studio permission but those it names (and none of the member
    /// permissions it names) is refused `403 permission_denied`, and one
    /// holding just one of them, through a Studio role of its own or a
    /// member role of its own, isn't. Each is a confirmed member of `app`,
    /// which must ask Studio for no two-factor (`studio.require_two_factor`
    /// off). Requests carry the least body and query their schemas accept.
    ///
    /// `paths` gives the path to call for an operation whose parameters the
    /// document can't fill (a segment its parser narrows further than its
    /// schema says), as `operationId` and path. A route that rejects the
    /// request before it checks (a body it can't read) can't show its
    /// refusal; `unreadable` lists those, as `operationId` and why, and
    /// any other fails.
    pub async fn admin_routes_need_what_they_name(
        &self,
        app: &TestApp,
        paths: &[(&str, &str)],
        unreadable: &[(&str, &str)],
    ) {
        let servers = self.document["servers"][0]["url"]
            .as_str()
            .expect("the document names its server")
            .to_owned();
        let state = app.state().clone();
        let studio: Vec<&'static str> = state
            .permissions()
            .iter()
            .map(|p| p.key)
            .filter(|p| una_kernel::is_studio(p))
            .collect();
        let routes = self.routes_naming_permissions();
        let mut people = Holders::new(app, &studio).await;
        let mut wrong = Vec::new();
        let mut unread = BTreeSet::new();
        for (operation, named) in &routes {
            let method: Method = operation.method.to_uppercase().parse().unwrap();
            let path = paths
                .iter()
                .find(|(id, _)| *id == operation.id())
                .map_or_else(
                    || self.example_path(operation),
                    |(_, path)| (*path).to_owned(),
                );
            let uri = format!("{servers}{path}");
            let body = (method != Method::GET).then(|| self.example_body(operation));
            // Refused with every other part of Studio.
            let without = people.all_but(named).await;
            let reply = app
                .call(method.clone(), &uri, &without.auth, body.clone())
                .await;
            let refused =
                reply.status == StatusCode::FORBIDDEN && reply.code() == Some("permission_denied");
            if !refused {
                if matches!(reply.status.as_u16(), 400 | 415 | 422) {
                    unread.insert(operation.id().to_owned());
                } else {
                    wrong.push(format!(
                        "{} ({}) let in an account without {named:?}: {} {}",
                        operation.name(),
                        operation.id(),
                        reply.status,
                        reply.body
                    ));
                }
            }
            // Let in with any one of them.
            for permission in named {
                let with = people.only(permission).await;
                let reply = app
                    .call(method.clone(), &uri, &with.auth, body.clone())
                    .await;
                if reply.status == StatusCode::FORBIDDEN
                    && matches!(
                        reply.code(),
                        Some("permission_denied" | "two_factor_required" | "confirmation_required")
                    )
                {
                    wrong.push(format!(
                        "{} ({}) refused an account with `{permission}`: {}",
                        operation.name(),
                        operation.id(),
                        reply.body
                    ));
                }
            }
        }
        let listed: BTreeSet<String> = unreadable.iter().map(|(id, _)| (*id).to_owned()).collect();
        for (id, why) in unreadable {
            assert!(!why.is_empty(), "{id} needs a reason");
        }
        let unexplained: Vec<&String> = unread.difference(&listed).collect();
        let stale: Vec<&String> = listed.difference(&unread).collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert!(
            unexplained.is_empty(),
            "admin routes that rejected the request before checking its permission: \
             {unexplained:?}. Give their bodies an example the check can send, or list them with why."
        );
        assert!(
            stale.is_empty(),
            "listed as unreadable, but read and checked: {stale:?}"
        );
    }

    /// The admin routes and those naming `x-una-permission`, each with the
    /// permissions it names.
    fn routes_naming_permissions(&self) -> Vec<(Operation<'_>, Vec<String>)> {
        let mut routes: Vec<(Operation<'_>, Vec<String>)> = Vec::new();
        for operation in self.operations() {
            if !operation.path.starts_with("/admin/")
                && operation.body.get(PERMISSION_EXTENSION).is_none()
            {
                continue;
            }
            let named: Vec<String> = operation.body[PERMISSION_EXTENSION]
                .as_array()
                .unwrap_or_else(|| panic!("{} names no permission", operation.name()))
                .iter()
                .filter_map(|p| p.as_str().map(str::to_owned))
                .collect();
            routes.push((operation, named));
        }
        routes
    }

    /// The operation's path with each segment filled in, and the query
    /// parameters it requires.
    pub(crate) fn example_path(&self, operation: &Operation<'_>) -> String {
        let parameters: Vec<&Value> = operation.body["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        let value = |p: &Value| match self.example(&p["schema"], 0) {
            Value::String(s) => s,
            other => other.to_string(),
        };
        let path: String = operation
            .path
            .split('/')
            .map(
                |s| match s.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
                    Some(name) => parameters
                        .iter()
                        .find(|p| p["in"] == "path" && p["name"] == name)
                        .map_or_else(|| "1".to_owned(), |p| value(p)),
                    None => s.to_owned(),
                },
            )
            .collect::<Vec<_>>()
            .join("/");
        let query: Vec<String> = parameters
            .iter()
            .filter(|p| p["in"] == "query" && p["required"] == true)
            .map(|p| format!("{}={}", p["name"].as_str().unwrap_or(""), value(p)))
            .collect();
        if query.is_empty() {
            path
        } else {
            format!("{path}?{}", query.join("&"))
        }
    }

    /// The least JSON body the operation's request schema accepts.
    pub(crate) fn example_body(&self, operation: &Operation<'_>) -> Value {
        let schema = &operation.body["requestBody"]["content"]["application/json"]["schema"];
        if schema.is_null() {
            json!({})
        } else {
            self.example(schema, 0)
        }
    }

    /// The same operations of another `document`.
    pub(crate) fn with_document(&self, document: Value) -> Self {
        Self {
            document,
            checked: self.checked.clone(),
        }
    }

    /// The schema of the operation's JSON body, where its fields are.
    pub(crate) fn body_schema<'a>(&'a self, operation: &Operation<'a>) -> &'a Value {
        let mut schema = &operation.body["requestBody"]["content"]["application/json"]["schema"];
        while let Some(name) = schema["$ref"].as_str().and_then(|r| r.rsplit('/').next()) {
            schema = &self.document["components"]["schemas"][name];
        }
        schema
    }

    /// Adds the optional query parameter or field `name` to a request made by
    /// [`Self::example_path`] and [`Self::example_body`]; whether the
    /// operation takes one and it wasn't there.
    pub(crate) fn name_optional(
        &self,
        operation: &Operation<'_>,
        name: &str,
        uri: &mut String,
        body: &mut Option<Value>,
    ) -> bool {
        // A list of one.
        let value = |schema: &Value| match self.example(schema, 0) {
            Value::Array(items) if items.is_empty() => json!([self.example(&schema["items"], 0)]),
            other => other,
        };
        let parameter = operation.body["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["in"] == "query" && p["name"] == name && p["required"] != true);
        if let Some(parameter) = parameter {
            let value = match value(&parameter["schema"]) {
                Value::String(s) => s,
                other => other.to_string(),
            };
            let join = if uri.contains('?') { '&' } else { '?' };
            uri.push_str(&format!("{join}{name}={value}"));
            return true;
        }
        let schema = &self.body_schema(operation)["properties"][name];
        match body {
            Some(Value::Object(fields)) if schema.is_object() && !fields.contains_key(name) => {
                fields.insert(name.to_owned(), value(schema));
                true
            }
            _ => false,
        }
    }

    /// The least value of `schema`: its required fields only, the first of
    /// its choices.
    fn example(&self, schema: &Value, depth: usize) -> Value {
        if depth > 12 {
            return Value::Null;
        }
        if let Some(reference) = schema["$ref"].as_str() {
            let name = reference.rsplit('/').next().unwrap_or("");
            return self.example(&self.document["components"]["schemas"][name], depth + 1);
        }
        for choice in ["oneOf", "anyOf", "allOf"] {
            if let Some(first) = schema[choice]
                .as_array()
                .and_then(|c| c.iter().find(|s| s["type"] != "null"))
            {
                return self.example(first, depth + 1);
            }
        }
        if let Some(value) = schema["enum"].as_array().and_then(|e| e.first()) {
            return value.clone();
        }
        // A field whose format a body checks says what passes.
        if schema["type"] == "string"
            && let Some(example) = schema["example"].as_str()
        {
            return json!(example);
        }
        let kind = match &schema["type"] {
            Value::Array(kinds) => kinds
                .iter()
                .filter_map(Value::as_str)
                .find(|k| *k != "null")
                .unwrap_or("null")
                .to_owned(),
            Value::String(kind) => kind.clone(),
            _ if schema["properties"].is_object() => "object".to_owned(),
            _ => "null".to_owned(),
        };
        match kind.as_str() {
            "object" => {
                let mut object = serde_json::Map::new();
                for field in schema["required"].as_array().into_iter().flatten() {
                    let Some(field) = field.as_str() else {
                        continue;
                    };
                    let value = self.example(&schema["properties"][field], depth + 1);
                    object.insert(field.to_owned(), value);
                }
                Value::Object(object)
            }
            "array" => {
                let least = schema["minItems"].as_u64().unwrap_or(0);
                Value::Array(
                    (0..least)
                        .map(|_| self.example(&schema["items"], depth + 1))
                        .collect(),
                )
            }
            "string" if schema["format"] == "date-time" => json!("2099-01-01T00:00:00Z"),
            "string" if schema["format"] == "date" => json!("2099-01-01"),
            "string" => json!("1"),
            "integer" | "number" => json!(schema["minimum"].as_i64().unwrap_or(1).max(1)),
            "boolean" => json!(false),
            _ => Value::Null,
        }
    }

    /// Every problem `code` the Rust source under `dirs` returns is in the
    /// document's `ProblemCode` enum: `una_api::PROBLEM_CODES`, and what
    /// modules declare with `Registrar::problem_code`. Codes passed through
    /// a variable aren't seen; declare those by hand.
    pub fn problem_codes_are_listed<P: AsRef<Path>>(&self, dirs: &[P]) {
        let documented: BTreeSet<&str> =
            self.document["components"]["schemas"]["ProblemCode"]["enum"]
                .as_array()
                .expect("the document has a ProblemCode enum")
                .iter()
                .filter_map(Value::as_str)
                .collect();
        assert!(documented.len() >= una_api::PROBLEM_CODES.len());
        let mut missing = BTreeSet::new();
        for dir in dirs {
            for file in source_files(dir.as_ref()) {
                let text = std::fs::read_to_string(&file).unwrap();
                for code in problem_codes(&text) {
                    if !documented.contains(code.as_str()) {
                        missing.insert(code);
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "problem codes the document doesn't list: {missing:?}. Declare each with \
             `Registrar::problem_code` (in una-rs itself, add it to `una_api::PROBLEM_CODES`)."
        );
    }
}

/// Members holding chosen permissions for
/// [`Guardrails::admin_routes_need_what_they_name`], each made once.
struct Holders<'a> {
    app: &'a TestApp,
    /// The declared Studio permissions.
    studio: Vec<&'static str>,
    made: std::collections::HashMap<String, crate::Member>,
}

impl<'a> Holders<'a> {
    async fn new(app: &'a TestApp, studio: &[&'static str]) -> Holders<'a> {
        Holders {
            app,
            studio: studio.to_vec(),
            made: std::collections::HashMap::new(),
        }
    }

    /// A confirmed member whose own Studio role holds `studio` and whose
    /// own member role holds `member`.
    async fn holding(&mut self, name: String, studio: &[&str], member: &[&str]) -> crate::Member {
        if let Some(made) = self.made.get(&name) {
            return made.clone();
        }
        let app = self.app;
        let state = app.state();
        let db = state.db();
        let handle = format!("guard_{}", self.made.len());
        // Sign-ups from one address are limited, and these come from one.
        sqlx::query("DELETE FROM rate_limits WHERE key LIKE 'register:%'")
            .execute(db.rw())
            .await
            .unwrap();
        let who = app.member(&handle).await;
        if !studio.is_empty() {
            sqlx::query("INSERT INTO studio_roles (key, title) VALUES ($1, $1)")
                .bind(&handle)
                .execute(db.rw())
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO studio_role_permissions (role, permission) SELECT $1, unnest($2::text[])",
            )
            .bind(&handle)
            .bind(studio.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>())
            .execute(db.rw())
            .await
            .unwrap();
            app.grant_studio(&who, &handle).await;
        }
        if !member.is_empty() {
            let acl = state.ext::<una_acl::Acl>();
            let props = una_acl::RoleProps {
                title: handle.clone(),
                active: true,
                ..Default::default()
            };
            acl.create_role(db, &handle, &props, None).await.unwrap();
            for permission in member {
                let grant = una_acl::Grant {
                    allowed: true,
                    quota: None,
                };
                acl.set_grant(db, &handle, permission, Some(grant))
                    .await
                    .unwrap();
            }
            app.grant(&who, &handle).await;
        }
        state.ext::<una_acl::Acl>().reload(db).await.unwrap();
        app.sync().await;
        app.confirm(&who).await;
        self.made.insert(name, who.clone());
        who
    }

    /// One holding `permission` alone of what routes name: through a Studio
    /// role of its own for a Studio permission (any one for `studio`),
    /// through a member role of its own otherwise.
    async fn only(&mut self, permission: &str) -> crate::Member {
        let name = format!("only {permission}");
        if permission == ANY_STUDIO {
            let any = self.studio.first().copied().expect("a Studio permission");
            return self.holding(name, &[any], &[]).await;
        }
        if una_kernel::is_studio(permission) {
            self.holding(name, &[permission], &[]).await
        } else {
            self.holding(name, &[], &[permission]).await
        }
    }

    /// One holding every Studio permission but `named` (none when it names
    /// `studio`), and none of the member permissions it names.
    async fn all_but(&mut self, named: &[String]) -> crate::Member {
        let held: Vec<&'static str> = if named.iter().any(|p| p == ANY_STUDIO) {
            Vec::new()
        } else {
            self.studio
                .iter()
                .copied()
                .filter(|p| !named.iter().any(|n| n == p))
                .collect()
        };
        self.holding(format!("all but {named:?}"), &held, &[]).await
    }
}

/// The API document of `modules`.
pub fn document(modules: &[Arc<dyn Module>]) -> Value {
    una_api::openapi(Registry::build(modules).unwrap_or_else(|e| panic!("{e:#}")))
}

/// A paginated route's query budget: at most `warm` queries per page with
/// the caches on and `cold` with them off, whatever the page size. They are
/// what the route costs today in the seeded world; lower them when a route
/// gets cheaper, and justify raising one in review.
#[derive(Debug, Clone)]
pub struct Budget {
    pub operation: &'static str,
    /// The page's URI without `limit`, for example `/api/v1/posts`.
    pub path: String,
    /// Who asks for it.
    pub auth: Auth,
    pub warm: i64,
    pub cold: i64,
}

fn with_limit(path: &str, limit: u32) -> String {
    let join = if path.contains('?') { '&' } else { '?' };
    format!("{path}{join}limit={limit}")
}

/// Every budget holds in `app`, whose data the caller seeded so each page
/// has at least 3 items. `warm` says whether `app` runs with the caches on
/// (servers do) or off (what a cold server or a cache miss costs), and so
/// which budget applies. Each page is asked for once first, to warm what a
/// server would have warm, and then counted.
pub async fn budgets_hold(app: &TestApp, budgets: &[Budget], warm: bool) {
    let mut failures = Vec::new();
    let mut report = Vec::new();
    for budget in budgets {
        let mut counts = Vec::new();
        let mut last = Vec::new();
        for limit in [1, 3] {
            let url = with_limit(&budget.path, limit);
            let first = app.get(&url, &budget.auth).await;
            assert_eq!(
                first.status,
                StatusCode::OK,
                "{} {url}: {}",
                budget.operation,
                first.body
            );
            let (reply, statements) = app.statements(|| app.get(&url, &budget.auth)).await;
            let queries: i64 = statements.iter().map(|(_, calls)| calls).sum();
            let items = reply.body["items"].as_array().map_or(0, Vec::len);
            counts.push((limit, items, queries));
            last = statements;
        }
        let allowed = if warm { budget.warm } else { budget.cold };
        let [(_, one, q1), (_, three, q3)] = [counts[0], counts[1]];
        report.push(format!(
            "{:<20} 1 item: {q1:>2}   {three} items: {q3:>2}   budget {allowed}",
            budget.operation
        ));
        if one < 1 || three < 2 {
            failures.push(format!(
                "{}: seed more data (pages had {one} and {three} items)",
                budget.operation
            ));
        }
        if q3 > q1 {
            failures.push(format!(
                "{}: a page of {three} items made {q3} queries and a page of 1 made {q1}; load related rows once per page, not per item",
                budget.operation
            ));
        }
        if q3 > allowed || q3 > q1 {
            let listed: Vec<String> = last
                .iter()
                .map(|(query, calls)| {
                    format!(
                        "    {calls} × {}",
                        query.split_whitespace().collect::<Vec<_>>().join(" ")
                    )
                })
                .collect();
            failures.push(format!(
                "{}: {q3} queries a page, budget {allowed}. The page of {three} ran:\n{}",
                budget.operation,
                listed.join("\n")
            ));
        }
    }
    eprintln!(
        "queries per page (caches {}):\n{}",
        if warm { "on" } else { "off" },
        report.join("\n")
    );
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Every card source that's kept in memory and in prebuilt documents has
/// the triggers that keep those copies current: statement triggers after
/// UPDATE and after DELETE on its table running
/// `una_rows_changed('content.cards', 'id')` and
/// `content_docs_rows_changed('id')`.
pub async fn kept_cards_have_triggers(app: &TestApp) {
    let pool = app.state().db().rw();
    let sources = app.state().ext::<una_content::Cards>().installed();
    assert!(!sources.is_empty(), "no card source is installed");
    let mut failures = Vec::new();
    for source in sources.iter().filter(|s| s.cacheable) {
        let triggers: Vec<String> = sqlx::query_scalar(
            "SELECT pg_get_triggerdef(t.oid) FROM pg_trigger t JOIN pg_class c ON c.oid = t.tgrelid
             WHERE c.relname = $1 AND NOT t.tgisinternal",
        )
        .bind(source.table)
        .fetch_all(pool)
        .await
        .unwrap();
        for event in ["UPDATE", "DELETE"] {
            for function in [
                "una_rows_changed('content.cards', 'id')",
                "content_docs_rows_changed('id')",
            ] {
                let found = triggers.iter().any(|t| {
                    t.contains(&format!("AFTER {event} ON public.{}", source.table))
                        && t.contains("FOR EACH STATEMENT")
                        && t.contains(function)
                });
                if !found {
                    failures.push(format!(
                        "kind `{}`: table `{}` needs a statement trigger AFTER {event} running {function}",
                        source.kind, source.table
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Deleting a row checks every foreign key that points at it, and without
/// an index leading on the referencing column that check reads the whole
/// referencing table. Every single-column foreign key in `pool`'s database
/// has one (full, or `WHERE <column> IS NOT NULL`), unless it is in
/// [`PLATFORM_UNINDEXED_FOREIGN_KEYS`] or `exempt` (`table.column` and why).
/// Accounts are closed, never deleted, so keys to them are exempt.
pub async fn foreign_keys_are_indexed(pool: &PgPool, exempt: &[(&str, &str)]) {
    let missing: Vec<String> = sqlx::query_scalar(
        "SELECT c.conrelid::regclass::text || '.' || a.attname
         FROM pg_constraint c
         JOIN pg_class t ON t.oid = c.conrelid
         JOIN pg_attribute a ON a.attrelid = c.conrelid AND a.attnum = c.conkey[1]
         WHERE c.contype = 'f' AND array_length(c.conkey, 1) = 1
           AND t.relnamespace = 'public'::regnamespace AND NOT t.relispartition
           AND c.confrelid <> 'accounts'::regclass
           AND NOT EXISTS (
               SELECT 1 FROM pg_index i
               WHERE i.indrelid = c.conrelid AND i.indkey[0] = c.conkey[1]
                 AND (i.indpred IS NULL
                      OR pg_get_expr(i.indpred, i.indrelid) = '(' || a.attname || ' IS NOT NULL)'))
         ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    for (key, why) in exempt {
        assert!(
            !why.is_empty(),
            "{key} needs a reason to go without an index"
        );
    }
    let missing: Vec<String> = missing
        .into_iter()
        .filter(|key| {
            !PLATFORM_UNINDEXED_FOREIGN_KEYS
                .iter()
                .chain(exempt)
                .any(|(k, _)| k == key)
        })
        .collect();
    assert!(
        missing.is_empty(),
        "these foreign keys need an index leading on their column (full, or `WHERE <column> IS NOT NULL`), \
         or an exemption saying why not:\n{}",
        missing.join("\n")
    );
}

/// One hot-path SQL query checked by [`explain_queries_use_indexes`].
pub struct ExplainCheck<'a> {
    /// Short name shown on failure (for example `"feed_inbox_home"`).
    pub name: &'a str,
    /// Valid read-only SQL statement to pass to `EXPLAIN (FORMAT JSON)`.
    pub sql: String,
    /// Small bounded configuration tables that may use a `Seq Scan` in this query.
    pub allowed_seq_scans: &'a [&'a str],
}

/// Runs `EXPLAIN (FORMAT JSON)` for `sql` after `SET LOCAL enable_seqscan = off`
/// inside a read-only transaction and returns every `(relation, filter)` node
/// that still had to fall back to a `Seq Scan`.
pub async fn explain_seq_scans(pool: &PgPool, sql: &str) -> Vec<(String, Option<String>)> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("SET LOCAL enable_seqscan = off")
        .execute(&mut *tx)
        .await
        .unwrap();
    let explain = format!("EXPLAIN (FORMAT JSON) {sql}");
    let plan: Value = sqlx::query_scalar(sqlx::AssertSqlSafe(explain))
        .fetch_one(&mut *tx)
        .await
        .unwrap_or_else(|e| panic!("EXPLAIN failed for `{sql}`: {e}"));
    tx.rollback().await.unwrap();
    let mut scans = Vec::new();
    collect_seq_scans(&plan, &mut scans);
    scans
}

fn collect_seq_scans(node: &Value, out: &mut Vec<(String, Option<String>)>) {
    match node {
        Value::Array(items) => {
            for item in items {
                collect_seq_scans(item, out);
            }
        }
        Value::Object(map) => {
            if map.get("Node Type").and_then(Value::as_str) == Some("Seq Scan") {
                let relation = map
                    .get("Relation Name")
                    .and_then(Value::as_str)
                    .unwrap_or("<unknown>")
                    .to_owned();
                let filter = map.get("Filter").and_then(Value::as_str).map(str::to_owned);
                out.push((relation, filter));
            }
            for key in ["Plan", "Plans"] {
                if let Some(child) = map.get(key) {
                    collect_seq_scans(child, out);
                }
            }
        }
        _ => {}
    }
}

/// Runs `ANALYZE` on `pool`, then asserts that every query in `checks` can be
/// planned without falling back to an unexpected `Seq Scan` (deterministic
/// across small seeded test tables via `SET LOCAL enable_seqscan = off`).
pub async fn explain_queries_use_indexes(pool: &PgPool, checks: &[ExplainCheck<'_>]) {
    sqlx::query("ANALYZE").execute(pool).await.unwrap();
    let mut failures = Vec::new();
    for check in checks {
        let unexpected: Vec<String> = explain_seq_scans(pool, &check.sql)
            .await
            .into_iter()
            .filter(|(rel, _)| !check.allowed_seq_scans.contains(&rel.as_str()))
            .map(|(rel, filter)| match filter {
                Some(f) => format!("{rel} (filter: {f})"),
                None => rel,
            })
            .collect();
        if !unexpected.is_empty() {
            failures.push(format!(
                "{}: unexpected Seq Scan on {}\n    SQL: {}",
                check.name,
                unexpected.join(", "),
                check.sql
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "hot queries must have supporting indexes (no unexpected Seq Scan):\n{}",
        failures.join("\n")
    );
}

/// Types in the API document send every `Option` field, as `null` when
/// there's nothing, so a client can tell "nothing" from "not included" by
/// the schema alone: the document marks those fields required. Only empty
/// lists and default designs may be left out. Nothing in the document
/// shows that serde skips a field, so this reads the Rust source under
/// `dirs` for an `Option` field of a type deriving `ToSchema` that has
/// `skip_serializing_if`.
pub fn options_are_always_sent<P: AsRef<Path>>(dirs: &[P]) {
    let mut skipped = Vec::new();
    for dir in dirs {
        for file in source_files(dir.as_ref()) {
            let text = std::fs::read_to_string(&file).unwrap();
            for line in skipped_options(&text) {
                skipped.push(format!("{}:{line}", file.display()));
            }
        }
    }
    assert!(
        skipped.is_empty(),
        "an `Option` field of a documented type skips serializing; send `null` instead: {skipped:#?}"
    );
}

/// The line numbers in `text` of a `skip_serializing_if` on an `Option`
/// field of a type deriving `ToSchema`.
fn skipped_options(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if !line.contains("skip_serializing_if") {
            continue;
        }
        let field = lines[at + 1..]
            .iter()
            .find(|l| !l.trim_start().starts_with("#["))
            .unwrap_or(&"");
        let derive = lines[..at]
            .iter()
            .rev()
            .find(|l| l.contains("#[derive("))
            .unwrap_or(&"");
        if field.contains(": Option<") && derive.contains("ToSchema") {
            found.push(at + 1);
        }
    }
    found
}

/// The literal codes in `text`: the reasons given to `forbidden`,
/// `conflict`, `unauthenticated_because` and `taken`, and the codes of
/// `ApiError::new(StatusCode::…, "…")`.
fn problem_codes(text: &str) -> Vec<String> {
    let mut codes = Vec::new();
    let literal = |rest: &str| -> Option<String> {
        let rest = rest.trim_start().strip_prefix('"')?;
        let code = rest.split('"').next()?;
        code.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            .then(|| code.to_owned())
    };
    for call in [
        "forbidden(",
        "conflict(",
        "unauthenticated_because(",
        "reason: ",
        "filter_problem(",
    ] {
        for (at, _) in text.match_indices(call) {
            codes.extend(literal(&text[at + call.len()..]));
        }
    }
    for (at, _) in text.match_indices("taken(") {
        let rest = &text[at + "taken(".len()..];
        if let Some((_, after)) = rest.split_once(',') {
            codes.extend(literal(after));
        }
    }
    for (at, _) in text.match_indices("StatusCode::") {
        let rest = &text[at + "StatusCode::".len()..];
        let name_len = rest
            .find(|c: char| !c.is_ascii_uppercase() && c != '_')
            .unwrap_or(0);
        if let Some(after) = rest[name_len..].trim_start().strip_prefix(',') {
            codes.extend(literal(after));
        }
    }
    codes
}

/// Checks ask for a declared permission, never for a role by name
/// (docs/access-model.md, "No role names in checks"), so that a site can
/// give or take every power by role. This reads the Rust source under
/// `dirs` (relative to `root`) for the role names of [`role_name_uses`],
/// and fails for one in a file `allowed` doesn't list, and for a file
/// whose number of uses isn't the one its entry gives, so that each new
/// use in an allowed file fails too. An entry is a file relative to
/// `root`, how many uses it has, and why it may name roles.
pub fn role_names_are_not_checked(root: &Path, dirs: &[&str], allowed: &[(&str, usize, &str)]) {
    let faults = source_faults(read_sources(root, dirs), allowed, role_name_uses);
    assert!(
        faults.is_empty(),
        "check a declared permission (`Acl::allows`) instead of a role by name, \
         or list the file with its number of uses and the reason:\n{}",
        faults.join("\n")
    );
}

/// Who holds a permission is the ACL's answer, defaults and a site's
/// overrides together, so nothing else reads the defaults a declaration
/// gives: a check built on `Acl::default_holders` or on
/// `PermissionSpec::granted_to` ignores what a site changed. This reads
/// the Rust source under `dirs` for the reads of [`default_reads`] and
/// fails as [`role_names_are_not_checked`] does, with `allowed` listing
/// each file that may read them, how many reads it has and why.
pub fn permission_defaults_are_not_read(
    root: &Path,
    dirs: &[&str],
    allowed: &[(&str, usize, &str)],
) {
    let faults = source_faults(read_sources(root, dirs), allowed, default_reads);
    assert!(
        faults.is_empty(),
        "ask `Acl::allows` or `Acl::check`, which apply a site's overrides, instead of \
         reading a permission's defaults, or list the file with its number of reads and the reason:\n{}",
        faults.join("\n")
    );
}

/// Every HTTP request to another server is sent with
/// `una_kernel::outbound::send`, which gives it its span. This reads the
/// Rust source under `dirs` for the sends of [`direct_sends`] and fails as
/// [`role_names_are_not_checked`] does, with `allowed` listing each file
/// that may send one itself, how many times and why.
pub fn calls_out_have_spans(root: &Path, dirs: &[&str], allowed: &[(&str, usize, &str)]) {
    let faults = source_faults(read_sources(root, dirs), allowed, direct_sends);
    assert!(
        faults.is_empty(),
        "send with `una_kernel::outbound::send(request)`, so the call has a span, \
         or list the file with its number of sends and the reason:\n{}",
        faults.join("\n")
    );
}

/// A cursor that may be missing is a bound that is always there:
/// `id < COALESCE($2::bigint, 9223372036854775807)`, `(created_at, id) <
/// (COALESCE($2::timestamptz, 'infinity'), $3)`. As `$2 IS NULL OR id < $2`
/// it is no index condition in the generic plan a prepared statement may
/// settle on, and a deep page reads every row before it. This reads the
/// strings of the Rust source under `dirs` for [`optional_bounds`] and fails
/// as [`role_names_are_not_checked`] does, with `allowed` listing each file
/// where the bound can't be an index's anyway, how many times and why.
pub fn cursors_stay_index_conditions(root: &Path, dirs: &[&str], allowed: &[(&str, usize, &str)]) {
    let faults = source_faults(read_sources(root, dirs), allowed, optional_bounds);
    assert!(
        faults.is_empty(),
        "compare with the end a missing cursor stands for, as in \
         `id < COALESCE($2::bigint, 9223372036854775807)`, so the bound stays the index's \
         condition in a generic plan, or list the file with its number of uses and the \
         reason:\n{}",
        faults.join("\n")
    );
}

/// The Rust source under `dirs`, as `(path relative to root, text)`.
fn read_sources<'a>(
    root: &'a Path,
    dirs: &'a [&str],
) -> impl Iterator<Item = (String, String)> + 'a {
    dirs.iter()
        .flat_map(move |dir| source_files(&root.join(dir)))
        .map(move |file| {
            let relative = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            let text = std::fs::read_to_string(&file).unwrap();
            (relative, text)
        })
}

/// What `uses` finds in `sources`, as `(path relative to the root, text)`,
/// against the files `allowed` lists with their counts.
fn source_faults(
    sources: impl IntoIterator<Item = (String, String)>,
    allowed: &[(&str, usize, &str)],
    uses: fn(&str) -> Vec<(usize, String)>,
) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut faults = Vec::new();
    for (path, text) in sources {
        let uses = uses(&text);
        let listed = allowed.iter().find(|(entry, _, _)| *entry == path);
        if let Some((entry, _, _)) = listed {
            seen.insert(*entry);
        }
        match listed {
            None if uses.is_empty() => {}
            None => {
                for (line, what) in uses {
                    faults.push(format!("{path}:{line}: {what}"));
                }
            }
            Some((_, expected, reason)) if uses.is_empty() => faults.push(format!(
                "{path} is allowed {expected} uses ({reason}) and has none: \
                 take it off the list"
            )),
            Some((_, expected, reason)) if uses.len() != *expected => {
                faults.push(format!(
                    "{path} is allowed {expected} uses ({reason}) and has {}: \
                     take the new one out, or change the count",
                    uses.len()
                ));
                for (line, what) in uses {
                    faults.push(format!("  {path}:{line}: {what}"));
                }
            }
            Some(_) => {}
        }
    }
    for (entry, _, reason) in allowed {
        if !seen.contains(entry) {
            faults.push(format!(
                "{entry} is allowed uses ({reason}) and doesn't exist: take it off the list"
            ));
        }
    }
    faults
}

/// Functions longer than this many lines are split (docs/code-style.md).
pub const LONG_FUNCTION_LINES: usize = 100;

/// How code reads (docs/code-style.md). `?` already converts errors, so a
/// `.map_err(Error::from)` before it says nothing and is refused anywhere.
/// A function with more than seven arguments takes a struct, and one over
/// [`LONG_FUNCTION_LINES`] is split. This reads the Rust source under
/// `dirs` (relative to `root`), leaving out comments and `#[cfg(test)]`
/// modules, and fails as [`role_names_are_not_checked`] does:
/// `many_arguments` lists the files that still allow
/// `clippy::too_many_arguments` and `long` the files that still have long
/// functions, each with how many and why, so both lists only shrink.
pub fn code_shape_holds(
    root: &Path,
    dirs: &[&str],
    many_arguments: &[(&str, usize, &str)],
    long: &[(&str, usize, &str)],
) {
    let sources: Vec<_> = read_sources(root, dirs).collect();
    let mut faults = source_faults(sources.clone(), &[], redundant_conversions);
    faults.extend(source_faults(
        sources.clone(),
        &[],
        durations_in_smaller_units,
    ));
    faults.extend(source_faults(
        sources.clone(),
        many_arguments,
        many_argument_allowances,
    ));
    faults.extend(source_faults(sources, long, long_functions));
    assert!(
        faults.is_empty(),
        "write `?` without `.map_err(Error::from)`, say a duration in its \
         largest whole unit (`Duration::from_mins`, `from_hours`), take a \
         struct instead of many arguments, split a function over \
         {LONG_FUNCTION_LINES} lines, or change the list's count \
         (docs/code-style.md):\n{}",
        faults.join("\n")
    );
}

/// `text` with comments blanked, literals emptied and test modules left
/// out, line for line.
fn shaped(text: &str) -> String {
    let Lexed { code, .. } = lex(text);
    without_test_modules(&code).0
}

fn line_at(code: &str, at: usize) -> usize {
    code[..at].matches('\n').count() + 1
}

/// Each `.map_err(Error::from)` followed by `?`.
fn redundant_conversions(text: &str) -> Vec<(usize, String)> {
    let code = shaped(text);
    let call = ".map_err(Error::from)";
    code.match_indices(call)
        .filter(|(at, _)| code[at + call.len()..].trim_start().starts_with('?'))
        .map(|(at, _)| (line_at(&code, at), "`.map_err(Error::from)?`".to_owned()))
        .collect()
}

/// Each duration given in a smaller unit than it is a whole number of:
/// `from_secs(3600)` is `from_hours(1)`, `from_millis(2_000)` is
/// `from_secs(2)`. Only literals are read; a value from config keeps the
/// unit its key names.
fn durations_in_smaller_units(text: &str) -> Vec<(usize, String)> {
    let code = shaped(text);
    let mut found = Vec::new();
    for (call, per_larger, larger) in [
        ("Duration::from_secs(", 60, "minutes or hours"),
        ("Duration::from_millis(", 1000, "seconds"),
    ] {
        for (at, _) in code.match_indices(call) {
            let args = &code[at + call.len()..];
            let Some(end) = args.find(')') else {
                continue;
            };
            let value = args[..end].split('*').try_fold(1_u64, |product, factor| {
                factor
                    .trim()
                    .replace('_', "")
                    .parse::<u64>()
                    .ok()
                    .map(|n| product.saturating_mul(n))
            });
            if value.is_some_and(|v| v != 0 && v % per_larger == 0) {
                found.push((
                    line_at(&code, at),
                    format!("`{call}{})` is a whole number of {larger}", &args[..end]),
                ));
            }
        }
    }
    found
}

/// Each way to send a reqwest request without `outbound::send`: `.send()`,
/// which takes no argument where a channel's or a job's does, the same by
/// its path, `reqwest::get`, and `execute` on something named a client
/// (sqlx's is on a query).
fn direct_sends(text: &str) -> Vec<(usize, String)> {
    let code = shaped(text);
    let mut found: Vec<_> = [
        ".send()",
        "RequestBuilder::send",
        "Client::execute",
        "client.execute(",
        "client().execute(",
        "reqwest::get(",
    ]
    .into_iter()
    .flat_map(|call| code.match_indices(call))
    .map(|(at, call)| (line_at(&code, at), format!("`{call}`")))
    .collect();
    found.sort();
    found
}

/// Each `$n IS NULL OR x < ...` in a string: a bound a statement applies only
/// when it is given. `x` is a column, a row or an expression, and the
/// comparison `<` or `>`; a filter's `>=` and `<=` aren't a cursor's.
fn optional_bounds(text: &str) -> Vec<(usize, String)> {
    let Lexed { code, literals } = lex(text);
    let (_, tests) = without_test_modules(&code);
    let gate = "IS NULL OR ";
    let mut found = Vec::new();
    for (line, literal) in literals {
        if tests.iter().any(|t| t.contains(&line)) {
            continue;
        }
        // One space between words, so a condition may run over lines.
        let sql = literal.split_whitespace().collect::<Vec<_>>().join(" ");
        for (at, _) in sql.match_indices(gate) {
            let param = sql[..at].trim_end().rsplit([' ', '(']).next().unwrap();
            let bound = &sql[at + gate.len()..];
            // The row in its parentheses, or the word before the comparison.
            let left = if bound.starts_with('(') {
                (closing(bound, 0) + 1).min(bound.len())
            } else {
                bound.find(' ').unwrap_or(bound.len())
            };
            let comparison = bound[left..].trim_start();
            let strict = comparison.starts_with(['<', '>'])
                && !comparison[1..].starts_with(['=', '>', '<', '@']);
            if param.starts_with('$') && strict {
                found.push((
                    line,
                    format!("`{param} {gate}{} {}`", &bound[..left], &comparison[..1]),
                ));
            }
        }
    }
    found
}

/// Each allowance of `clippy::too_many_arguments`.
fn many_argument_allowances(text: &str) -> Vec<(usize, String)> {
    let code = shaped(text);
    code.match_indices("clippy::too_many_arguments")
        .map(|(at, _)| (line_at(&code, at), "`too_many_arguments`".to_owned()))
        .collect()
}

/// Each function with a body longer than [`LONG_FUNCTION_LINES`], from
/// its `fn` to its closing brace.
fn long_functions(text: &str) -> Vec<(usize, String)> {
    let code = shaped(text);
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    for (at, _) in code.match_indices("fn ") {
        let starts_word =
            at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let name: String = code[at + 3..]
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !starts_word || name.is_empty() {
            continue;
        }
        let Some(open) = code[at..].find(['{', ';']).map(|i| at + i) else {
            continue;
        };
        if bytes[open] == b';' {
            continue;
        }
        let mut depth = 0usize;
        let mut close = None;
        for (i, b) in bytes[open..].iter().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(open + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close) = close else { continue };
        let (first, last) = (line_at(&code, at), line_at(&code, close));
        let lines = last - first + 1;
        if lines > LONG_FUNCTION_LINES {
            found.push((first, format!("`{name}` is {lines} lines")));
        }
    }
    found
}

/// The places in `text` that read the roles a declaration grants a
/// permission to by default, as `(line, what)`: a call of
/// `default_holders` (as a method or through a path), the field
/// `.granted_to`, and a `PermissionSpec { .. }` pattern that binds
/// `granted_to`. Comments and `#[cfg(test)]` modules aren't read.
fn default_reads(text: &str) -> Vec<(usize, String)> {
    let Lexed { code, .. } = lex(text);
    let (code, _) = without_test_modules(&code);
    let line_of = |at: usize| code[..at].matches('\n').count() + 1;
    let mut found = Vec::new();
    for (at, _) in words(&code, "default_holders") {
        if !ends_with_word(code[..at].trim_end(), "fn") {
            found.push((at, "default_holders".to_owned()));
        }
    }
    for (at, _) in words(&code, "granted_to") {
        if code[..at].trim_end().ends_with('.') {
            found.push((at, ".granted_to".to_owned()));
        }
    }
    for (at, _) in words(&code, "PermissionSpec") {
        let after = &code[at + "PermissionSpec".len()..];
        if !after.trim_start().starts_with('{') {
            continue;
        }
        let open = at + "PermissionSpec".len() + (after.len() - after.trim_start().len());
        let close = closing(&code, open);
        let body = &code[open + 1..close.min(code.len())];
        let path = code[..at]
            .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == ':');
        let pattern = body.trim_end().ends_with("..") || ends_with_word(path.trim_end(), "let");
        if pattern && let Some((field, _)) = words(body, "granted_to").next() {
            found.push((
                open + 1 + field,
                "granted_to bound from a PermissionSpec".to_owned(),
            ));
        }
    }
    found.sort();
    found
        .into_iter()
        .map(|(at, what)| (line_of(at), what))
        .collect()
}

/// The role keys `una_kernel::roles` names, which a literal may spell.
const ROLE_KEYS: &[&str] = &[
    "guest",
    "unconfirmed",
    "pending",
    "suspended",
    "member",
    "premium",
    "moderator",
    "admin",
];

/// The constants of `una_kernel::roles` that are or hold `admin` or
/// `moderator`.
const ROLE_CONSTANTS: &[&str] = &[
    "ADMIN",
    "MODERATOR",
    "STAFF",
    "ADMIN_ONLY",
    "MEMBERS",
    "ACCOUNTS",
    "EVERYONE",
    "SIGNED_IN",
];

/// The tables that hold member roles granted to accounts and profiles:
/// SQL on them is read for role names.
const GRANT_TABLES: [&str; 2] = ["account_roles", "profile_roles"];

/// The places in `text` that name a staff role, as `(line, what)`, one
/// for each place, so that two on a line count twice. A role is checked
/// in more ways than a reader of tokens can tell apart from naming it
/// (a match guard, a helper, a function returning the name), so every
/// place counts, and the counts in the allowed list take in those that
/// aren't checks:
///
/// - `.is_admin()` and `.is_staff()`;
/// - the constants of `una_kernel::roles` that are or hold `admin` or
///   `moderator` ([`ROLE_CONSTANTS`]), by path (`roles::ADMIN`, through an
///   alias of the module too) or imported from it (each one a `use`
///   imports, a glob import, and each bare use), except as the value of a
///   permission's declaration: `granted_to:` in a `PermissionSpec { .. }`,
///   or an argument of the `permission(..)` closure a module defines to
///   build one, that is itself the argument of `.permission(..)` or
///   `Registrar::permission(..)`;
/// - each literal `"admin"` and `"moderator"`, in any case, outside
///   attributes (`#[..]`);
/// - each use of a name a `const`, `static` or `let` binds to one of those
///   or a list of them, also through a path (`Self::BOSS`, `X::BOSS`);
/// - in SQL that names `account_roles` or `profile_roles`, in any case: `'admin'` and
///   `'moderator'`, and each comparison of a `role` column, on either side
///   of the operator (`role = $1`, `$1 = r.role`, `role::text = $1`,
///   `role IN (..)`, `role = ANY(..)`, `role LIKE $1`).
///
/// Comments aren't read, nor the body of a `#[cfg(test)]` module.
fn role_name_uses(text: &str) -> Vec<(usize, String)> {
    let Lexed { code, literals } = lex(text);
    let (code, tests) = without_test_modules(&code);
    let code = without_attributes(&code);
    let literals = literals
        .into_iter()
        .filter(|(line, _)| !tests.iter().any(|t| t.contains(line)));
    let code = code.as_str();
    let mut found: Vec<Place> = Vec::new();

    for method in [".is_admin()", ".is_staff()"] {
        for (at, _) in code.match_indices(method) {
            place_at(&mut found, code, at, method.to_owned());
        }
    }

    let imports = RoleImports::read(code, &mut found);
    let closure = defines_permission_closure(code);
    let constants = constant_uses(code, &imports, closure, &mut found);

    // Every literal that spells a staff role.
    let mut literals_at = BTreeSet::new();
    for word in ["\"admin\"", "\"moderator\""] {
        for (at, _) in code.match_indices(word) {
            literals_at.insert(at);
            place_at(&mut found, code, at, word.to_owned());
        }
    }

    let bound = role_bindings(code, &constants, &literals_at);
    bound_uses(code, &bound, &imports, closure, &mut found);
    granted_sql(literals, &mut found);

    found.sort();
    found.dedup_by(|a, b| a.1 == b.1);
    found
        .into_iter()
        .map(|(line, _, what)| (line, what))
        .collect()
}

/// A use with where it is, so that each place counts once: an offset in
/// the code, or for SQL the literal's number and an offset in it.
type Place = (usize, (usize, usize), String);

fn place_at(found: &mut Vec<Place>, code: &str, at: usize, what: String) {
    found.push((line_at(code, at), (0, at), what));
}

/// The aliases of `una_kernel::roles` that a file's `use`s make, the
/// constants they import from it, and where each `use` stands.
struct RoleImports {
    modules: Vec<String>,
    imported: Vec<String>,
    statements: Vec<(usize, usize)>,
}

impl RoleImports {
    /// The module's aliases and the constants imported from it.
    fn read(code: &str, found: &mut Vec<Place>) -> Self {
        let mut modules = vec!["roles".to_owned()];
        let mut imported: Vec<String> = Vec::new();
        let mut statements = Vec::new();
        for (start, _) in words(code, "use") {
            let end = code[start..].find(';').map_or(code.len(), |e| start + e);
            statements.push((start, end));
            let statement = &code[start..end];
            let Some((roles_at, _)) = words(statement, "roles").next() else {
                continue;
            };
            let glob = statement[roles_at + "roles".len()..]
                .trim_start()
                .strip_prefix("::")
                .map(str::trim_start)
                .is_some_and(|rest| {
                    rest.starts_with('*')
                        || rest.strip_prefix('{').is_some_and(|group| {
                            group.split([',', '}']).any(|item| item.trim() == "*")
                        })
                });
            if glob {
                place_at(
                    found,
                    code,
                    start,
                    "imports every constant of roles".to_owned(),
                );
                imported.extend(ROLE_CONSTANTS.iter().map(|c| (*c).to_owned()));
            }
            let mut tokens = identifiers(statement).peekable();
            while let Some((offset, token)) = tokens.next() {
                let renamed = if tokens.peek().is_some_and(|(_, t)| *t == "as") {
                    tokens.next();
                    tokens.next().map(|(_, t)| t)
                } else {
                    None
                };
                if token == "roles" {
                    if let Some(alias) = renamed {
                        modules.push(alias.to_owned());
                    }
                } else if ROLE_CONSTANTS.contains(&token) {
                    place_at(
                        found,
                        code,
                        start + offset,
                        format!("imports {token} from roles"),
                    );
                    imported.push(renamed.unwrap_or(token).to_owned());
                }
            }
        }
        Self {
            modules,
            imported,
            statements,
        }
    }

    fn in_use(&self, at: usize) -> bool {
        self.statements.iter().any(|(s, e)| (*s..*e).contains(&at))
    }
}

/// Where a constant of roles is named, in a declaration or not. Those
/// outside a declaration go in `found`.
fn constant_uses(
    code: &str,
    imports: &RoleImports,
    closure: bool,
    found: &mut Vec<Place>,
) -> BTreeSet<usize> {
    let RoleImports {
        modules, imported, ..
    } = imports;
    let mut constants = BTreeSet::new();
    let mut names: Vec<&str> = ROLE_CONSTANTS.to_vec();
    names.extend(imported.iter().map(String::as_str));
    for name in names {
        for (at, _) in words(code, name) {
            if imports.in_use(at) {
                continue;
            }
            let path = code[..at].strip_suffix("::");
            let named = match path {
                Some(before) => {
                    ROLE_CONSTANTS.contains(&name)
                        && modules.iter().any(|m| {
                            before.strip_suffix(m.as_str()).is_some_and(|b| {
                                !b.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                            })
                        })
                }
                None => imported.iter().any(|i| i == name),
            };
            if named {
                constants.insert(at);
                if !in_declaration(code, at, closure) {
                    place_at(found, code, at, format!("roles::{name}"));
                }
            }
        }
    }
    constants
}

/// Names bound to a role name or a list of them, found until no more
/// are: one may be bound to another.
fn role_bindings(
    code: &str,
    constants: &BTreeSet<usize>,
    literals_at: &BTreeSet<usize>,
) -> Vec<Bound> {
    let bytes = code.as_bytes();
    let mut bound: Vec<Bound> = Vec::new();
    loop {
        let mut grew = false;
        for keyword in ["const", "static", "let"] {
            for (at, _) in words(code, keyword) {
                // `'static` is a lifetime.
                if code[..at].ends_with('\'') {
                    continue;
                }
                let Some((name, name_at, value, end)) = binding(code, at + keyword.len()) else {
                    continue;
                };
                if bound.iter().any(|b| b.at == name_at) {
                    continue;
                }
                let roles = Roles {
                    code,
                    constants,
                    literals: literals_at,
                    bound: &bound,
                };
                // What the name is bound to counts where it stands.
                if roles.value(value, end).is_some() {
                    // A `let` is used until the end of the block it is
                    // bound in; a `const` or `static` is an item, which a
                    // path reaches from anywhere in the file.
                    let scope = if keyword == "let" {
                        enclosing(code, at)
                            .filter(|(open, _)| bytes[*open] == b'{')
                            .map_or(code.len(), |(open, _)| closing(code, open))
                    } else {
                        code.len()
                    };
                    bound.push(Bound {
                        name: name.to_owned(),
                        at: name_at,
                        scope,
                    });
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    bound
}

/// Each use of a name bound to a role name, but where it is bound, in a
/// `use`, a declaration, as a field or defining something.
fn bound_uses(
    code: &str,
    bound: &[Bound],
    imports: &RoleImports,
    closure: bool,
    found: &mut Vec<Place>,
) {
    for Bound {
        name,
        at: defined,
        scope,
    } in bound
    {
        for (at, _) in words(code, name) {
            if at == *defined
                || at >= *scope
                || imports.in_use(at)
                || in_declaration(code, at, closure)
            {
                continue;
            }
            let before = &code[..at];
            let after = code[at + name.len()..].trim_start();
            let field = before.trim_end().ends_with('.')
                || (after.starts_with(':') && !after.starts_with("::"));
            let defines = [
                "const", "static", "let", "mut", "fn", "struct", "enum", "mod",
            ]
            .iter()
            .any(|k| ends_with_word(before.trim_end(), k));
            if !field && !defines {
                place_at(found, code, at, format!("{name}, bound to a role name"));
            }
        }
    }
}

/// SQL on the tables of granted roles that names a staff role or
/// compares a role.
fn granted_sql(literals: impl Iterator<Item = (usize, String)>, found: &mut Vec<Place>) {
    for (number, (line, sql)) in literals.enumerate() {
        let sql = sql.to_ascii_lowercase();
        if !GRANT_TABLES.iter().any(|t| sql.contains(t)) {
            continue;
        }
        let at_line = |at: usize| line + sql[..at].matches('\n').count();
        for word in ["'admin'", "'moderator'"] {
            for (at, _) in sql.match_indices(word) {
                found.push((
                    at_line(at),
                    (number + 1, at),
                    format!("{word} in SQL on granted roles"),
                ));
            }
        }
        for (at, _) in words(&sql, "role") {
            if sql_compared(&sql, at) {
                found.push((
                    at_line(at),
                    (number + 1, at),
                    "a role compared in SQL on granted roles".to_owned(),
                ));
            }
        }
    }
}

/// Whether the column `role` at `at` in lowercased `sql` is compared: an
/// operator after it (and its casts) or before it (and its table's name).
fn sql_compared(sql: &str, at: usize) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut after = sql[at + "role".len()..].trim_start();
    while let Some(cast) = after.strip_prefix("::") {
        after = cast.trim_start().trim_start_matches(ident).trim_start();
    }
    let word = after.split(|c: char| !ident(c)).next().unwrap_or("");
    let operator_after = ["=", "<", ">", "!=", "~", "@>", "<@", "&&"]
        .iter()
        .any(|op| after.starts_with(op))
        || ["in", "like", "ilike", "similar", "not", "is", "between"].contains(&word);
    let mut before = sql[..at].trim_end();
    if let Some(table) = before.strip_suffix('.') {
        before = table.trim_end_matches(ident).trim_end();
    }
    let operator_before = ["=", "<", ">", "~", "@>", "<@", "&&"]
        .iter()
        .any(|op| before.ends_with(op))
        || ["any", "all", "in"].iter().any(|w| {
            before
                .strip_suffix('(')
                .is_some_and(|b| ends_with_word(b.trim_end(), w))
        });
    operator_after || operator_before
}

/// The identifiers in `text`, with where each starts.
fn identifiers(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.char_indices()
        .filter(move |(at, c)| ident(*c) && !text[..*at].ends_with(ident))
        .map(move |(at, _)| {
            let len = text[at..]
                .find(|c: char| !ident(c))
                .unwrap_or(text.len() - at);
            (at, &text[at..at + len])
        })
}

/// `code` with each attribute (`#[..]`, `#![..]`) blanked, line for line.
fn without_attributes(code: &str) -> String {
    let mut out = code.to_owned();
    let mut from = 0;
    while let Some(found) = out[from..].find('#') {
        let start = from + found;
        let rest = &out[start + 1..];
        let open = if rest.starts_with('[') {
            start + 1
        } else if rest.starts_with("![") {
            start + 2
        } else {
            from = start + 1;
            continue;
        };
        let close = closing(&out, open).min(out.len() - 1);
        let blanked: String = out[start..=close]
            .chars()
            .map(|c| if c == '\n' { '\n' } else { ' ' })
            .collect();
        out.replace_range(start..=close, &blanked);
        from = start + blanked.len();
    }
    out
}

/// Whether `text` ends with `word` as a whole identifier.
fn ends_with_word(text: &str, word: &str) -> bool {
    text.strip_suffix(word)
        .is_some_and(|b| !b.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
}

/// A name bound to a role name, where it is bound and where the block it
/// is bound in ends.
struct Bound {
    name: String,
    at: usize,
    scope: usize,
}

/// What in `code` is a role name, for telling whether a value or a list
/// is one.
struct Roles<'a> {
    code: &'a str,
    /// Where a constant of `una_kernel::roles` that holds a staff role is
    /// named.
    constants: &'a BTreeSet<usize>,
    /// Where `"admin"` and `"moderator"` are.
    literals: &'a BTreeSet<usize>,
    /// The names bound to role names, and where each is bound.
    bound: &'a [Bound],
}

impl Roles<'_> {
    /// Where the role name the value `code[from..to]` is stands, when it
    /// is one or a list of them: a literal, a constant of roles or a name
    /// bound to one, also as `Some(..)`, `&..`, `.to_owned()` and the like.
    fn value(&self, from: usize, to: usize) -> Option<usize> {
        let (at, base) = self.base(from, to);
        if self.staff(at, base) {
            return Some(at);
        }
        let open = if base.starts_with('[') {
            at
        } else if base.starts_with("vec![") {
            at + "vec!".len()
        } else {
            return None;
        };
        self.list(open).then_some(open)
    }

    /// Whether the array opened at `open` lists nothing but role names,
    /// one of them a staff role.
    fn list(&self, open: usize) -> bool {
        let close = closing(self.code, open);
        let mut staff = false;
        let mut start = open + 1;
        for element in self.code[open + 1..close].split(',') {
            let (at, base) = self.base(start, start + element.len());
            start += element.len() + 1;
            if base.is_empty() {
                continue;
            }
            let key = base
                .strip_prefix('"')
                .and_then(|b| b.strip_suffix('"'))
                .is_some_and(|b| ROLE_KEYS.contains(&b));
            let constant = path_like(base)
                && base.rsplit_once("::").is_some_and(|(module, name)| {
                    module.ends_with("roles")
                        && name.chars().all(|c| c.is_ascii_uppercase() || c == '_')
                });
            if self.staff(at, base) {
                staff = true;
            } else if !key && !constant {
                return false;
            }
        }
        staff
    }

    /// Whether `base`, at `at`, is a staff role's name: `"admin"`,
    /// `"moderator"`, a constant of roles holding one or a name bound to
    /// one.
    fn staff(&self, at: usize, base: &str) -> bool {
        if self.literals.contains(&at) && (base == "\"admin\"" || base == "\"moderator\"") {
            return true;
        }
        if !path_like(base) || base.is_empty() {
            return false;
        }
        let last = base.rfind(':').map_or(0, |i| i + 1);
        self.constants.contains(&(at + last))
            || (last == 0
                && self
                    .bound
                    .iter()
                    .any(|b| b.name == base && (b.at + 1..b.scope).contains(&at)))
    }

    /// `code[from..to]` without what keeps a value as it is, and where
    /// what is left starts.
    fn base(&self, from: usize, to: usize) -> (usize, &str) {
        let whole = &self.code[from..to];
        let mut base = whole.trim();
        loop {
            let was = base;
            if let Some(rest) = base.strip_prefix('&') {
                base = rest.trim_start();
            }
            for suffix in VALUE_SUFFIXES {
                if let Some(rest) = base.strip_suffix(suffix) {
                    base = rest.trim_end();
                }
            }
            for wrapper in VALUE_WRAPPERS {
                if let Some(inner) = base.strip_prefix(wrapper).and_then(|r| r.strip_suffix(')')) {
                    base = inner.trim();
                }
            }
            if base == was {
                let at = from + (base.as_ptr() as usize - whole.as_ptr() as usize);
                return (at, base);
            }
        }
    }
}

/// What a value may be passed through and stay the same value.
const VALUE_SUFFIXES: &[&str] = &[
    ".to_owned()",
    ".to_string()",
    ".into()",
    ".as_str()",
    ".as_ref()",
    ".clone()",
];
const VALUE_WRAPPERS: &[&str] = &["Some(", "String::from(", "Cow::Borrowed(", "Ok("];

/// Whether `text` is a path or a name.
fn path_like(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == ':')
}

/// After `const`, `static` or `let` at `from`: the name bound, where it
/// stands, and where its value starts and ends (the `;` outside brackets).
/// `None` for a pattern (`let (a, b)`, `let Some(x)`) or `const fn`.
fn binding(code: &str, from: usize) -> Option<(&str, usize, usize, usize)> {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut at = from + (code[from..].len() - code[from..].trim_start().len());
    if let Some(rest) = code[at..].strip_prefix("mut ") {
        at += 4 + (rest.len() - rest.trim_start().len());
    }
    let len = code[at..]
        .find(|c: char| !ident(c))
        .unwrap_or(code.len() - at);
    let name = &code[at..at + len];
    if len == 0
        || name.starts_with(|c: char| c.is_ascii_digit())
        || ["fn", "_", "ref"].contains(&name)
    {
        return None;
    }
    if code[at + len..].trim_start().starts_with(['(', '{']) {
        return None;
    }
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    let mut value = None;
    let mut i = at + len;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' if depth == 0 => break,
            b')' | b']' | b'}' => depth -= 1,
            b';' if depth == 0 => break,
            b'=' if depth == 0 && value.is_none() => {
                let next = bytes.get(i + 1).copied();
                let prev = bytes[i - 1];
                if matches!(next, Some(b'=' | b'>')) || matches!(prev, b'!' | b'<' | b'>' | b'=') {
                    i += 2;
                    continue;
                }
                value = Some(i + 1);
            }
            _ => {}
        }
        i += 1;
    }
    Some((name, at, value?, i))
}

/// Whether `code` defines the `permission` closure that modules build a
/// `PermissionSpec` with (`let permission = |key, ..| PermissionSpec {`).
fn defines_permission_closure(code: &str) -> bool {
    code.match_indices("let permission = |").any(|(at, found)| {
        code[at + found.len()..]
            .split_once('|')
            .is_some_and(|(_, body)| body.trim_start().starts_with("PermissionSpec"))
    })
}

/// Where `word` stands in `text` as a whole identifier.
fn words<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = (usize, &'a str)> + 'a {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(word).filter(move |(at, _)| {
        !text[..*at].ends_with(ident) && !text[at + word.len()..].starts_with(ident)
    })
}

/// The innermost bracket open at `at` in `code`, and the identifier just
/// before it (`matches` for `matches!(`).
fn enclosing(code: &str, at: usize) -> Option<(usize, &str)> {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    for open in (0..at).rev() {
        match bytes[open] {
            b')' | b']' | b'}' => depth += 1,
            b'(' | b'[' | b'{' if depth > 0 => depth -= 1,
            b'(' | b'[' | b'{' => {
                let before = code[..open].trim_end().trim_end_matches('!');
                let start = before
                    .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .map_or(0, |i| i + 1);
                return Some((open, &before[start..]));
            }
            _ => {}
        }
    }
    None
}

/// Whether the constant named at `at` is the value of a permission's
/// declaration, and not a part of something else there: of `granted_to:`
/// in `PermissionSpec { .. }`, or an argument of the `permission` closure
/// (when `closure`: the file defines one), either of them the argument of
/// a registration ([`registered`]).
fn in_declaration(code: &str, at: usize, closure: bool) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let start = code[..at]
        .rfind(|c: char| !(ident(c) || c == ':'))
        .map_or(0, |i| i + 1);
    let Some((open, name)) = enclosing(code, start) else {
        return false;
    };
    let before = code[..start].trim_end();
    let after = code[at..].trim_start_matches(ident).trim_start();
    match (code.as_bytes()[open], name) {
        (b'{', "PermissionSpec") => {
            before.ends_with("granted_to:")
                && (after.starts_with(',') || after.starts_with('}'))
                && registered(code, open)
        }
        (b'(', "permission") => {
            closure
                && (before.ends_with(',') || before.ends_with('('))
                && (after.starts_with(',') || after.starts_with(')'))
                && !code[..open]
                    .trim_end()
                    .trim_end_matches(ident)
                    .ends_with('.')
                && registered(code, open)
        }
        _ => false,
    }
}

/// Whether the value whose bracket opens at `open` (`PermissionSpec {`,
/// or the `permission(` closure's call), with the path before it, is the
/// whole argument of `.permission(..)` or `Registrar::permission(.., ..)`.
fn registered(code: &str, open: usize) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let start = code[..open]
        .trim_end()
        .trim_end_matches(|c: char| ident(c) || c == ':')
        .len();
    let close = closing(code, open);
    let Some((call, "permission")) = enclosing(code, start) else {
        return false;
    };
    if code.as_bytes()[call] != b'(' {
        return false;
    }
    let callee = code[..call].trim_end().trim_end_matches(ident);
    let method = callee.trim_end().ends_with('.');
    let function = callee.ends_with("Registrar::");
    let first = code[call + 1..start].trim();
    let whole = (first.is_empty() || (function && first.ends_with(',')))
        && code
            .get(close + 1..)
            .is_some_and(|rest| rest.trim_start().starts_with(')'));
    (method || function) && whole
}

/// The bracket that closes the one at `open`, or the end of `code`.
fn closing(code: &str, open: usize) -> usize {
    let bytes = code.as_bytes();
    let mut depth = 0usize;
    for (at, b) in bytes.iter().enumerate().skip(open) {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
    }
    code.len()
}

/// Rust source with its comments blanked and its string literals emptied,
/// line for line (a literal that spells a role key keeps it), and each
/// literal's text with the line it starts on.
struct Lexed {
    code: String,
    literals: Vec<(usize, String)>,
}

fn lex(text: &str) -> Lexed {
    let chars: Vec<char> = text.chars().collect();
    let mut code = String::with_capacity(text.len());
    let mut literals = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            let end = chars[i..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(chars.len(), |e| i + e);
            i = end;
        } else if c == '/' && next == Some('*') {
            let mut depth = 0;
            let start = i;
            while i < chars.len() {
                if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            blank(&mut code, &mut line, &chars[start..i]);
        } else if starts_string(&chars, i) {
            i = string_literal(&chars, i, &mut code, &mut literals, &mut line);
        } else if c == '\'' {
            // A char literal ('a', '\n', '\''), or a lifetime.
            let len = match next {
                Some('\\') => chars[i + 2..]
                    .iter()
                    .skip(1)
                    .position(|c| *c == '\'')
                    .map(|p| p + 4),
                Some(_) if chars.get(i + 2) == Some(&'\'') => Some(3),
                _ => None,
            };
            match len {
                Some(len) => {
                    code.push_str("' '");
                    i += len;
                }
                None => {
                    code.push(c);
                    i += 1;
                }
            }
        } else {
            if c == '\n' {
                line += 1;
            }
            code.push(c);
            i += 1;
        }
    }
    Lexed { code, literals }
}

/// Keeps the newlines of what is left out, so lines still count.
fn blank(code: &mut String, line: &mut usize, skipped: &[char]) {
    for c in skipped {
        if *c == '\n' {
            code.push('\n');
            *line += 1;
        }
    }
}

/// Whether a string literal starts at `chars[i]`, a raw one too.
fn starts_string(chars: &[char], i: usize) -> bool {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    let c = chars[i];
    let next = chars.get(i + 1).copied();
    c == '"'
        || (c == 'r'
            && !i
                .checked_sub(1)
                .is_some_and(|p| ident(chars[p]) && chars[p] != 'b')
            && matches!(next, Some('"' | '#'))
            && chars[i + 1..]
                .iter()
                .find(|c| **c != '#')
                .is_some_and(|c| *c == '"'))
}

/// Reads the string literal starting at `chars[i]` into `code` (emptied,
/// but for a role key) and `literals`, and answers where it ends.
fn string_literal(
    chars: &[char],
    i: usize,
    code: &mut String,
    literals: &mut Vec<(usize, String)>,
    line: &mut usize,
) -> usize {
    let c = chars[i];
    let start_line = *line;
    let (hashes, body) = if c == 'r' {
        let hashes = chars[i + 1..].iter().take_while(|c| **c == '#').count();
        (Some(hashes), i + 2 + hashes)
    } else {
        (None, i + 1)
    };
    let mut end = body;
    match hashes {
        Some(hashes) => {
            while end < chars.len() {
                if chars[end] == '"'
                    && chars[end + 1..]
                        .iter()
                        .take(hashes)
                        .filter(|c| **c == '#')
                        .count()
                        == hashes
                {
                    break;
                }
                end += 1;
            }
        }
        None => {
            while end < chars.len() && chars[end] != '"' {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
        }
    }
    let end = end.min(chars.len());
    let content: String = chars[body..end].iter().collect();
    code.push('"');
    let key = content.to_ascii_lowercase();
    if ROLE_KEYS.contains(&key.as_str()) {
        code.push_str(&key);
    }
    code.push('"');
    blank(code, line, &chars[body..end]);
    literals.push((start_line, content));
    (end + 1 + hashes.unwrap_or(0)).min(chars.len())
}

/// `code` with each `#[cfg(test)]` module blanked, line for line, and the
/// lines they took; a `mod tests;` declared elsewhere leaves the rest as it
/// is.
fn without_test_modules(code: &str) -> (String, Vec<std::ops::RangeInclusive<usize>>) {
    let mut out = code.to_owned();
    let mut lines = Vec::new();
    let mut from = 0;
    while let Some(found) = out[from..].find("#[cfg(test)]") {
        let start = from + found;
        let mut rest = start + "#[cfg(test)]".len();
        // Other attributes, then the item.
        loop {
            let trimmed = out[rest..].trim_start();
            rest = out.len() - trimmed.len();
            if trimmed.starts_with("#[") {
                rest = closing(&out, rest + 1) + 1;
            } else {
                break;
            }
        }
        let item = out[rest..].trim_start();
        let item = item
            .strip_prefix("pub(crate) ")
            .or_else(|| item.strip_prefix("pub "))
            .unwrap_or(item);
        let module = item.strip_prefix("mod ").is_some_and(|m| {
            let m = m.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_');
            m.trim_start().starts_with('{')
        });
        if module {
            let open = rest + out[rest..].find('{').unwrap();
            let close = closing(&out, open).min(out.len() - 1);
            let blanked: String = out[start..=close]
                .chars()
                .map(|c| if c == '\n' { '\n' } else { ' ' })
                .collect();
            let first = out[..start].matches('\n').count() + 1;
            lines.push(first..=first + blanked.matches('\n').count());
            out.replace_range(start..=close, &blanked);
            from = start + blanked.len();
        } else {
            from = rest;
        }
    }
    (out, lines)
}

/// The `.rs` files under `dir`, leaving out `target` and `tests`
/// directories: what the server is built from.
pub fn source_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n != "target" && n != "tests")
            {
                out.extend(source_files(&path));
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn role_name_faults(
        sources: impl IntoIterator<Item = (String, String)>,
        allowed: &[(&str, usize, &str)],
    ) -> Vec<String> {
        source_faults(sources, allowed, role_name_uses)
    }

    #[test]
    fn a_request_sent_without_a_span_is_seen() {
        let text = "async fn f() {\n    \
             client.get(url)\n        .send()\n        .await?;\n    \
             // client.get(url).send()\n    \
             self.client.execute(request).await?;\n    \
             reqwest::get(url).await?;\n    \
             tx.send(1);\n    say(\".send()\");\n    \
             outbound::send(client.get(url)).await?;\n    \
             sqlx::query(sql).execute(db).await?;\n}\n\
             #[cfg(test)]\nmod tests {\n    fn t() { client.get(url).send(); }\n}\n";
        let lines: Vec<_> = direct_sends(text).into_iter().map(|(at, _)| at).collect();
        assert_eq!(lines, [3, 6, 7]);
    }

    #[test]
    fn a_cursor_only_applied_when_given_is_seen() {
        let text = "fn f() {\n    \
             q(\"WHERE ($2::bigint IS NULL OR id < $2)\");\n    \
             q(\"WHERE ($2::timestamptz IS NULL\n        OR (t, id) > ($2, $3))\");\n    \
             q(\"AND ($1 IS NULL OR (lower(a), -b) < ($1, $2))\");\n    \
             // q(\"$2 IS NULL OR id < $2\");\n    \
             q(\"WHERE id < COALESCE($2::bigint, 9223372036854775807)\");\n    \
             q(\"AND ($1::text IS NULL OR status = $1)\");\n    \
             q(\"AND ($1::date IS NULL OR day >= $1)\");\n    \
             q(\"AND (r.read_id IS NULL OR r.read_id < $1)\");\n}\n\
             #[cfg(test)]\nmod tests {\n    fn t() { q(\"$2 IS NULL OR id < $2\"); }\n}\n";
        let lines: Vec<_> = optional_bounds(text)
            .into_iter()
            .map(|(at, _)| at)
            .collect();
        assert_eq!(lines, [2, 3, 5]);
    }

    #[test]
    fn the_code_shape_guardrail_sees_each_fault() {
        let body = "    x();\n".repeat(LONG_FUNCTION_LINES);
        let text = format!(
            "trait T {{\n    fn declared(&self);\n}}\n\
             fn short() {{ let _ = '{{'; }}\n\
             // fn in_a_comment() {{\n\
             pub(crate) async fn long(f: fn(u8)) -> Result<()> {{\n{body}    \
             let s = \"}}\";\n    a.await.map_err(Error::from)\n        ?;\n    \
             b.map_err(Error::from)\n}}\n\
             #[allow(clippy::too_many_arguments)]\nfn many() {{}}\n\
             #[cfg(test)]\nmod tests {{\n    fn long_test() {{\n{body}    }}\n}}\n"
        );
        assert_eq!(
            long_functions(&text),
            vec![(6, format!("`long` is {} lines", LONG_FUNCTION_LINES + 6))]
        );
        assert_eq!(
            redundant_conversions(&text),
            vec![(
                LONG_FUNCTION_LINES + 8,
                "`.map_err(Error::from)?`".to_owned()
            )]
        );
        assert_eq!(many_argument_allowances(&text).len(), 1);
        let durations = "let a = Duration::from_secs(5);\n\
                         let b = Duration::from_secs(24 * 3_600);\n\
                         let c = Duration::from_millis(1_500);\n\
                         let d = Duration::from_millis(2_000);\n\
                         let e = Duration::from_secs(config.ttl_seconds);\n";
        let lines: Vec<usize> = durations_in_smaller_units(durations)
            .into_iter()
            .map(|(line, _)| line)
            .collect();
        assert_eq!(lines, [2, 4]);
    }

    /// No route is deprecated most of the time, so the check would pass
    /// whatever it did: this one shows it each fault.
    #[test]
    fn the_deprecation_guardrail_sees_each_fault() {
        let marker = |deprecated: &str, sunset: &str| {
            json!({
                "deprecated": deprecated,
                "sunset": sunset,
                "link": "https://example.com/docs/api-changelog#old",
            })
        };
        let doc = json!({ "paths": {
            "/fine": {
                "get": { "deprecated": true, "x-una-deprecation": marker("2026-01-31", "2026-07-31") },
                "post": {},
            },
            "/unmarked": { "get": { "deprecated": true } },
            "/unflagged": { "put": { "x-una-deprecation": marker("2026-01-01", "2027-01-01") } },
            "/hasty": {
                "delete": { "deprecated": true, "x-una-deprecation": marker("2026-01-31", "2026-07-30") },
            },
            "/excused": {
                "patch": { "deprecated": true, "x-una-deprecation": marker("2026-01-01", "2026-02-01") },
            },
            "/undated": {
                "post": { "deprecated": true, "x-una-deprecation": { "sunset": "2027-01-01" } },
            },
        }});
        let checks = Guardrails::from_document(doc);
        let faults = checks.deprecation_faults(&[("PATCH /excused", "a security fix")]);
        let found = |start: &str| faults.iter().filter(|f| f.starts_with(start)).count();
        assert_eq!(faults.len(), 4, "{faults:#?}");
        assert_eq!(
            found("GET /unmarked is deprecated without"),
            1,
            "{faults:#?}"
        );
        assert_eq!(found("PUT /unflagged has"), 1, "{faults:#?}");
        assert_eq!(found("DELETE /hasty is deprecated on"), 1, "{faults:#?}");
        assert_eq!(found("POST /undated: "), 1, "{faults:#?}");
        assert_eq!(
            checks.deprecation_faults(&[]).len(),
            5,
            "nothing is excused unless listed"
        );
    }

    /// Every admin route names its permission today, so the check would
    /// pass whatever it did: this one shows it each fault.
    #[test]
    fn the_permission_guardrail_sees_each_fault() {
        let named = |list: Value| json!({ "x-una-permission": list });
        let doc = json!({ "paths": {
            "/admin/fine": {
                "get": named(json!(["studio.content"])),
                "put": named(json!(["studio", "posts.manage_categories"])),
            },
            "/admin/unnamed": { "post": {} },
            "/admin/empty": { "delete": named(json!([])) },
            "/admin/undeclared": { "patch": named(json!(["studio.nothing"])) },
            "/admin/text": { "get": named(json!("studio.content")) },
            "/admin/members": { "get": named(json!(["posts.manage_categories"])) },
            // A staff route a Studio app calls may name what opens it, by
            // the same rules; one that names nothing isn't checked.
            "/public": {
                "get": named(json!(["studio.content", "posts.manage_categories"])),
                "post": {},
                "put": named(json!(["posts.manage_categories"])),
                "delete": named(json!(["studio.nothing"])),
            },
        }});
        let declared = BTreeSet::from(["studio.content", "posts.manage_categories"]);
        let faults = Guardrails::from_document(doc).permission_faults(&declared);
        let found = |start: &str| faults.iter().filter(|f| f.starts_with(start)).count();
        assert_eq!(faults.len(), 7, "{faults:#?}");
        assert_eq!(
            found("GET /admin/members (?) names no part of Studio"),
            1,
            "{faults:#?}"
        );
        // An undeclared Studio permission is still a part of Studio named.
        assert_eq!(
            found("PATCH /admin/undeclared (?) names no part"),
            0,
            "{faults:#?}"
        );
        assert_eq!(
            found("POST /admin/unnamed (?) names no permission"),
            1,
            "{faults:#?}"
        );
        assert_eq!(
            found("DELETE /admin/empty (?) names an empty list"),
            1,
            "{faults:#?}"
        );
        assert_eq!(
            found("PATCH /admin/undeclared (?) names `studio.nothing`"),
            1,
            "{faults:#?}"
        );
        assert_eq!(found("GET /admin/text (?): "), 1, "{faults:#?}");
        assert_eq!(found("GET /public"), 0, "{faults:#?}");
        assert_eq!(found("POST /public"), 0, "{faults:#?}");
        assert_eq!(
            found("PUT /public (?) names no part of Studio"),
            1,
            "{faults:#?}"
        );
        assert_eq!(
            found("DELETE /public (?) names `studio.nothing`"),
            1,
            "{faults:#?}"
        );
    }

    /// Every repository passes the role-name check most of the time, so
    /// it would pass whatever it did: this one shows it each kind of test
    /// by name, and what it lets through.
    #[test]
    fn the_role_name_guardrail_sees_each_use() {
        // Each line is one use, except the alias (line 16), whose uses
        // count, and the comparison that starts on line 22 and is found on
        // 23.
        let uses = [
            "fn a(roles: &RoleSet) -> bool { roles.is_admin() }",
            "fn b(roles: &RoleSet) -> bool { roles.is_staff() }",
            "const R: &str = una_kernel::roles::ADMIN;",
            "fn c(r: &str) -> bool { r == roles::MODERATOR }",
            "fn d(r: &str) -> bool { r == \"admin\" }",
            "fn e(r: &str) -> bool { \"moderator\" != r }",
            "fn f(v: &[&str]) -> bool { v.contains(&\"admin\") }",
            "fn g(v: &RoleSet) -> bool { roles::STAFF.iter().any(|r| v.contains(r)) }",
            "fn h(v: &RoleSet) -> bool { roles::ADMIN_ONLY.iter().all(|r| v.contains(r)) }",
            "const MODS: &[&str] = &[\"admin\", \"moderator\"];",
            "fn i(r: &str) -> bool { matches!(r, \"admin\" | \"moderator\") }",
            "fn j(r: &str) -> u8 { match r { \"admin\" => 1, _ => 0 } }",
            "fn k(s: &str) -> bool { s.eq(\"admin\") }",
            "fn l(s: &str) -> bool { \"moderator\".eq(s) }",
            "fn m(v: &RoleSet) -> bool { RoleSet::contains(v, \"admin\") }",
            "use una_kernel::roles as r;",
            "fn n(s: &str) -> bool { s == r::ADMIN }",
            "use una_kernel::roles::{ADMIN, MODERATOR as MOD};",
            "fn o(v: &RoleSet) -> bool { v.contains(ADMIN) || v.contains(MOD) }",
            "const SQL: &str = \"SELECT 1 FROM account_roles WHERE role IN ('admin')\";",
            "const BOUND: &str = r#\"SELECT 1 FROM account_roles WHERE role = ANY($2)\"#;",
            "fn p(s: &str) -> bool { s",
            "    == \"admin\" }",
            "granted_to: roles::ADMIN_ONLY,",
        ];
        // None of these names a role.
        let fine = [
            "// roles.is_admin() in a comment",
            "/// `roles::ADMIN` in a doc comment",
            "/* r == \"admin\" */",
            "fn q() -> &'static str { \"roles::ADMIN == x\" }",
            "r.permission(PermissionSpec { key: \"a.b\", granted_to: roles::STAFF, quota: None });",
            "let permission = |key, description, granted_to, quota| PermissionSpec { key, description, granted_to, quota };",
            "r.permission(permission(\"a.c\", \"Does c.\", roles::STAFF, None));",
            "Registrar::permission(r, PermissionSpec { granted_to: roles::STAFF, quota: None });",
            "#[utoipa::path(get, path = \"/admin/x\", tag = \"admin\")]",
            "const GROUPS: &str = \"SELECT 1 FROM group_members WHERE role = 'admin'\";",
            "const HELD: &str = \"SELECT role FROM account_roles WHERE account_id = $1\";",
            "const BY: &str = \"SELECT a.role, count(*) FROM account_roles a GROUP BY a.role\";",
            "const CHAR: char = '\"'; const LIFE: &'static str = \"x\";",
            "#[cfg(test)]",
            "mod declared;",
            "#[cfg(test)]",
            "mod tests {",
            "    fn t(roles: &RoleSet) -> bool { roles.is_admin() || roles::STAFF.len() > 1 }",
            "    mod deeper { fn u() -> bool { \"admin\" == \"x\" } }",
            "    const T: &str = \"SELECT 1 FROM account_roles WHERE role = 'admin'\";",
            "}",
        ];
        // After a test module, the file is read again.
        let after = "fn v(r: &str) -> bool { r == roles::ADMIN }";
        let source = [&uses[..], &fine[..], &[after]].concat().join("\n");
        let found = role_name_uses(&source);
        let mut lines: Vec<usize> = found.iter().map(|(line, _)| *line).collect();
        lines.dedup();
        let mut expected: Vec<usize> = (1..=uses.len()).filter(|l| ![16, 22].contains(l)).collect();
        expected.push(uses.len() + fine.len() + 1);
        assert_eq!(lines, expected, "{found:#?}");

        // A new use in a file allowed some fails too, and so does an entry
        // that allows what isn't there.
        let one = "fn w(r: &str) -> bool { r == roles::ADMIN }".to_owned();
        let sources = || {
            vec![
                ("crates/new/src/lib.rs".to_owned(), one.clone()),
                ("crates/acl/src/lib.rs".to_owned(), one.clone()),
                ("crates/fine/src/lib.rs".to_owned(), "fn ok() {}".to_owned()),
            ]
        };
        let faults = role_name_faults(sources(), &[("crates/acl/src/lib.rs", 1, "defines roles")]);
        assert_eq!(faults, ["crates/new/src/lib.rs:1: roles::ADMIN"]);
        let twice = || vec![("crates/acl/src/lib.rs".to_owned(), format!("{one}\n{one}"))];
        let faults = role_name_faults(twice(), &[("crates/acl/src/lib.rs", 1, "defines roles")]);
        assert_eq!(faults.len(), 3, "{faults:#?}");
        assert!(faults[0].contains("is allowed 1 uses (defines roles) and has 2"));
        // Two uses on one line count twice.
        let both =
            "fn w(r: &str, v: &RoleSet) -> bool { r == roles::ADMIN || v.contains(roles::ADMIN) }";
        let faults = role_name_faults(
            [("crates/acl/src/lib.rs".to_owned(), both.to_owned())],
            &[("crates/acl/src/lib.rs", 1, "defines roles")],
        );
        assert_eq!(faults.len(), 3, "{faults:#?}");
        assert!(faults[0].contains("and has 2"));
        let faults = role_name_faults(
            sources(),
            &[
                ("crates/acl/src/lib.rs", 1, "defines roles"),
                ("crates/new/src/lib.rs", 1, "a reason"),
                ("crates/fine/src/lib.rs", 1, "stale"),
                ("crates/gone/src/lib.rs", 1, "gone"),
            ],
        );
        assert_eq!(faults.len(), 2, "{faults:#?}");
        assert!(faults[0].starts_with("crates/fine/src/lib.rs is allowed"));
        assert!(faults[1].starts_with("crates/gone/src/lib.rs is allowed"));
    }

    /// Other ways of writing the same tests, each read on its own: how many
    /// uses each source has.
    #[test]
    fn the_role_name_guardrail_sees_through_names_and_wrappers() {
        let closure = "let permission = |key, description, granted_to, quota| \
                       PermissionSpec { key, description, granted_to, quota };";
        let cases = [
            // A glob import: the import and the bare use.
            (
                "use una_kernel::roles::*;\nfn a(v: &RoleSet) -> bool { v.contains(ADMIN) }"
                    .to_owned(),
                2,
            ),
            (
                "use una_kernel::roles::{*};\nfn a(r: &str) -> bool { r == STAFF[0] }".to_owned(),
                2,
            ),
            // A name bound to a role name: the binding and each use.
            (
                "const BOSS: &str = \"admin\";\nfn a(r: &str) -> bool { r == BOSS }".to_owned(),
                2,
            ),
            (
                "const ADMIN: &str = \"admin\";\nfn a(v: &RoleSet) -> bool { v.contains(ADMIN) }"
                    .to_owned(),
                2,
            ),
            (
                "const STAFF_ROLE: &str = \"moderator\";\n\
                 fn a(v: &RoleSet) -> bool { v.contains(STAFF_ROLE) || \
                 v.contains(\"admin\".to_owned().as_str()) }"
                    .to_owned(),
                3,
            ),
            (
                "const BOSSES: &[&str] = &[\"admin\", \"member\"];\n\
                 fn a(r: &&str) -> bool { BOSSES.contains(r) }"
                    .to_owned(),
                2,
            ),
            (
                "fn a(r: &str) -> bool { let boss = String::from(\"admin\"); r == boss }"
                    .to_owned(),
                2,
            ),
            // A binding counts in its own block only.
            (
                "fn a() { let r = \"admin\"; }\nfn b(r: &str) -> bool { r.is_empty() }".to_owned(),
                1,
            ),
            // Literals through `Some`, `.to_owned()` and the like.
            (
                "fn a(r: Option<&str>) -> bool { r == Some(\"admin\") }".to_owned(),
                1,
            ),
            (
                "fn a(r: &String) -> bool { \
                 vec![\"admin\".to_owned(), \"moderator\".to_owned()].contains(r) }"
                    .to_owned(),
                2,
            ),
            (
                "fn a(r: &str) -> bool { r.eq_ignore_ascii_case(\"admin\") }".to_owned(),
                1,
            ),
            (
                "fn a(r: &str) -> bool { \"admin\".eq_ignore_ascii_case(r) }".to_owned(),
                1,
            ),
            (
                "fn a(r: &str) -> bool { r.starts_with(\"moderator\") }".to_owned(),
                1,
            ),
            (
                "fn a(r: &str) -> bool { if let \"admin\" = r { true } else { false } }".to_owned(),
                1,
            ),
            (
                "fn a(r: Option<&str>) { let Some(\"admin\") = r else { return }; }".to_owned(),
                1,
            ),
            (
                "fn a(r: &str) -> bool { let mut s = HashSet::new(); \
                 s.insert(\"moderator\"); s.contains(r) }"
                    .to_owned(),
                1,
            ),
            // A declaration is only a declaration's value.
            (
                format!(
                    "{closure}\nfn a(v: &RoleSet) -> bool {{ permission(v.contains(roles::ADMIN)) }}"
                ),
                1,
            ),
            (
                "fn a() -> PermissionSpec { permission(\"a.b\", \"B.\", roles::STAFF, None) }"
                    .to_owned(),
                1,
            ),
            (
                format!("{closure}\nfn a(r: &mut Registrar) {{ r.permission(roles::STAFF) }}"),
                1,
            ),
            (
                "fn a(v: &RoleSet) -> PermissionSpec { PermissionSpec { \
                 granted_to: if v.contains(roles::ADMIN) { &[] } else { &[] } } }"
                    .to_owned(),
                1,
            ),
            // A declaration is only one that is registered.
            (
                format!(
                    "{closure}\nfn a() -> PermissionSpec {{ permission(\"a.b\", \"B.\", roles::STAFF, None) }}"
                ),
                1,
            ),
            (
                "fn a() -> PermissionSpec { PermissionSpec { key: \"a.b\", \
                 granted_to: roles::STAFF, quota: None } }"
                    .to_owned(),
                1,
            ),
            (
                "fn a(r: &str) -> bool { let spec = PermissionSpec { \
                 granted_to: roles::STAFF, quota: None }; spec.granted_to.contains(&r) }"
                    .to_owned(),
                1,
            ),
            (
                "fn a(r: &mut Registrar) { r.permission(wrap(PermissionSpec { \
                 granted_to: roles::STAFF, quota: None })) }"
                    .to_owned(),
                1,
            ),
            // Every literal, whatever is done with it.
            (
                "fn a(r: &str, c: bool) -> u8 { match r { \"admin\" if c => 1, _ => 0 } }"
                    .to_owned(),
                1,
            ),
            (
                "fn a(v: (u8, &str)) -> u8 { match v { (1, \"admin\") => 1, _ => 0 } }".to_owned(),
                1,
            ),
            (
                "fn a(v: &[&str]) -> bool { matches!(v, [\"admin\", ..]) }".to_owned(),
                1,
            ),
            (
                "fn a(v: (&str, u8)) -> bool { if let (\"admin\", _) = v { true } else { false } }"
                    .to_owned(),
                1,
            ),
            (
                "fn a(v: &RoleSet) -> bool { has(v, \"admin\") }".to_owned(),
                1,
            ),
            (
                "fn a(v: &[&str]) -> bool { v.binary_search(&\"admin\").is_ok() }".to_owned(),
                1,
            ),
            (
                "fn a(m: &HashMap<&str, u8>) -> bool { m.get(\"moderator\").is_some() }".to_owned(),
                1,
            ),
            (
                "fn a(m: &mut HashSet<&str>) -> bool { m.remove(\"admin\") }".to_owned(),
                1,
            ),
            (
                "fn staff() -> &'static str { \"admin\" }\n\
                 fn a(r: &str) -> bool { r == staff() }"
                    .to_owned(),
                1,
            ),
            (
                "fn a(r: &str) -> bool { r.eq_ignore_ascii_case(\"ADMIN\") }".to_owned(),
                1,
            ),
            (
                "const RESERVED: &[&str] = &[\"admin\", \"root\"];\n\
                 fn a(h: &str) -> bool { RESERVED.contains(&h) }"
                    .to_owned(),
                1,
            ),
            // Each constant a `use` imports, where it stands.
            ("use una_kernel::roles::{ADMIN, MODERATOR};".to_owned(), 2),
            // A bound name through a path.
            (
                "struct X;\nimpl X { const BOSS: &'static str = \"admin\"; }\n\
                 fn a(r: &str) -> bool { r == X::BOSS }"
                    .to_owned(),
                2,
            ),
            (
                "struct X;\nimpl X { const BOSS: &'static str = \"admin\"; \
                 fn a(r: &str) -> bool { r == Self::BOSS } }"
                    .to_owned(),
                2,
            ),
            // SQL on account_roles, in any case, either side of the operator.
            (
                "const Q: &str = \"SELECT 1 FROM account_roles WHERE role = any($2)\";".to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM account_roles WHERE role in ($2)\";".to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM account_roles r WHERE $2 = r.role\";".to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM account_roles r WHERE r.role::text = $2\";"
                    .to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM account_roles WHERE role LIKE $2\";".to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM account_roles WHERE $2 = ANY(role)\";".to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM ACCOUNT_ROLES WHERE ROLE = 'ADMIN'\";".to_owned(),
                2,
            ),
            // And on profiles' roles.
            (
                "const Q: &str = \"SELECT 1 FROM profile_roles WHERE role = $2\";".to_owned(),
                1,
            ),
            (
                "const Q: &str = \"SELECT 1 FROM Profile_Roles p WHERE p.role IN ('moderator')\";"
                    .to_owned(),
                2,
            ),
            // None of these.
            (
                format!(
                    "{closure}\nfn a(r: &mut Registrar) {{ \
                     r.permission(permission(\"a.b\", \"B.\", roles::STAFF, None)); }}"
                ),
                0,
            ),
            (
                "fn a(r: &mut Registrar) { una_kernel::Registrar::permission(r, \
                 PermissionSpec { granted_to: roles::STAFF, quota: None }); }"
                    .to_owned(),
                0,
            ),
            (
                "const KEY: &str = \"settings\"; fn a() -> &'static str { KEY }".to_owned(),
                0,
            ),
        ];
        for (source, expected) in cases {
            let found = role_name_uses(&source);
            assert_eq!(found.len(), expected, "{source}\n{found:#?}");
        }
    }

    /// A check built on a permission's defaults ignores a site's overrides,
    /// so the defaults are read only where a file is listed.
    #[test]
    fn the_defaults_guardrail_sees_each_read() {
        let cases = [
            (
                "fn a(acl: &Acl, v: &RoleSet) -> bool { \
                 acl.default_holders(\"content.view_any\").iter().any(|r| v.contains(r)) }",
                1,
            ),
            (
                "fn a(acl: &Acl) -> Vec<&'static str> { Acl::default_holders(acl, \"x\") }",
                1,
            ),
            (
                "fn a(acl: &Acl, r: &str) -> bool { \
                 acl.specs().iter().any(|s| s.granted_to.contains(&r)) }",
                1,
            ),
            (
                "fn a(s: PermissionSpec) -> usize { \
                 let PermissionSpec { granted_to, .. } = s; granted_to.len() }",
                1,
            ),
            (
                "fn a(s: &PermissionSpec) -> usize { \
                 match s { PermissionSpec { granted_to, .. } => granted_to.len() } }",
                1,
            ),
            // None of these.
            (
                "pub fn default_holders(&self, p: &str) -> Vec<&'static str> { vec![] }",
                0,
            ),
            (
                "fn a(r: &mut Registrar) { r.permission(PermissionSpec { key: \"a\", \
                 description: \"A.\", granted_to: roles::STAFF, quota: None }); }",
                0,
            ),
            (
                "let permission = |key, description, granted_to, quota| \
                 PermissionSpec { key, description, granted_to, quota };",
                0,
            ),
            (
                "pub struct PermissionSpec { pub granted_to: &'static [&'static str] }",
                0,
            ),
            ("// acl.default_holders(\"x\") in a comment", 0),
            (
                "#[cfg(test)]\nmod tests { fn a(acl: &Acl) { acl.default_holders(\"x\"); } }",
                0,
            ),
        ];
        for (source, expected) in cases {
            let found = default_reads(source);
            assert_eq!(found.len(), expected, "{source}\n{found:#?}");
        }
        let faults = source_faults(
            [(
                "crates/una-content/src/visibility.rs".to_owned(),
                cases[0].0.to_owned(),
            )],
            &[],
            default_reads,
        );
        assert_eq!(
            faults,
            ["crates/una-content/src/visibility.rs:1: default_holders"]
        );
    }

    fn page(operation: &str) -> Value {
        json!({ "operationId": operation, "responses": { "200": { "content": {
            "application/json": { "schema": { "$ref": "#/components/schemas/Page_Thing" } }
        } } } })
    }

    fn array(operation: &str) -> Value {
        json!({ "operationId": operation, "responses": { "200": { "content": {
            "application/json": { "schema": { "type": "array" } }
        } } } })
    }

    /// The budget and short-list checks read the document's shapes, and a
    /// site's run sees only what it added.
    #[test]
    fn the_route_checks_see_lists_and_arrays() {
        let doc = json!({ "paths": {
            "/things": { "get": page("listThings") },
            "/kinds": { "get": array("listKinds") },
            "/things/{id}": { "get": { "operationId": "getThing" } },
        }});
        let checks = Guardrails::from_document(doc.clone());
        assert_eq!(
            checks.paginated_operations(),
            BTreeSet::from(["listThings".to_owned()])
        );
        checks.list_routes_have_budgets(["listThings"]);
        checks.bare_arrays_are_short_lists(&[("listKinds", "compiled in")]);
        let unbudgeted = std::panic::catch_unwind(|| checks.list_routes_have_budgets([]));
        assert!(unbudgeted.is_err(), "a list route without a budget passed");
        let stale =
            std::panic::catch_unwind(|| checks.list_routes_have_budgets(["listThings", "gone"]));
        assert!(stale.is_err(), "a budget for no route passed");
        let long = std::panic::catch_unwind(|| checks.bare_arrays_are_short_lists(&[]));
        assert!(long.is_err(), "an unlisted array passed");

        let only_kinds = Guardrails {
            document: doc,
            checked: Some(BTreeSet::from([("get".to_owned(), "/kinds".to_owned())])),
        };
        assert!(only_kinds.paginated_operations().is_empty());
        only_kinds.list_routes_have_budgets([]);
    }

    /// A module a site adds, with one route.
    struct Extra;

    impl Module for Extra {
        fn manifest(&self) -> una_kernel::Manifest {
            una_kernel::Manifest {
                name: "extra",
                version: "1",
                core: false,
                depends_on: &[],
            }
        }

        fn register(&self, r: &mut una_kernel::Registrar<'_>) {
            r.routes(
                utoipa_axum::router::OpenApiRouter::new().routes(utoipa_axum::routes!(extra_thing)),
            );
        }
    }

    #[utoipa::path(get, path = "/extra", operation_id = "extraThing", tag = "extra",
        security((), ("session" = []), ("bearer" = [])), responses((status = 204)))]
    async fn extra_thing() -> una_kernel::http::ApiResult<()> {
        Ok(())
    }

    #[test]
    fn a_site_checks_only_the_routes_it_adds() {
        let base = crate::core_modules();
        let mut all = base.clone();
        all.push(Arc::new(Extra));
        let checks = Guardrails::added(&all, &base);
        let added: Vec<String> = checks.operations().iter().map(Operation::name).collect();
        assert_eq!(added, ["GET /extra"]);
        assert!(Guardrails::new(&all).operations().len() > added.len());
    }

    #[test]
    fn the_source_checks_see_what_they_look_for() {
        let skipping = "#[derive(Serialize, ToSchema)]\nstruct A {\n    #[serde(skip_serializing_if = \"Option::is_none\")]\n    b: Option<u32>,\n}\n";
        assert_eq!(skipped_options(skipping), [3]);
        // A list may be left out when empty, and a type outside the
        // document may skip what it likes.
        let list = skipping.replace("Option<u32>", "Vec<u32>");
        assert!(skipped_options(&list).is_empty());
        let undocumented = skipping.replace(", ToSchema", "");
        assert!(skipped_options(&undocumented).is_empty());

        let codes = problem_codes(
            "Error::conflict(\"seat_taken\"); Error::forbidden(reason); \
             Error::taken(e, \"slug_taken\"); ApiError::new(StatusCode::GONE, \"gone_for_good\")",
        );
        assert_eq!(codes, ["seat_taken", "slug_taken", "gone_for_good"]);
    }
}

/// What becomes of a row that refers to an account or a profile once that
/// is deleted. The accounts' and profiles' rows stay, so no `ON DELETE` of a
/// foreign key to them does it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Erasure {
    /// Goes, or loses what it says of the person: by which subscriber, job
    /// or trigger.
    By(&'static str),
    /// Goes with its age: by which cron.
    Expires(&'static str),
    /// Stays: why it may.
    Kept(&'static str),
}

use Erasure::{By, Expires, Kept};

const STAFF: Erasure = Kept("who among staff did it, by id: the profile it leads to has no words");
const OTHERS: Erasure = Kept("another member's own row about them, by id");
const CONTENT: Erasure =
    By("social.erase_profile when its owner asked for that; otherwise what they wrote stays");
const MARKS: Erasure = By("social.erase_profile");
const TIES: Erasure = By("graph.forget_profile");
const DELETION: Erasure = By("the deletion itself, and identity.forget_profile for earlier ones");
const ORDERS: Erasure = Kept("the record of a payment");
const AUDIT: Erasure = Expires("acl.prune_audit");

/// Every column of the platform's tables that refers to an account or a
/// profile, and how erasure treats it: [`erasure_is_declared`].
pub const PLATFORM_ERASURE: &[(&str, Erasure)] = &[
    ("account_roles.account_id", By("identity.forget_profile")),
    ("account_roles.granted_by", STAFF),
    (
        "account_storage.account_id",
        Kept("a count of bytes, true while its files are kept"),
    ),
    (
        "account_studio_roles.account_id",
        By("identity.forget_profile"),
    ),
    ("account_studio_roles.granted_by", STAFF),
    ("activities.actor_id", CONTENT),
    (
        "activities.context_id",
        Kept("a group's or profile's feed, whose items' authors decide"),
    ),
    ("activities.owner_id", CONTENT),
    ("admin_audit.account_id", AUDIT),
    ("admin_audit.profile_id", AUDIT),
    ("admin_audit.subject_account_id", AUDIT),
    ("admin_audit.subject_profile_id", AUDIT),
    ("agent_approvals.decided_by", STAFF),
    ("agent_rules.created_by", STAFF),
    ("agent_threads.account_id", By("agents.erase_account")),
    (
        "agents.profile_id",
        Kept("the site's agent, which staff made"),
    ),
    ("app_packs.created_by", STAFF),
    ("app_packs.installed_by", STAFF),
    ("auth_tokens.account_id", Expires("identity.prune_sessions")),
    ("blocks.blocked_id", OTHERS),
    ("blocks.blocker_id", TIES),
    ("config_revisions.created_by", STAFF),
    ("config_revisions.published_by", STAFF),
    ("contact_messages.account_id", By("contact.forget_account")),
    ("content.author_id", CONTENT),
    ("content.context_id", Kept("others' items in it")),
    ("content_defaults.profile_id", By("social.erase_profile")),
    ("content_mentions.profile_id", OTHERS),
    ("content_picks.profile_id", OTHERS),
    (
        "conversation_members.profile_id",
        Kept("the others' conversation"),
    ),
    (
        "conversation_typing.profile_id",
        Kept("when they last typed, with their membership of the conversation"),
    ),
    ("conversations.created_by", Kept("the others' conversation")),
    (
        "conversations.direct_high",
        Kept("the other's conversation"),
    ),
    ("conversations.direct_low", Kept("the other's conversation")),
    (
        "conversations.group_id",
        Kept("a group's, which outlives the account that made it"),
    ),
    ("declared_signals.created_by", STAFF),
    (
        "discussion_reads.profile_id",
        By("discussions.forget_profile"),
    ),
    (
        "discussion_subscriptions.profile_id",
        By("discussions.forget_profile"),
    ),
    ("discussions.last_reply_by", CONTENT),
    ("discussions.resolved_by", STAFF),
    (
        "dismissed_profiles.dismissed_id",
        By("identity.forget_profile"),
    ),
    (
        "dismissed_profiles.profile_id",
        By("identity.forget_profile"),
    ),
    (
        "elevations.account_id",
        Kept("staff's access, part of the audit log's record"),
    ),
    (
        "elevations.profile_id",
        Kept("staff's access, part of the audit log's record"),
    ),
    ("event_attendees.profile_id", By("events.forget_attendee")),
    ("export_deleted.account_id", By("export.forget_account")),
    ("exports.account_id", By("export.forget_account")),
    (
        "external_flows.account_id",
        Expires("identity.prune_sessions"),
    ),
    (
        "external_identities.account_id",
        By("a trigger on accounts"),
    ),
    ("favorites.profile_id", MARKS),
    ("feed_inbox.actor_id", Expires("timeline.trim_inboxes")),
    ("feed_inbox.profile_id", Expires("timeline.trim_inboxes")),
    ("field_unique_values.profile_id", DELETION),
    ("follows.followee_id", TIES),
    ("follows.follower_id", TIES),
    ("friend_requests.from_id", TIES),
    ("friend_requests.to_id", TIES),
    ("friendships.a_id", TIES),
    ("friendships.b_id", TIES),
    ("group_invite_links.created_by", STAFF),
    ("group_members.invited_by", OTHERS),
    ("group_members.profile_id", By("groups.forget_member")),
    (
        "groups.id",
        Kept("a group, which outlives the account that made it"),
    ),
    ("idempotency_keys.profile_id", By("a trigger on accounts")),
    (
        "import_picks.profiles",
        Kept("others' audiences, until the import is over"),
    ),
    ("invite_requests.handled_by", STAFF),
    (
        "invites.inviter_id",
        By("invites.forget_sent, the address; the link goes on letting people in"),
    ),
    (
        "invites.joined_account_id",
        By("invites.forget_joined, the address; the inviter's row stays"),
    ),
    (
        "layout_saved_views.profile_id",
        By("layout.forget_saved_views"),
    ),
    (
        "media.account_id",
        Kept("the files of what they wrote, which goes with it"),
    ),
    (
        "media.owner_id",
        Kept("the files of what they wrote, which goes with it"),
    ),
    ("message_mentions.profile_id", OTHERS),
    ("message_reactions.profile_id", By("messages.erase_profile")),
    ("message_saves.profile_id", By("messages.erase_profile")),
    (
        "messages.author_id",
        By("messages.erase_profile when its owner asked for that; otherwise the others keep them"),
    ),
    ("mutes.muted_id", OTHERS),
    ("mutes.muter_id", TIES),
    (
        "notification_deliveries.recipient_id",
        Expires("notify.prune_deliveries"),
    ),
    ("notification_prefs.profile_id", By("notify.forget_profile")),
    ("notifications.actor_id", OTHERS),
    ("notifications.recipient_id", By("notify.forget_profile")),
    ("payment_orders.account_id", ORDERS),
    ("payment_orders.payee_id", ORDERS),
    ("payment_orders.profile_id", ORDERS),
    ("payment_refunds.by_account", STAFF),
    ("payment_subscriptions.account_id", ORDERS),
    ("payment_subscriptions.profile_id", ORDERS),
    ("permission_usage.account_id", By("identity.forget_profile")),
    ("poll_votes.profile_id", MARKS),
    (
        "post_revisions.editor_id",
        Kept("a revision of an item, which goes with the item"),
    ),
    ("profile_field_values.profile_id", DELETION),
    ("profile_roles.account_id", By("identity.forget_profile")),
    ("profile_roles.granted_by", STAFF),
    ("profile_roles.profile_id", By("identity.forget_profile")),
    (
        "profile_stats.profile_id",
        By("graph.forget_profile, which zeroes them"),
    ),
    // Its tabs, words of its owner's.
    ("profile_tabs.profile_id", By("layout.forget_profile")),
    (
        "profiles.account_id",
        By("identity.forget_profile, its words; the row is what the rest leads to"),
    ),
    ("push_devices.account_id", By("a trigger on sessions")),
    ("reactions.profile_id", MARKS),
    ("recovery_codes.account_id", DELETION),
    ("reports.handled_by", STAFF),
    (
        "reports.reporter_id",
        Kept("moderators' record of a report"),
    ),
    ("role_prices.created_by", STAFF),
    ("role_terms.profile_id", ORDERS),
    ("sessions.account_id", Expires("identity.prune_sessions")),
    (
        "sessions.active_profile_id",
        Expires("identity.prune_sessions"),
    ),
    (
        "spam_fingerprints.author_id",
        Expires("social.prune_spam_fingerprints"),
    ),
    (
        "spam_log.account_id",
        Expires("social.prune_spam_fingerprints"),
    ),
    ("studio_bookmarks.account_id", By("admin.forget_bookmarks")),
    (
        "thread_channel_follows.profile_id",
        By("threads.forget_profile"),
    ),
    (
        "thread_channels.context_id",
        Kept("a group's, which outlives the account that made it"),
    ),
    ("thread_follows.profile_id", By("threads.forget_profile")),
    ("thread_marks.profile_id", By("threads.forget_profile")),
    ("thread_revisions.edited_by", CONTENT),
    ("totp_credentials.account_id", DELETION),
    (
        "type_items.ref_slot_1",
        Kept("another's item that names them, by id"),
    ),
    ("type_manifests.created_by", STAFF),
    ("type_manifests.published_by", STAFF),
    ("view_marks.viewer", Expires("social.prune_view_marks")),
    ("votes.profile_id", MARKS),
    (
        "workspace_active.profile_id",
        Kept("that somebody acted in a month, which is what a workspace is counted by"),
    ),
    (
        "workspace_invitations.accepted_by",
        By("workspaces.forget_member, the address; the workspace keeps that it was taken"),
    ),
    (
        "workspace_invitations.inviter_id",
        By("workspaces.forget_member: one not taken, and the address of one that was"),
    ),
];

/// Accounts and profiles are marked deleted and never removed, so a foreign
/// key's `ON DELETE` to one never runs, and a new table that keeps something
/// of a person would keep it for good. Every column of `pool`'s database
/// that refers to an account or a profile, by a foreign key or by its name,
/// is in [`PLATFORM_ERASURE`] or, for a site's own tables, in `declared`
/// (`table.column` and how erasure treats it).
pub async fn erasure_is_declared(pool: &PgPool, declared: &[(&str, Erasure)]) {
    let columns = person_columns(pool).await;
    let known: HashMap<&str, Erasure> = PLATFORM_ERASURE.iter().chain(declared).copied().collect();
    for (key, how) in &known {
        let (By(why) | Expires(why) | Kept(why)) = how;
        assert!(
            !why.is_empty(),
            "{key} needs a word on how erasure treats it"
        );
    }
    let missing: Vec<&String> = columns
        .iter()
        .filter(|c| !known.contains_key(c.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "these columns refer to an account or a profile, which are never removed when they are deleted, \
         so nothing removes these rows: erase them on `identity.profile_deleted` or \
         `identity.account_deleted` (docs/access-model.md) and say so, or why they stay, in `PLATFORM_ERASURE`:\n{missing:?}"
    );
    let stale = stale(&columns, known.keys().copied());
    assert!(stale.is_empty(), "no such columns any more: {stale:?}");
}

/// Every column of `pool`'s database that refers to an account or a
/// profile, by a foreign key or by its name, as `table.column`.
async fn person_columns(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT t.relname || '.' || a.attname
         FROM pg_class t
         JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum > 0 AND NOT a.attisdropped
         WHERE t.relnamespace = 'public'::regnamespace AND t.relkind IN ('r', 'p')
           AND NOT t.relispartition
           AND (EXISTS (SELECT 1 FROM pg_constraint c
                        WHERE c.conrelid = t.oid AND c.contype = 'f' AND a.attnum = ANY(c.conkey)
                          AND c.confrelid IN ('accounts'::regclass, 'profiles'::regclass))
                OR (a.atttypid IN ('bigint'::regtype, 'bigint[]'::regtype, 'text'::regtype)
                    AND a.attname ~ '(^|_)(account|profile|author|actor|member|viewer|recipient|user|person)(s|_ids?)?$'))
         ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// The declared columns that aren't there though their table is, as after a
/// rename. One whose table is gone needs no entry.
fn stale<'a>(columns: &[String], declared: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let tables: HashSet<&str> = columns.iter().filter_map(|c| c.split('.').next()).collect();
    declared
        .filter(|k| {
            k.split('.').next().is_some_and(|t| tables.contains(t))
                && !columns.iter().any(|c| c == k)
        })
        .collect()
}

/// Which workspace a row is in (`docs/workspaces.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Belongs {
    /// The one in its own `workspace_id`.
    Itself,
    /// That of the profile in this column.
    Profile(&'static str),
    /// That of the item in this column.
    Item(&'static str),
    /// That of the row of another table this column leads to.
    Row(&'static str, &'static str),
    /// None: an account's, whose profiles may be in several.
    Account,
    /// None: the site's, the same for all of them. Says what it is.
    Site(&'static str),
}

use Belongs::{Account, Item, Itself, Profile, Row, Site};

const LAYOUT: Belongs = Site("pages and menus, made in Studio");
const FORMS: Belongs = Site("what a form asks, made in Studio");
const WORDS: Belongs = Site("languages and their words");
const ROLES: Belongs = Site("what each role may do");
const AGENTS: Belongs = Site("what agents may do, set in Studio");
const STUDIO: Belongs = Site("Studio's own");
const QUEUE: Belongs = Site("work waiting for a worker, which no route shows but Studio's");
const SENT: Belongs = Site("marks of what was sent or done, without words");
const IMPORT: Belongs = Site("an import's own records");
const SERVER: Belongs = Site("how the servers run");

/// Every table of the platform, and which workspace its rows are in:
/// [`workspaces_are_declared`].
pub const PLATFORM_WORKSPACES: &[(&str, Belongs)] = &[
    ("account_roles", Account),
    ("account_storage", Account),
    ("account_studio_roles", Account),
    ("accounts", Account),
    ("activities", Profile("actor_id")),
    (
        "admin_audit",
        Site("what staff did, which Studio alone shows"),
    ),
    ("agent_approvals", Row("agent_id", "agents")),
    ("agent_budget_usage", AGENTS),
    ("agent_messages", Row("thread_id", "agent_threads")),
    ("agent_providers", AGENTS),
    ("agent_rules", AGENTS),
    ("agent_runs", Row("agent_id", "agents")),
    ("agent_threads", Row("agent_id", "agents")),
    ("agents", Profile("profile_id")),
    ("albums", Item("id")),
    ("app_packs", STUDIO),
    ("audit_retention_log", STUDIO),
    ("auth_tokens", Account),
    ("blocks", Profile("blocker_id")),
    ("comment_rows_sweep", SERVER),
    ("comments", Item("id")),
    ("config_revisions", STUDIO),
    ("contact_messages", Account),
    ("content", Itself),
    ("content_defaults", Profile("profile_id")),
    ("content_docs", Item("content_id")),
    ("content_links", Item("content_id")),
    ("content_mentions", Item("content_id")),
    ("content_picks", Item("content_id")),
    ("content_search", Item("content_id")),
    ("content_stats", Item("content_id")),
    ("content_tags", Item("content_id")),
    ("conversation_members", Profile("profile_id")),
    ("conversation_typing", Profile("profile_id")),
    ("conversations", Row("id", "conversation_members")),
    ("declared_signals", STUDIO),
    ("discussion_categories", Site("categories, made by staff")),
    ("discussion_reads", Profile("profile_id")),
    ("discussion_subscriptions", Profile("profile_id")),
    ("discussions", Item("id")),
    ("dismissed_profiles", Profile("profile_id")),
    ("elevations", Account),
    ("event_attendees", Profile("profile_id")),
    ("events", Item("id")),
    ("export_deleted", Account),
    ("exports", Account),
    ("external_flows", Account),
    ("external_identities", Account),
    ("favorites", Profile("profile_id")),
    ("feed_inbox", Profile("profile_id")),
    ("feed_posts", Item("id")),
    ("field_defs", FORMS),
    ("field_list_values", FORMS),
    ("field_lists", FORMS),
    ("field_unique_values", Profile("profile_id")),
    ("file_items", Item("id")),
    ("follows", Profile("follower_id")),
    ("friend_requests", Profile("from_id")),
    ("friendships", Profile("a_id")),
    ("group_invite_links", Row("group_id", "groups")),
    ("group_members", Profile("profile_id")),
    ("groups", Profile("id")),
    ("hot_scores", Row("activity_id", "activities")),
    ("i18n_languages", WORDS),
    ("i18n_messages", WORDS),
    ("idempotency_keys", Account),
    ("import_ids", IMPORT),
    ("import_marks", IMPORT),
    ("import_picks", Item("content_id")),
    ("import_runs", IMPORT),
    (
        "invite_requests",
        Site("asked by people with no account, answered in Studio"),
    ),
    ("invites", Profile("inviter_id")),
    ("jobs", QUEUE),
    ("layout_saved_views", Profile("profile_id")),
    (
        "link_previews",
        Site("what a public address shows of itself, whoever posted it"),
    ),
    ("mail_deliveries", SENT),
    ("media", Account),
    ("menu_items", LAYOUT),
    ("menus", LAYOUT),
    ("message_media", Row("message_id", "messages")),
    ("message_mentions", Profile("profile_id")),
    ("message_reactions", Profile("profile_id")),
    ("message_saves", Profile("profile_id")),
    ("message_search", Row("message_id", "messages")),
    ("message_search_backfill", SERVER),
    ("messages", Row("conversation_id", "conversations")),
    ("modules", SERVER),
    ("mutes", Profile("muter_id")),
    ("node_claims", SERVER),
    ("notification_defaults", Site("the site's own defaults")),
    ("notification_deliveries", Profile("recipient_id")),
    ("notification_prefs", Profile("profile_id")),
    ("notifications", Profile("recipient_id")),
    ("outbox", QUEUE),
    ("page_blocks", LAYOUT),
    ("page_sections", LAYOUT),
    ("pages", LAYOUT),
    ("paused_job_kinds", QUEUE),
    ("payment_events", SENT),
    ("payment_orders", Profile("profile_id")),
    ("payment_refunds", Row("order_id", "payment_orders")),
    ("payment_subscriptions", Profile("profile_id")),
    ("permission_usage", Account),
    ("poll_options", Row("poll_id", "polls")),
    ("poll_votes", Profile("profile_id")),
    ("polls", Item("content_id")),
    ("post_categories", Site("categories, made by staff")),
    ("post_revisions", Item("post_id")),
    ("posts", Item("id")),
    ("profile_field_values", Profile("profile_id")),
    ("profile_roles", Profile("profile_id")),
    ("profile_stats", Profile("profile_id")),
    ("profile_tabs", Profile("profile_id")),
    ("profiles", Itself),
    ("push_deliveries", SENT),
    ("push_devices", Account),
    ("rate_limits", SERVER),
    ("reaction_counts", Item("target_id")),
    ("reactions", Profile("profile_id")),
    ("realtime_outbox", QUEUE),
    ("recovery_codes", Account),
    ("reports", Profile("reporter_id")),
    ("retired_handles", Itself),
    ("role_permissions", ROLES),
    ("role_prices", ROLES),
    ("role_terms", Profile("profile_id")),
    ("roles", ROLES),
    ("seed_chunks", IMPORT),
    ("seed_runs", IMPORT),
    ("sessions", Account),
    ("settings", SERVER),
    (
        "sign_in_codes",
        Site("codes mailed to sign in with, for minutes and never shown"),
    ),
    ("site_images", LAYOUT),
    (
        "spam_email_domains",
        Site("addresses nobody registers with"),
    ),
    ("spam_fingerprints", Profile("author_id")),
    (
        "spam_log",
        Site("what the spam check did, which no route shows"),
    ),
    ("studio_apps", STUDIO),
    ("studio_bookmarks", Account),
    ("studio_categories", STUDIO),
    ("studio_role_permissions", STUDIO),
    ("studio_roles", STUDIO),
    ("tags", Site("words; what has one is in `content_tags`")),
    ("thread_channel_follows", Profile("profile_id")),
    ("thread_channels", Profile("context_id")),
    ("thread_follows", Profile("profile_id")),
    ("thread_marks", Profile("profile_id")),
    ("thread_messages", Item("content_id")),
    ("thread_revisions", Item("message_id")),
    ("totp_credentials", Account),
    ("type_items", Item("id")),
    ("type_manifests", STUDIO),
    ("view_marks", Item("content_id")),
    ("votes", Profile("profile_id")),
    ("web_cdn", SERVER),
    ("web_purge_queue", QUEUE),
    ("web_purges_sent", SENT),
    ("workflow_steps", QUEUE),
    ("workflows", QUEUE),
    ("workspace_active", Itself),
    ("workspace_invitations", Itself),
    ("workspace_usage", Itself),
    ("workspace_usage_pending", Itself),
    ("workspaces", Site("the workspaces themselves")),
];

/// Nobody sees what is in another workspace, so a new table says which one
/// its rows are in: every table of `pool`'s database is in
/// [`PLATFORM_WORKSPACES`] or, for a site's own tables, in `declared`, by a
/// column that is there. A route that reads a row checks that workspace
/// against the viewer's, as reading items through `una_content` does, and
/// the isolation test asks every route.
pub async fn workspaces_are_declared(pool: &PgPool, declared: &[(&str, Belongs)]) {
    let rows: Vec<(String, Vec<String>)> = sqlx::query_as(
        "SELECT t.relname::text, array_agg(a.attname::text)
         FROM pg_class t
         JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum > 0 AND NOT a.attisdropped
         WHERE t.relnamespace = 'public'::regnamespace AND t.relkind IN ('r', 'p')
           AND NOT t.relispartition AND t.relname <> '_sqlx_migrations'
         GROUP BY t.relname",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    let tables: HashMap<String, Vec<String>> = rows.into_iter().collect();
    let known: HashMap<&str, Belongs> = PLATFORM_WORKSPACES
        .iter()
        .chain(declared)
        .copied()
        .collect();
    let missing: BTreeSet<&String> = tables
        .keys()
        .filter(|t| !known.contains_key(t.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "these tables don't say which workspace a row of theirs is in: name the column that leads to it in \
         `PLATFORM_WORKSPACES`, or say why it is in none (docs/workspaces.md):\n{missing:?}"
    );
    let mut faults = BTreeSet::new();
    for (table, belongs) in &known {
        // One whose table is gone needs no entry.
        let Some(columns) = tables.get(*table) else {
            continue;
        };
        let (column, leads_to) = match belongs {
            Itself => ("workspace_id", None),
            Profile(column) | Item(column) => (*column, None),
            Row(column, to) => (*column, Some(*to)),
            Account => continue,
            Site(why) => {
                assert!(!why.is_empty(), "{table} needs a word on what it is");
                continue;
            }
        };
        if !columns.iter().any(|c| c == column)
            || leads_to.is_some_and(|to| !tables.contains_key(to))
        {
            faults.insert(format!("{table}: {belongs:?}"));
        }
    }
    assert!(faults.is_empty(), "no such column or table: {faults:?}");
}

/// Where a member's export of their data has the rows a column leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exported {
    /// In this part (`posts` is `posts.json`), by the name of the
    /// `una_identity::export::ExportSource` that makes it.
    In(&'static str),
    /// In none: why the member doesn't get them.
    Out(&'static str),
}

use Exported::{In, Out};

const BY_STAFF: Exported =
    Out("the site's, by whom of the staff; what they did in Studio is in their audit.json");
const ANOTHERS: Exported = Out("another member's row that names them, which is the other's");
const DERIVED: Exported = Out("made from rows that are in it: a feed, a count or a mark");
const SPAM_CHECK: Exported = Out("the spam check's, which saying would help get past");
const SECRETS: Exported = Out("a sign-in or a link under way: secrets, gone within days");
const INVITATIONS: Exported = Out("an invitation, whose address is the invitee's");

/// Every column of the platform's tables that refers to an account or a
/// profile, and the key of every content kind's own table, and where a
/// member's export has them: [`export_is_declared`].
pub const PLATFORM_EXPORT: &[(&str, Exported)] = &[
    ("account_roles.account_id", In("account")),
    ("account_roles.granted_by", BY_STAFF),
    ("account_storage.account_id", DERIVED),
    ("account_studio_roles.account_id", In("account")),
    ("account_studio_roles.granted_by", BY_STAFF),
    ("activities.actor_id", DERIVED),
    ("activities.context_id", DERIVED),
    ("activities.owner_id", DERIVED),
    ("admin_audit.account_id", In("audit")),
    ("admin_audit.profile_id", In("audit")),
    ("admin_audit.subject_account_id", In("audit")),
    ("admin_audit.subject_profile_id", In("audit")),
    ("agent_approvals.decided_by", BY_STAFF),
    ("agent_rules.created_by", BY_STAFF),
    ("agent_threads.account_id", In("agents")),
    (
        "agents.profile_id",
        Out("the site's agent, which staff made"),
    ),
    ("albums.id", In("albums")),
    ("app_packs.created_by", BY_STAFF),
    ("app_packs.installed_by", BY_STAFF),
    ("auth_tokens.account_id", SECRETS),
    (
        "blocks.blocked_id",
        Out("who blocks them, which the app keeps from them too"),
    ),
    ("blocks.blocker_id", In("graph")),
    ("comments.id", In("content")),
    ("config_revisions.created_by", BY_STAFF),
    ("config_revisions.published_by", BY_STAFF),
    ("contact_messages.account_id", In("contact")),
    ("content.author_id", In("content")),
    ("content.context_id", In("content")),
    ("content_defaults.profile_id", In("content")),
    ("content_mentions.profile_id", ANOTHERS),
    ("content_docs.content_id", DERIVED),
    ("content_picks.profile_id", In("content")),
    ("content_search.content_id", DERIVED),
    ("content_stats.content_id", DERIVED),
    ("conversation_members.profile_id", In("messages")),
    (
        "conversation_typing.profile_id",
        Out("a sign to the others that lasts seconds"),
    ),
    (
        "conversations.created_by",
        Out("who opened a conversation; those they are in are in messages.json"),
    ),
    (
        "conversations.direct_high",
        Out("a direct conversation's pair, in messages.json as its members"),
    ),
    (
        "conversations.direct_low",
        Out("a direct conversation's pair, in messages.json as its members"),
    ),
    ("conversations.group_id", In("messages")),
    ("declared_signals.created_by", BY_STAFF),
    ("discussion_reads.profile_id", In("discussions")),
    ("discussion_subscriptions.profile_id", In("discussions")),
    ("discussions.id", In("discussions")),
    ("discussions.last_reply_by", ANOTHERS),
    ("discussions.resolved_by", BY_STAFF),
    ("dismissed_profiles.dismissed_id", In("account")),
    ("dismissed_profiles.profile_id", In("account")),
    ("elevations.account_id", In("account")),
    (
        "elevations.profile_id",
        Out("the profile staff acted as; the elevation is in account.json by its account"),
    ),
    ("event_attendees.profile_id", In("events")),
    ("events.id", In("events")),
    (
        "export_deleted.account_id",
        Out("their exports themselves; asking and downloading are in audit.json"),
    ),
    (
        "exports.account_id",
        Out("their exports themselves; asking and downloading are in audit.json"),
    ),
    ("external_flows.account_id", SECRETS),
    ("external_identities.account_id", In("account")),
    ("favorites.profile_id", In("content")),
    ("feed_posts.id", In("content")),
    ("feed_inbox.actor_id", DERIVED),
    ("feed_inbox.profile_id", DERIVED),
    ("field_unique_values.profile_id", DERIVED),
    ("file_items.id", In("file_items")),
    ("follows.followee_id", In("graph")),
    ("follows.follower_id", In("graph")),
    ("friend_requests.from_id", In("graph")),
    ("friend_requests.to_id", In("graph")),
    ("friendships.a_id", In("graph")),
    ("friendships.b_id", In("graph")),
    (
        "group_invite_links.created_by",
        Out("a group's link, made as one of its admins"),
    ),
    ("group_members.invited_by", In("groups")),
    ("group_members.profile_id", In("groups")),
    (
        "groups.id",
        Out("a group, which is its members'; theirs is their membership"),
    ),
    (
        "idempotency_keys.profile_id",
        Out("answers to their own requests, kept for days so that a retry isn't done twice"),
    ),
    (
        "import_picks.content_id",
        Out("audiences being imported, until the import is over"),
    ),
    (
        "import_picks.profiles",
        Out("audiences being imported, until the import is over"),
    ),
    ("invite_requests.handled_by", BY_STAFF),
    ("invites.inviter_id", INVITATIONS),
    ("invites.joined_account_id", INVITATIONS),
    ("layout_saved_views.profile_id", In("views")),
    ("media.account_id", In("media")),
    ("media.owner_id", In("media")),
    ("message_mentions.profile_id", ANOTHERS),
    ("message_reactions.profile_id", In("messages")),
    ("message_saves.profile_id", In("messages")),
    ("messages.author_id", In("messages")),
    (
        "mutes.muted_id",
        Out("who mutes them, which the app keeps from them too"),
    ),
    ("mutes.muter_id", In("graph")),
    (
        "notification_deliveries.recipient_id",
        Out("that a notification was made once; the notification is in notifications.json"),
    ),
    ("notification_prefs.profile_id", In("notifications")),
    ("notifications.actor_id", In("notifications")),
    ("notifications.recipient_id", In("notifications")),
    ("payment_orders.account_id", In("payments")),
    ("payment_orders.payee_id", Out("who is paid: the site")),
    ("payment_orders.profile_id", In("payments")),
    ("payment_refunds.by_account", BY_STAFF),
    ("payment_subscriptions.account_id", In("payments")),
    ("payment_subscriptions.profile_id", In("payments")),
    (
        "permission_usage.account_id",
        Out("how much of a quota is used, which starts again"),
    ),
    ("poll_votes.profile_id", In("content")),
    ("post_revisions.editor_id", In("posts")),
    ("posts.id", In("posts")),
    ("profile_field_values.profile_id", In("account")),
    ("profile_roles.account_id", In("account")),
    ("profile_roles.granted_by", BY_STAFF),
    ("profile_roles.profile_id", In("account")),
    ("profile_stats.profile_id", DERIVED),
    ("profile_tabs.profile_id", In("views")),
    ("profiles.account_id", In("account")),
    ("push_devices.account_id", In("account")),
    ("reactions.profile_id", In("content")),
    ("recovery_codes.account_id", In("account")),
    ("reports.handled_by", BY_STAFF),
    ("reports.reporter_id", In("content")),
    ("role_prices.created_by", BY_STAFF),
    ("role_terms.profile_id", In("payments")),
    ("sessions.account_id", In("account")),
    (
        "sessions.active_profile_id",
        Out("which of their profiles a session acts as"),
    ),
    ("spam_fingerprints.author_id", SPAM_CHECK),
    ("spam_log.account_id", SPAM_CHECK),
    ("studio_bookmarks.account_id", In("studio")),
    ("thread_channel_follows.profile_id", In("threads")),
    ("thread_channels.context_id", In("threads")),
    ("thread_follows.profile_id", In("threads")),
    ("thread_marks.profile_id", In("threads")),
    ("thread_messages.content_id", In("threads")),
    ("thread_revisions.edited_by", BY_STAFF),
    ("totp_credentials.account_id", In("account")),
    ("type_items.id", In("type_items")),
    ("type_items.ref_slot_1", ANOTHERS),
    ("type_manifests.created_by", BY_STAFF),
    ("type_manifests.published_by", BY_STAFF),
    (
        "view_marks.viewer",
        Out("that they opened an item, kept so that a day counts it once"),
    ),
    ("votes.profile_id", In("content")),
    (
        "workspace_active.profile_id",
        Out("the workspace's count of who acted in it in a month"),
    ),
    ("workspace_invitations.accepted_by", INVITATIONS),
    ("workspace_invitations.inviter_id", INVITATIONS),
];

/// "Download your data" is a copy of what the site holds about a member, so
/// a table that holds something of theirs is in it or is left out on
/// purpose. Every column that [`erasure_is_declared`] looks at, and the key
/// of every table that holds a content kind's items (one that is also a
/// foreign key to `content`), is in [`PLATFORM_EXPORT`] or, for a site's own
/// tables, in `declared` (`table.column` and where the export has it). A
/// part `declared` names is one that the app's modules install; one of the
/// platform's may be of a module the site leaves out.
pub async fn export_is_declared(app: &TestApp, declared: &[(&str, Exported)]) {
    let pool = app.state().db().rw();
    let mut columns = person_columns(pool).await;
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT t.relname || '.' || a.attname
         FROM pg_class t
         JOIN pg_constraint p ON p.conrelid = t.oid AND p.contype = 'p'
         JOIN pg_constraint f ON f.conrelid = t.oid AND f.contype = 'f' AND f.conkey = p.conkey
         JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = p.conkey[1]
         WHERE t.relnamespace = 'public'::regnamespace AND f.confrelid = 'content'::regclass
         ORDER BY 1",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    columns.extend(kinds);
    let known: HashMap<&str, Exported> = PLATFORM_EXPORT.iter().chain(declared).copied().collect();
    let parts: HashSet<&str> = app
        .state()
        .ext::<una_identity::export::ExportSources>()
        .all()
        .iter()
        .map(|source| source.name())
        .collect();
    for (key, whereabouts) in declared {
        match whereabouts {
            In(part) => assert!(
                parts.contains(part),
                "{key} is said to be in {part}.json, which no module makes"
            ),
            Out(why) => assert!(!why.is_empty(), "{key} needs a word on why it is left out"),
        }
    }
    let missing: Vec<&String> = columns
        .iter()
        .filter(|c| !known.contains_key(c.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "these columns lead to what a member wrote, did or chose: put the rows in their export with an \
         `una_identity::export::ExportSource` (docs/web-member-settings.md, \"S3 as built\") and name its \
         part, or say why they are left out, in `PLATFORM_EXPORT`:\n{missing:?}"
    );
    let stale = stale(&columns, known.keys().copied());
    assert!(stale.is_empty(), "no such columns any more: {stale:?}");
}
