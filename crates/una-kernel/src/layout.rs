//! Block and form types modules contribute to server-driven pages.
//!
//! A block type names a GET endpoint and a typed set of parameters; a page
//! stores only the type and the parameters, and the layout module fetches
//! the endpoint to fill the block. UNA stored service-call strings and
//! serialized PHP arrays in its block rows; here nothing in the database
//! names code to run, and parameters are checked against the type when a
//! page is saved.
//!
//! A form type describes a mutation endpoint's request body as JSON Schema
//! plus widget hints, so clients render forms without per-form code.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use utoipa::ToSchema;

/// Parameters a block type takes. `{name}` segments of its endpoint are
/// filled from fields of the same name; the other fields become the query.
pub trait BlockParams: Serialize + DeserializeOwned + ToSchema + 'static {}

impl<T: Serialize + DeserializeOwned + ToSchema + 'static> BlockParams for T {}

/// Parameters for blocks that list something and take only a page size.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ListParams {
    /// Items in the first page.
    pub limit: Option<u32>,
}

/// Parameters for blocks that show one item, usually taken from the
/// page's `{id}`.
#[derive(Debug, Clone, Serialize, serde::Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemParams {
    pub id: una_core::Id,
}

/// Parameters for blocks that list something belonging to one item.
#[derive(Debug, Clone, Serialize, serde::Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemListParams {
    pub id: una_core::Id,
    /// Items in the first page.
    pub limit: Option<u32>,
}

/// Parameters for blocks that take none.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NoParams {}

#[derive(Clone)]
pub struct BlockSpec {
    /// Unique, prefixed with the module name: `timeline.public`.
    pub kind: &'static str,
    pub description: &'static str,
    /// A GET route under `/api/v1`, for example `/profiles/{id}/timeline`.
    pub endpoint: &'static str,
    /// The endpoint returns a `Page`, and clients fetch more with `cursor`.
    pub paged: bool,
    pub(crate) module: &'static str,
    schema: fn() -> Value,
    normalize: fn(Value) -> Result<Value, String>,
}

impl BlockSpec {
    pub fn new<P: BlockParams>(
        kind: &'static str,
        description: &'static str,
        endpoint: &'static str,
        paged: bool,
    ) -> Self {
        Self {
            kind,
            description,
            endpoint,
            paged,
            module: "",
            schema: schema_of::<P>,
            normalize: |value| {
                let params: P = serde_json::from_value(value).map_err(|e| e.to_string())?;
                serde_json::to_value(params).map_err(|e| e.to_string())
            },
        }
    }

    pub fn module(&self) -> &'static str {
        self.module
    }

    /// JSON Schema of the parameters, with the types it refers to in `$defs`.
    pub fn schema(&self) -> Value {
        (self.schema)()
    }

    /// The parameters as the type reads them, or why they don't fit.
    pub fn normalize(&self, params: Value) -> Result<Value, String> {
        (self.normalize)(params)
    }
}

impl std::fmt::Debug for BlockSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BlockSpec")
            .field("kind", &self.kind)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum FormMethod {
    Post,
    Put,
    Patch,
}

/// How a client should render one field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Widget {
    Text,
    Textarea,
    /// Sanitized HTML.
    RichText,
    Email,
    Password,
    Number,
    Toggle,
    DateTime,
    /// One choice; `options` names the endpoint listing them when they
    /// aren't an enum in the schema.
    Select,
    /// Upload ids, from `POST /uploads`.
    Media,
    /// A group the viewer may post into; `options` names the endpoint
    /// listing the viewer's groups, each with `viewer.can_post`.
    Context,
    /// A poll: a question and its answers.
    Poll,
    Hidden,
}

/// A link drawn with a field, at the end of its label's line (UNA's
/// "Forgot password?" by the sign-in form's Password).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct FieldLink {
    /// The catalog key of its words.
    pub label_key: &'static str,
    /// A page of this site it leads to, such as `/forgot-password`.
    pub path: &'static str,
}

/// A line of words with links drawn with a form: the notice under it, in
/// its block's footer (the terms a visitor agrees to by signing in), or the
/// line to the other form ("Don't have an account? Sign up"). A catalog key
/// and the links its `{name}` arguments stand for; no markup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct FormNotice {
    /// The catalog key of the message, such as "By logging in, you agree
    /// to the {terms} and {privacy}."
    pub key: &'static str,
    /// The links its arguments stand for, by argument name.
    pub links: &'static [NoticeLink],
}

/// A link in a form's notice, drawn where the message has `{name}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct NoticeLink {
    /// The argument it fills.
    pub name: &'static str,
    /// A page of this site.
    pub path: &'static str,
    /// The catalog key of the link's words.
    pub label_key: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct FieldHint {
    pub field: &'static str,
    pub widget: Widget,
    /// A GET path of the API, relative to its server (`/api/v1`), listing
    /// the choices.
    pub options: Option<&'static str>,
    /// Where an edit form's value comes from in the item, when it isn't the
    /// field's own name (see [`FormSpec::source`]).
    #[serde(skip)]
    pub from: Option<&'static str>,
    /// For `media` fields, what may be uploaded: `image`, `video`, `image,video`
    /// or `any`. Absent: images (and videos when the field takes several).
    pub accept: Option<&'static str>,
    /// A link drawn on the field's label line.
    pub link: Option<FieldLink>,
}

impl FieldHint {
    pub const fn new(field: &'static str, widget: Widget) -> Self {
        Self {
            field,
            widget,
            options: None,
            from: None,
            accept: None,
            link: None,
        }
    }

    pub const fn select(field: &'static str, options: &'static str) -> Self {
        Self {
            field,
            widget: Widget::Select,
            options: Some(options),
            from: None,
            accept: None,
            link: None,
        }
    }

    /// The endpoint listing the field's choices.
    pub const fn options(mut self, endpoint: &'static str) -> Self {
        self.options = Some(endpoint);
        self
    }

    /// What a `media` field takes (see [`FieldHint::accept`]).
    pub const fn accept(mut self, kinds: &'static str) -> Self {
        self.accept = Some(kinds);
        self
    }

    /// A link on the field's label line: its words' catalog key and the
    /// page it leads to (see [`FieldHint::link`]).
    pub const fn link(mut self, label_key: &'static str, path: &'static str) -> Self {
        self.link = Some(FieldLink { label_key, path });
        self
    }

    /// Prefills the field from the item's `key` instead of its own name.
    pub const fn from(mut self, key: &'static str) -> Self {
        self.from = Some(key);
        self
    }
}

#[derive(Clone)]
pub struct FormSpec {
    /// Unique, prefixed with the module name: `posts.new`.
    pub name: &'static str,
    pub description: &'static str,
    pub method: FormMethod,
    /// The route under `/api/v1` it submits to; `{id}` is the edited item.
    pub action: &'static str,
    /// Clients hide the form from viewers without it.
    pub permission: Option<&'static str>,
    /// Fields in display order with their widgets. Fields left out render
    /// from their schema.
    pub fields: &'static [FieldHint],
    /// For edit forms: the GET route under `/api/v1` of the edited item,
    /// with `{id}`. Values are prefilled from it by field name; `x_id`
    /// also reads `x.id`, `x_ids` reads the ids in `x`.
    pub source: Option<&'static str>,
    /// Words drawn under the form, in its block's footer (see [`FormNotice`]).
    pub notice: Option<FormNotice>,
    /// The line to the other form, under this one: sign-in's "Don't have an
    /// account? Sign up". Read it with [`FormSpec::switch_for`], which asks
    /// [`FormSpec::switch_when`]'s test.
    pub switch: Option<FormNotice>,
    switch_when: Option<fn(&crate::AppState) -> bool>,
    pub(crate) module: &'static str,
    schema: fn() -> Value,
}

impl FormSpec {
    pub fn new<B: ToSchema + 'static>(
        name: &'static str,
        description: &'static str,
        method: FormMethod,
        action: &'static str,
        permission: Option<&'static str>,
        fields: &'static [FieldHint],
    ) -> Self {
        Self {
            name,
            description,
            method,
            action,
            permission,
            fields,
            source: None,
            notice: None,
            switch: None,
            switch_when: None,
            module: "",
            schema: schema_of::<B>,
        }
    }

    /// Prefills the form from the item at `route` (see [`FormSpec::source`]).
    pub fn source(mut self, route: &'static str) -> Self {
        self.source = Some(route);
        self
    }

    /// Words under the form, such as the terms signing in agrees to.
    pub fn notice(mut self, key: &'static str, links: &'static [NoticeLink]) -> Self {
        self.notice = Some(FormNotice { key, links });
        self
    }

    /// The line to the other form, such as sign-in's "Don't have an
    /// account? {sign_up}".
    pub fn switch(mut self, key: &'static str, links: &'static [NoticeLink]) -> Self {
        self.switch = Some(FormNotice { key, links });
        self
    }

    /// Shows the line to the other form only while `shown` says so, such as
    /// sign-in's line to sign up while the site lets people register.
    pub fn switch_when(mut self, shown: fn(&crate::AppState) -> bool) -> Self {
        self.switch_when = Some(shown);
        self
    }

    /// The line to the other form as `state` shows it now: `None` when the
    /// form has none, or its [`FormSpec::switch_when`] test says no.
    pub fn switch_for(&self, state: &crate::AppState) -> Option<FormNotice> {
        self.switch
            .filter(|_| self.switch_when.is_none_or(|shown| shown(state)))
    }

    pub fn module(&self) -> &'static str {
        self.module
    }

    /// JSON Schema of the request body, with the types it refers to in `$defs`.
    pub fn schema(&self) -> Value {
        (self.schema)()
    }
}

impl std::fmt::Debug for FormSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormSpec")
            .field("name", &self.name)
            .finish()
    }
}

/// A self-contained JSON Schema for `T`: OpenAPI component references
/// point into `$defs`.
fn schema_of<T: ToSchema>() -> Value {
    let mut deps = Vec::new();
    T::schemas(&mut deps);
    let mut root = serde_json::to_value(T::schema()).unwrap_or(Value::Null);
    let defs: serde_json::Map<String, Value> = deps
        .into_iter()
        .map(|(name, schema)| (name, serde_json::to_value(schema).unwrap_or(Value::Null)))
        .collect();
    if let Value::Object(map) = &mut root
        && !defs.is_empty()
    {
        map.insert("$defs".into(), Value::Object(defs));
    }
    rewrite_refs(&mut root);
    root
}

fn rewrite_refs(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, v) in map.iter_mut() {
                if key == "$ref"
                    && let Value::String(target) = v
                    && let Some(name) = target.strip_prefix("#/components/schemas/")
                {
                    *target = format!("#/$defs/{name}");
                } else {
                    rewrite_refs(v);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(rewrite_refs),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize, serde::Deserialize, ToSchema)]
    struct Inner {
        n: u32,
    }

    #[derive(Serialize, serde::Deserialize, ToSchema)]
    struct Outer {
        inner: Inner,
        limit: Option<u32>,
    }

    #[test]
    fn schemas_are_self_contained() {
        let schema = schema_of::<Outer>();
        assert_eq!(
            schema["properties"]["inner"]["$ref"], "#/$defs/Inner",
            "{schema}"
        );
        assert!(schema["$defs"]["Inner"]["properties"]["n"].is_object());
    }

    #[test]
    fn normalizing_checks_types() {
        let spec = BlockSpec::new::<ListParams>("x.list", "", "/x", true);
        assert_eq!(
            spec.normalize(serde_json::json!({ "limit": 5 })).unwrap(),
            serde_json::json!({ "limit": 5 })
        );
        assert!(
            spec.normalize(serde_json::json!({ "limit": "many" }))
                .is_err()
        );
        assert!(spec.normalize(serde_json::json!({ "other": 1 })).is_err());
    }
}
