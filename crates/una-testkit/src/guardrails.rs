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
//! - [`role_names_are_not_checked`]: checks ask for a permission, never
//!   for a role by name.
//!
//! A site checks only the operations its modules add, with
//! [`Guardrails::added`]: the platform's are checked where they are written,
//! with the budgets and exceptions kept there.
//!
//! Each check panics with everything it found wrong, as an assertion does.

use std::collections::BTreeSet;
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

/// An API document and which of its operations the checks look at.
pub struct Guardrails {
    document: Value,
    /// `(method, path)` of the operations checked; `None` for all of them.
    checked: Option<BTreeSet<(String, String)>>,
}

/// One operation of the document.
struct Operation<'a> {
    method: &'a str,
    path: &'a str,
    body: &'a Value,
}

impl Operation<'_> {
    fn id(&self) -> &str {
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

    fn operations(&self) -> Vec<Operation<'_>> {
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
/// `dirs` (relative to `root`) for the role tests of [`role_name_uses`],
/// and fails for one in a file `allowed` doesn't list, and for an entry of
/// `allowed` that allows nothing. An entry is a file, or a directory ending
/// in `/`, relative to `root`, with the reason it may name roles.
pub fn role_names_are_not_checked(root: &Path, dirs: &[&str], allowed: &[(&str, &str)]) {
    let sources = dirs
        .iter()
        .flat_map(|dir| source_files(&root.join(dir)))
        .map(|file| {
            let relative = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            (relative, std::fs::read_to_string(&file).unwrap())
        });
    let faults = role_name_faults(sources, allowed);
    assert!(
        faults.is_empty(),
        "check a declared permission (`Acl::allows`) instead of a role by name, \
         or list the file with its reason:\n{}",
        faults.join("\n")
    );
}

/// What [`role_names_are_not_checked`] finds in `sources`, as
/// `(path relative to the root, text)`.
fn role_name_faults(
    sources: impl IntoIterator<Item = (String, String)>,
    allowed: &[(&str, &str)],
) -> Vec<String> {
    let covers = |entry: &str, path: &str| {
        path == entry || (entry.ends_with('/') && path.starts_with(entry))
    };
    let mut used = BTreeSet::new();
    let mut faults = Vec::new();
    for (path, text) in sources {
        let uses = role_name_uses(&text);
        if uses.is_empty() {
            continue;
        }
        if let Some((entry, _)) = allowed.iter().find(|(entry, _)| covers(entry, &path)) {
            used.insert(*entry);
            continue;
        }
        for (line, what) in uses {
            faults.push(format!("{path}:{line}: {what}"));
        }
    }
    for (entry, reason) in allowed {
        if !used.contains(entry) {
            faults.push(format!(
                "{entry} is allowed to name roles ({reason}) and names none: take it off the list"
            ));
        }
    }
    faults
}

/// The lines of `text` that test a role by name, with what they use:
/// `.is_admin()` or `.is_staff()`, the constants for `admin` and
/// `moderator` in `una_kernel::roles` (`roles::ADMIN_ONLY` and the like are
/// sets for declarations, not tests), and the literals `"admin"` and
/// `"moderator"` compared with `==`, `!=` or `contains`. Comment lines and
/// a trailing `#[cfg(test)]` module aren't read, nor is SQL, whose `'admin'`
/// is a group's role.
fn role_name_uses(text: &str) -> Vec<(usize, String)> {
    let words = ["admin", "moderator"];
    let methods: Vec<String> = ["admin", "staff"]
        .iter()
        .map(|w| format!(".is_{w}()"))
        .collect();
    let constants: Vec<String> = words
        .iter()
        .map(|w| format!("roles::{}", w.to_uppercase()))
        .collect();
    let literals: Vec<String> = words.iter().map(|w| format!("\"{w}\"")).collect();
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        if trimmed == "#[cfg(test)]"
            && lines
                .get(at + 1)
                .is_some_and(|next| next.trim_start().starts_with("mod "))
        {
            break;
        }
        if trimmed.starts_with("//") {
            continue;
        }
        for method in &methods {
            if line.contains(method.as_str()) {
                found.push((at + 1, method.clone()));
            }
        }
        for constant in &constants {
            let named = line.match_indices(constant.as_str()).any(|(i, _)| {
                !line[i + constant.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            });
            if named {
                found.push((at + 1, constant.clone()));
            }
        }
        for literal in &literals {
            let compared = line.match_indices(literal.as_str()).any(|(i, _)| {
                let before = line[..i].trim_end();
                let after = line[i + literal.len()..].trim_start();
                ["==", "!=", "contains(", "contains(&"]
                    .iter()
                    .any(|op| before.ends_with(op))
                    || after.starts_with("==")
                    || after.starts_with("!=")
            });
            if compared {
                found.push((at + 1, format!("{literal} compared")));
            }
        }
    }
    found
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

    /// Every repository passes the role-name check most of the time, so
    /// it would pass whatever it did: this one shows it each kind of test
    /// by name, and what it lets through.
    #[test]
    fn the_role_name_guardrail_sees_each_use() {
        let source = [
            "fn a(roles: &RoleSet) -> bool { roles.is_admin() }",
            "fn b(roles: &RoleSet) -> bool { roles.is_staff() }",
            "const R: &str = una_kernel::roles::ADMIN;",
            "fn c(r: &str) -> bool { r == roles::MODERATOR }",
            "fn d(r: &str) -> bool { r == \"admin\" }",
            "fn e(r: &str) -> bool { \"moderator\" != r }",
            "fn f(v: &[&str]) -> bool { v.contains(&\"admin\") }",
            // Not tests by name:
            "// roles.is_admin() in a comment",
            "/// `roles::ADMIN` in a doc comment",
            "granted_to: roles::ADMIN_ONLY,",
            "granted_to: roles::STAFF,",
            "const RESERVED: &[&str] = &[\"admin\", \"moderator\"];",
            "const SQL: &str = \"SELECT 1 FROM group_members WHERE role = 'admin'\";",
            "#[cfg(test)]",
            "mod tests {",
            "    fn g(roles: &RoleSet) -> bool { roles.is_admin() }",
            "}",
        ]
        .join("\n");
        let uses = role_name_uses(&source);
        let lines: Vec<usize> = uses.iter().map(|(line, _)| *line).collect();
        assert_eq!(lines, [1, 2, 3, 4, 5, 6, 7], "{uses:#?}");

        let sources = || {
            vec![
                ("crates/new/src/lib.rs".to_owned(), source.clone()),
                ("crates/acl/src/lib.rs".to_owned(), source.clone()),
                ("crates/fine/src/lib.rs".to_owned(), "fn ok() {}".to_owned()),
            ]
        };
        let faults = role_name_faults(sources(), &[("crates/acl/", "defines roles")]);
        assert_eq!(faults.len(), 7, "{faults:#?}");
        assert!(
            faults
                .iter()
                .all(|f| f.starts_with("crates/new/src/lib.rs:")),
            "{faults:#?}"
        );
        let faults = role_name_faults(
            sources(),
            &[
                ("crates/acl/", "defines roles"),
                ("crates/new/src/lib.rs", "a reason"),
                ("crates/fine/src/lib.rs", "stale"),
            ],
        );
        assert_eq!(faults.len(), 1, "{faults:#?}");
        assert!(faults[0].starts_with("crates/fine/src/lib.rs is allowed"));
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
