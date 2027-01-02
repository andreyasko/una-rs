//! Asks every route for what is in another workspace (`docs/workspaces.md`):
//! [`Guardrails::workspaces_are_apart`]. What belongs to a workspace comes
//! from the tables ([`PLATFORM_WORKSPACES`]), and the routes, with what each
//! takes, from the document, so a new table or route is asked about without
//! being named here.

use std::collections::{BTreeMap, BTreeSet};

use axum::http::{Method, StatusCode};
use futures::StreamExt;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::guardrails::{Belongs, Guardrails, PLATFORM_WORKSPACES};
use crate::{Auth, TestApp};

/// An id nobody has.
const NOTHING: &str = "1203897410298712064";

/// What is in a workspace, as somebody of another one could ask for it.
#[derive(Debug, Clone)]
pub struct Holdings {
    /// The id of everything in it, and of its people's accounts: no answer
    /// names one.
    pub ids: BTreeSet<String>,
    /// One id of each kind of thing, by what it is, to ask routes for.
    pub asked: BTreeMap<String, String>,
    /// Words that only it has, such as a handle and a tag: asked for by name,
    /// and in no answer as a value of its own.
    pub words: Vec<String>,
    /// Pages of what is in it, as the web app's addresses are.
    pub paths: Vec<String>,
}

impl Holdings {
    /// Everything there is now, which is in the one workspace there is.
    pub async fn of_everything(
        pool: &PgPool,
        declared: &[(&str, Belongs)],
        words: &[&str],
        paths: &[String],
    ) -> Self {
        let mut ids = BTreeSet::new();
        let mut asked = BTreeMap::new();
        let with_ids: BTreeSet<String> = sqlx::query_scalar(
            "SELECT table_name::text FROM information_schema.columns
             WHERE table_schema = 'public' AND column_name = 'id' AND data_type = 'bigint'",
        )
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .collect();
        for (table, belongs) in PLATFORM_WORKSPACES.iter().chain(declared) {
            if !with_ids.contains(*table) || matches!(belongs, Belongs::Site(_)) {
                continue;
            }
            // Ids of a kind each: what an item is decides which routes show it.
            let kind = match *table {
                "content" | "profiles" | "media" => "kind::text",
                _ => "''",
            };
            let rows: Vec<(i64, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "SELECT id, {kind} FROM {table} ORDER BY id"
            )))
            .fetch_all(pool)
            .await
            .unwrap();
            for (id, kind) in rows {
                let id = id.to_string();
                asked
                    .entry(format!("{table} {kind}").trim().to_owned())
                    .or_insert_with(|| id.clone());
                ids.insert(id);
            }
        }
        // One asked for under several names is asked for once.
        let mut once = BTreeSet::new();
        asked.retain(|_, id| once.insert(id.clone()));
        Self {
            ids,
            asked,
            words: words.iter().map(|w| (*w).to_owned()).collect(),
            paths: paths.to_vec(),
        }
    }

    /// What of it `answer` has: an id or a word, as a value of its own or
    /// within an address.
    fn shown(&self, answer: &str) -> BTreeSet<String> {
        let digits = answer
            .split(|c: char| !c.is_ascii_digit())
            .filter(|n| n.len() > 9 && self.ids.contains(*n))
            .map(str::to_owned);
        let words = self
            .words
            .iter()
            .filter(|w| answer.contains(&format!("\"{w}\"")))
            .cloned();
        digits.chain(words).collect()
    }

    /// Every row that has one of its ids, as `table: row`: what somebody of
    /// another workspace can't change, nor add to.
    pub async fn rows(&self, pool: &PgPool) -> BTreeSet<String> {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT relname::text FROM pg_class
             WHERE relnamespace = 'public'::regnamespace AND relkind IN ('r', 'p')
               AND NOT relispartition",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        let ids: Vec<String> = self.ids.iter().cloned().collect();
        let mut found = BTreeSet::new();
        for table in tables {
            let rows: Vec<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
                "SELECT '{table}: ' || line FROM (SELECT t::text AS line FROM {table} t) rows
                 WHERE regexp_split_to_array(line, '\\D+') && $1::text[]"
            )))
            .bind(&ids)
            .fetch_all(pool)
            .await
            .unwrap();
            found.extend(rows);
        }
        found
    }
}

/// A request a route takes, naming something of another workspace.
struct Asking {
    method: Method,
    name: String,
    uri: String,
    body: Option<Value>,
    /// What of theirs it names: an id, a word or a page.
    named: String,
}

impl Asking {
    /// The same of what nobody has.
    fn of_nothing(&self) -> Self {
        let absent = if self.named.starts_with('/') {
            let page = self.named.rsplit_once('/').map_or("", |(page, _)| page);
            format!("{page}/{NOTHING}")
        } else if self.named.bytes().all(|b| b.is_ascii_digit()) {
            NOTHING.to_owned()
        } else {
            self.named.replace(|c: char| c.is_ascii_alphabetic(), "q")
        };
        let body = self.body.as_ref().map(|b| {
            let named = b.to_string().replace(&self.named, &absent);
            serde_json::from_str(&named).unwrap()
        });
        Self {
            method: self.method.clone(),
            name: self.name.clone(),
            uri: self.uri.replace(&self.named, &absent),
            body,
            named: absent,
        }
    }

    fn said(&self) -> String {
        let body = self.body.as_ref().map(Value::to_string);
        format!("{} {} {}", self.name, self.uri, body.unwrap_or_default())
    }
}

impl Guardrails {
    /// No route tells `viewer`, who is in another workspace, anything of
    /// what `theirs` has, whether they ask for it or not: a request that
    /// names something of theirs is answered as one that names nothing.
    /// With `changing` that is asked of the routes that change something,
    /// which don't change it nor tie anything to it, and otherwise of those
    /// that read. Studio's routes (`/admin/`) are the site's, over every
    /// workspace, and aren't asked.
    ///
    /// # Panics
    /// With every request that did.
    pub async fn workspaces_are_apart(
        &self,
        app: &TestApp,
        pool: &PgPool,
        theirs: &Holdings,
        viewer: &Auth,
        changing: bool,
    ) {
        let before = theirs.rows(pool).await;
        let told = self.telling(app, pool, theirs, viewer, changing).await;
        let told: Vec<&String> = told.values().flatten().collect();
        assert!(
            told.is_empty(),
            "these routes told somebody of another workspace:\n{told:#?}"
        );
        let after = theirs.rows(pool).await;
        let changed: Vec<&String> = before.symmetric_difference(&after).collect();
        assert!(
            changed.is_empty(),
            "somebody of another workspace changed or added what names theirs:\n{changed:#?}"
        );
    }

    /// What the requests of [`Self::workspaces_are_apart`] tell `viewer`, by
    /// operation, with an empty list for one that tells nothing. Asked as
    /// somebody who is in the workspace, it says which operations those
    /// requests do reach.
    pub async fn telling(
        &self,
        app: &TestApp,
        pool: &PgPool,
        theirs: &Holdings,
        viewer: &Auth,
        changing: bool,
    ) -> BTreeMap<String, Vec<String>> {
        // A limit reached would answer before what is asked about does.
        for sql in [
            "CREATE OR REPLACE FUNCTION test_unlimited() RETURNS trigger LANGUAGE plpgsql
             AS $$ BEGIN NEW.hits = 1; RETURN NEW; END $$",
            "CREATE OR REPLACE TRIGGER test_unlimited BEFORE INSERT OR UPDATE ON rate_limits
             FOR EACH ROW EXECUTE FUNCTION test_unlimited()",
        ] {
            sqlx::query(sql).execute(pool).await.unwrap();
        }
        let asking = self.asking(theirs, changing);
        let mut told: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut replies = futures::stream::iter(&asking)
            .map(|ask| async move {
                let missing = ask.of_nothing();
                let nothing = app
                    .call(ask.method.clone(), &missing.uri, viewer, missing.body)
                    .await;
                let body = ask.body.clone();
                let reply = app.call(ask.method.clone(), &ask.uri, viewer, body).await;
                (ask, reply, nothing)
            })
            .buffered(8);
        while let Some((ask, reply, nothing)) = replies.next().await {
            let told = told.entry(ask.name.clone()).or_default();
            assert!(
                reply.status != StatusCode::INTERNAL_SERVER_ERROR,
                "{}: {}",
                ask.said(),
                reply.body
            );
            // Saying back what was asked for tells nothing.
            let mut shown = theirs.shown(&reply.body.to_string());
            shown.retain(|s| !ask.named.contains(s.as_str()));
            if !shown.is_empty() {
                told.push(format!("{}: {shown:?}", ask.said()));
            }
            let (code, without) = (&reply.body["code"], &nothing.body["code"]);
            // The first to come has what is left of a limit.
            let limit = *code == "profile_limit" || *without == "profile_limit";
            if !limit && (reply.status, code) != (nothing.status, without) {
                told.push(format!(
                    "{}: {} {code}, and of nothing {} {without}",
                    ask.said(),
                    reply.status,
                    nothing.status,
                ));
            }
        }
        told
    }

    /// Every request that names something of `theirs`, and every list asked
    /// for without.
    fn asking(&self, theirs: &Holdings, changing: bool) -> Vec<Asking> {
        let server = self.document()["servers"][0]["url"]
            .as_str()
            .expect("the document names its server")
            .to_owned();
        let mut asking: BTreeMap<(String, String, String), Asking> = BTreeMap::new();
        let mut add = |rails: &Self, named: &str, field: Option<&str>| {
            for operation in rails.operations() {
                let method: Method = operation.method.to_uppercase().parse().unwrap();
                if operation.path.starts_with("/admin/") || (method != Method::GET) != changing {
                    continue;
                }
                let mut uri = format!("{server}{}", rails.example_path(&operation));
                let mut body = (method != Method::GET).then(|| rails.example_body(&operation));
                // An optional part that names something, asked one at a time.
                if field.is_some_and(|field| {
                    !rails.name_optional(&operation, field, &mut uri, &mut body)
                }) {
                    continue;
                }
                let text = body.as_ref().map(Value::to_string).unwrap_or_default();
                // A write that names nothing of theirs has nothing to refuse.
                if changing && !uri.contains(named) && !text.contains(named) {
                    continue;
                }
                let key = (operation.method.to_owned(), uri.clone(), text);
                asking.entry(key).or_insert_with(|| Asking {
                    method,
                    name: operation.id().to_owned(),
                    uri,
                    body,
                    named: named.to_owned(),
                });
            }
        };
        let fields = self.fields_naming_something();
        for id in theirs.asked.values() {
            let rails = self.saying(id, "Words");
            add(&rails, id, None);
            for field in &fields {
                add(&rails, id, Some(field));
            }
        }
        // Somebody writes what they like: a page's address in a text of
        // theirs is no tie to it.
        let pages = theirs.paths.iter().filter(|_| !changing);
        for word in theirs.words.iter().chain(pages) {
            let rails = self.saying(NOTHING, word);
            add(&rails, word, None);
            for field in ["q", "path", "text", "body_html"] {
                add(&rails, word, Some(field));
            }
        }
        let mut asking: Vec<Asking> = asking.into_values().collect();
        // What takes things away comes last: what is gone answers nothing.
        asking.sort_by_key(|a| a.method == Method::DELETE);
        asking
    }

    /// The same checks with `id` for every id an example has and `word` for
    /// every text.
    fn saying(&self, id: &str, word: &str) -> Self {
        let mut document = self.document().clone();
        document["components"]["schemas"]["Id"]["example"] = json!(id);
        fn put(value: &mut Value, word: &str) {
            match value {
                Value::Object(fields) => {
                    if fields.get("type").is_some_and(|t| {
                        *t == "string" || t.as_array().is_some_and(|t| t.contains(&json!("string")))
                    }) && !["enum", "format", "example", "pattern"]
                        .iter()
                        .any(|k| fields.contains_key(*k))
                    {
                        fields.insert("type".into(), json!("string"));
                        fields.insert("example".into(), json!(word));
                    }
                    fields.values_mut().for_each(|v| put(v, word));
                }
                Value::Array(items) => items.iter_mut().for_each(|v| put(v, word)),
                _ => {}
            }
        }
        put(&mut document, word);
        self.with_document(document)
    }

    /// The names of the query parameters and the fields of bodies that take
    /// an id, or a list of them.
    fn fields_naming_something(&self) -> BTreeSet<String> {
        fn takes_id(schema: &Value) -> bool {
            schema["$ref"] == "#/components/schemas/Id"
                || ["oneOf", "anyOf", "allOf"]
                    .iter()
                    .filter_map(|k| schema[*k].as_array())
                    .flatten()
                    .any(takes_id)
                || (schema["items"].is_object() && takes_id(&schema["items"]))
        }
        let mut names = BTreeSet::new();
        for operation in self.operations() {
            for p in operation.body["parameters"]
                .as_array()
                .into_iter()
                .flatten()
            {
                if p["in"] == "query" && takes_id(&p["schema"]) {
                    names.extend(p["name"].as_str().map(str::to_owned));
                }
            }
            let body = self.body_schema(&operation);
            for (name, schema) in body["properties"].as_object().into_iter().flatten() {
                if takes_id(schema) {
                    names.insert(name.clone());
                }
            }
        }
        names
    }
}
