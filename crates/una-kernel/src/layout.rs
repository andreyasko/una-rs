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

use std::borrow::Cow;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use una_core::Id;
use utoipa::ToSchema;

use crate::AppState;

/// Whether the layout may have a page for guests at a path, answered from
/// memory: `false` only where there is none, one that isn't for guests
/// being as absent as one that never was. The layout module's extension,
/// for whoever answers a path without resolving it.
#[derive(Clone, Copy)]
pub struct GuestPages(pub fn(&AppState, &str) -> bool);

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
    /// The list this block filters, when it is one's facet.
    pub facet: Option<Facet>,
    /// The params the page's address may set when the block lets it
    /// (`url_overrides`): its view options, such as `sort`, `category` and
    /// `featured`, never what makes a list another list (`when`).
    pub address: &'static [&'static str],
    /// The endpoint takes `q`, the words its items must have, and the page's
    /// `?q=` searches the list when the block lets the address change it.
    pub searchable: bool,
    /// The list a view block's item is one of (`posts.list` for
    /// `posts.view`): an item's page leads back to where that list lives.
    pub item_of: Option<&'static str>,
    /// The parts of a view block's item with an address each under its page
    /// (`/events/{id}/attendees`), which the page's tabs lead to. The layout
    /// answers one it has no page for with the item's page, naming the part.
    pub sections: &'static [&'static str],
    schema: fn() -> Value,
    normalize: fn(Value) -> Result<Value, String>,
}

/// A block that filters a list rather than being read on its own, as the
/// discussions' categories filter their list: its links set `param` on the
/// page it's on when that page shows the list, and go to `home` otherwise.
#[derive(Debug, Clone, Copy)]
pub struct Facet {
    /// The kind of the list it filters: `discussions.list`.
    pub list: &'static str,
    /// The page that shows that list: `/discussions`.
    pub home: &'static str,
    /// The catalog's words for the list with no value chosen ("All
    /// discussions"). With them the list beside this block is titled by
    /// what the block has chosen; without, it keeps its own title.
    pub all: Option<&'static str>,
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
            facet: None,
            address: &[],
            searchable: false,
            item_of: None,
            sections: &[],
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

    /// Declares the block a facet of `list`, whose own page is `home`.
    pub fn facet_of(mut self, list: &'static str, home: &'static str) -> Self {
        self.facet = Some(Facet {
            list,
            home,
            all: None,
        });
        self
    }

    /// Titles the facet's list by what is chosen, and by `key` when nothing
    /// is; after [`Self::facet_of`].
    pub fn facet_all(mut self, key: &'static str) -> Self {
        if let Some(facet) = &mut self.facet {
            facet.all = Some(key);
        }
        self
    }

    /// Names the params the page's address may set, when the block lets it.
    pub fn address_params(mut self, names: &'static [&'static str]) -> Self {
        self.address = names;
        self
    }

    /// Lets the page's `?q=` search the list, when the block lets the
    /// address change it. Not one of [`Self::address_params`]: words typed
    /// into a list are never part of a view of it, nor a block's setting.
    pub fn searchable(mut self) -> Self {
        self.searchable = true;
        self
    }

    /// Declares the block a view of one item of `list`.
    pub fn item_of(mut self, list: &'static str) -> Self {
        self.item_of = Some(list);
        self
    }

    /// Gives a view block's item addresses for its parts ([`Self::sections`]).
    pub fn sections(mut self, names: &'static [&'static str]) -> Self {
        self.sections = names;
        self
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
    /// A day, without a time: `YYYY-MM-DD`.
    Date,
    /// One choice; `options` names the endpoint listing them when they
    /// aren't an enum in the schema.
    Select,
    /// One choice, drawn as buttons or radio buttons rather than a list.
    Radio,
    /// Some of the choices, from a list: an array of them.
    MultiSelect,
    /// Some of the choices, each a checkbox: an array of them.
    Checkboxes,
    /// Two numbers, `{ "min": …, "max": … }`, each within the schema's bounds.
    Range,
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

/// One choice of a field whose hint lists its choices, as the field's
/// list words it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FormChoice {
    pub value: String,
    /// The catalog key of its words.
    pub label_key: String,
}

/// Who may see a field's value, chosen with the field: the value's
/// `audience` (UNA's per-field privacy). An edit form's current choice is
/// in `values` under `<field>.audience`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct AudienceHint {
    /// What a value has unless its owner chooses otherwise.
    pub default: String,
    /// What may be chosen, each worded by the catalog's `form.audience.<value>`.
    pub choices: Vec<String>,
}

/// A field sent as one entry of an array of the body, rather than as a
/// property of its own: `{ "field": name, "value": { "type": value_type, … },
/// "audience": … }` in `list` (a profile's `fields`). The value object is
/// the field's value as its widget holds it, under `value`, or `values` for
/// a multi-choice field, `min` and `max` for a range and `value_html` for
/// rich text; `null` clears it. A write's problems with it are under
/// `<list>.<name>` (and `<list>.<name>.audience`), whatever the property's
/// name: a client puts them on the shown field whose entry that is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FieldEntry {
    /// The body's array the entry goes in.
    pub list: String,
    /// What the entry names the field by.
    pub name: String,
    /// The `type` its value is tagged with.
    pub value_type: String,
}

/// Shows a field only while another field of the form has a value, and
/// sends it only then: a new profile's fields depend on its kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct FieldCondition {
    pub field: String,
    pub equals: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FieldHint {
    #[schema(value_type = String)]
    pub field: Cow<'static, str>,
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
    /// The catalog key of the field's label, for a field the site defined
    /// (`form.fields.<name>`); its help line is under `<label_key>.help`.
    /// `null`: the form's own words (`form.<form>.<field>`).
    pub label_key: Option<String>,
    /// A value must be given while the field is shown. In a new item's form,
    /// fields without a condition are also in the schema's `required`; an
    /// edit's body requires nothing, so there it says the field can be
    /// changed and not emptied.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    /// The choices, in order, with their words, for a field whose choices
    /// come with the form.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<FormChoice>,
    /// The field's value has an audience the viewer may choose.
    pub audience: Option<AudienceHint>,
    /// Sent as an entry of one of the body's arrays (see [`FieldEntry`]).
    pub entry: Option<FieldEntry>,
    /// Shown only while another field has a value.
    pub when: Option<FieldCondition>,
}

impl FieldHint {
    pub const fn new(field: &'static str, widget: Widget) -> Self {
        Self {
            field: Cow::Borrowed(field),
            widget,
            options: None,
            from: None,
            accept: None,
            link: None,
            label_key: None,
            required: false,
            choices: Vec::new(),
            audience: None,
            entry: None,
            when: None,
        }
    }

    /// A field a module adds to a form when it is served, named at runtime.
    pub fn named(field: String, widget: Widget) -> Self {
        Self {
            field: Cow::Owned(field),
            ..Self::new("", widget)
        }
    }

    pub const fn select(field: &'static str, options: &'static str) -> Self {
        Self::new(field, Widget::Select).options(options)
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

    /// The field can't be left empty (see [`FieldHint::required`]): for an
    /// edit's, whose body leaves out what doesn't change.
    pub const fn required(mut self) -> Self {
        self.required = true;
        self
    }

    /// Prefills the field from the item's `key` instead of its own name.
    pub const fn from(mut self, key: &'static str) -> Self {
        self.from = Some(key);
        self
    }
}

/// Who asks for a form, and what it edits, for the modules that add
/// fields to it ([`FormExtension`]).
#[derive(Debug, Clone, Copy)]
pub struct FormRequest<'a> {
    /// The form's name.
    pub form: &'a str,
    /// The roles the viewer acts with.
    pub roles: &'a [String],
    /// The viewer's account; `None` for a guest.
    pub account: Option<Id>,
    /// The profile the viewer acts as, when they have one.
    pub acting: Option<Id>,
    /// The viewer's session, for what opens only under an elevation on it
    /// (a sensitive permission's values); `None` for a guest.
    pub session: Option<Id>,
    /// The edited item, when the form was asked for with one the viewer
    /// may edit, as its `source` answered it.
    pub item: Option<(Id, &'a Value)>,
}

/// What a module adds to another module's form when it is served.
#[derive(Debug, Default)]
pub struct FormAdditions {
    /// Properties of the schema, by name, in display order.
    pub properties: Vec<(String, Value)>,
    /// Of those, the ones the schema requires.
    pub required: Vec<String>,
    /// Their hints, in display order, after the form's own.
    pub hints: Vec<FieldHint>,
    /// The edited item's values of them, by property name; an audience
    /// chosen with a field is under `<field>.audience`.
    pub values: Map<String, Value>,
}

/// Adds fields to a form at the moment it is served, for fields that are
/// data rather than code (a site's profile fields). Registered with
/// `Registrar::extend_form`; the module that owns the form's endpoint
/// takes what they send.
pub trait FormExtension: Send + Sync + 'static {
    fn extend<'a>(
        &'a self,
        state: &'a AppState,
        request: FormRequest<'a>,
    ) -> BoxFuture<'a, una_core::Result<FormAdditions>>;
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
    /// also reads `x.id`, `x_media_id` too, `x_ids` reads the ids in `x`,
    /// and who an item with the audience `selected` is for comes from its
    /// `selected`.
    pub source: Option<&'static str>,
    /// Fields the item being edited has no say in, given the item: the form
    /// is served without them (see [`FormSpec::without`]).
    without: Option<fn(&Value) -> &'static [&'static str]>,
    /// Words drawn under the form, in its block's footer (see [`FormNotice`]).
    pub notice: Option<FormNotice>,
    /// The line to the other form, under this one: sign-in's "Don't have an
    /// account? Sign up". Read it with [`FormSpec::switch_for`], which asks
    /// [`FormSpec::switch_when`]'s test.
    pub switch: Option<FormNotice>,
    switch_when: Option<fn(&crate::AppState) -> bool>,
    pub(crate) module: &'static str,
    /// Modules adding fields when it is served, each with its name.
    pub(crate) extensions: Vec<(&'static str, Arc<dyn FormExtension>)>,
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
            without: None,
            notice: None,
            switch: None,
            switch_when: None,
            module: "",
            extensions: Vec::new(),
            schema: schema_of::<B>,
        }
    }

    /// Prefills the form from the item at `route` (see [`FormSpec::source`]).
    pub fn source(mut self, route: &'static str) -> Self {
        self.source = Some(route);
        self
    }

    /// Leaves out the fields `fixed` names for an item, which its endpoint
    /// would refuse: an album's photo has its album's audience.
    pub fn without(mut self, fixed: fn(&Value) -> &'static [&'static str]) -> Self {
        self.without = Some(fixed);
        self
    }

    /// The fields the form of `item` is served without.
    pub fn left_out(&self, item: &Value) -> &'static [&'static str] {
        self.without.map_or(&[], |fixed| fixed(item))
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

    /// The modules that add fields to it when it is served, by module name
    /// (see [`FormExtension`]).
    pub fn extensions(&self) -> impl Iterator<Item = (&'static str, &Arc<dyn FormExtension>)> {
        self.extensions.iter().map(|(module, ext)| (*module, ext))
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
/// point into `$defs`. Block parameters, forms and settings groups are
/// described this way, since a type they refer to needn't be in the API
/// document.
pub(crate) fn schema_of<T: ToSchema>() -> Value {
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
