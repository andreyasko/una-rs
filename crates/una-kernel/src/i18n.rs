//! Message catalogs.
//!
//! Modules ship flat JSON objects of `key → message` per locale. Messages
//! take named arguments written `{name}`; `{{` is a literal brace. Lookups
//! fall back from `en-gb` to `en` to the default locale, then to the key.
//!
//! A site changes the wording with overrides, rows of `i18n_messages`
//! (UNA's Polyglot). Within a locale an override replaces the built-in
//! message; the fallbacks are as before, so an override for `en` also
//! answers for `en-gb` unless `en-gb` has a message of its own. Servers
//! keep the overrides in memory: triggers on the table announce each
//! change and the listener reads it again (`listener`), so lookups never
//! touch the database and every path that writes the table reaches every
//! server.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Context, bail};
use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::FieldError;
use una_db::Db;

pub const DEFAULT_LOCALE: &str = "en";

/// Longest override, in characters. The longest built-in message (an
/// email's body) is well under it.
pub const MAX_MESSAGE_CHARS: usize = 10_000;
/// Longest key an override may have, in bytes.
pub const MAX_KEY_LEN: usize = 200;
/// Longest argument name, in bytes.
const MAX_ARGUMENT_LEN: usize = 64;

type Catalogs = HashMap<String, Arc<HashMap<String, String>>>;

#[derive(Debug, Default)]
pub struct I18n {
    default_locale: String,
    builtin: HashMap<String, HashMap<String, String>>,
    /// The site's overrides by locale, as `i18n_messages` has them.
    overrides: ArcSwap<Catalogs>,
    /// Held from a reload's read to its store, so a reload that read the
    /// table earlier can't replace what a later one stored.
    reloading: tokio::sync::Mutex<()>,
}

/// Who wrote an override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MessageSource {
    /// An admin, through the API.
    Admin,
    /// The importer, from UNA's language strings.
    Import,
}

impl MessageSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Import => "import",
        }
    }

    /// The column's value; an unknown one (from a newer server) reads as
    /// the importer's, which claims nothing about who wrote it.
    pub fn from_column(value: &str) -> Self {
        match value {
            "admin" => Self::Admin,
            _ => Self::Import,
        }
    }
}

impl I18n {
    pub(crate) fn new(
        default_locale: &str,
        sources: &[(&'static str, &'static str)],
    ) -> anyhow::Result<Self> {
        let mut builtin: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (locale, json) in sources {
            let messages: HashMap<String, String> = serde_json::from_str(json)
                .with_context(|| format!("invalid translations for locale `{locale}`"))?;
            let catalog = builtin.entry(normalize(locale)).or_default();
            for (key, message) in messages {
                if catalog.contains_key(&key) {
                    bail!("message key `{key}` is defined twice for locale `{locale}`");
                }
                catalog.insert(key, message);
            }
        }
        Ok(Self {
            default_locale: normalize(default_locale),
            builtin,
            ..Self::default()
        })
    }

    pub fn translate(&self, locale: &str, key: &str, args: &[(&str, &str)]) -> String {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        let template = self
            .fallbacks(&locale)
            .find_map(|l| {
                overrides
                    .get(l)
                    .and_then(|c| c.get(key))
                    .or_else(|| self.builtin.get(l).and_then(|c| c.get(key)))
            })
            .map_or(key, String::as_str);
        interpolate(template, args)
    }

    /// Every message for `locale`, with fallbacks and overrides filled in.
    pub fn catalog(&self, locale: &str) -> BTreeMap<String, String> {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        let chain: Vec<&str> = self.fallbacks(&locale).collect();
        let mut merged = BTreeMap::new();
        for l in chain.iter().rev() {
            if let Some(catalog) = self.builtin.get(*l) {
                merged.extend(catalog.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            if let Some(catalog) = overrides.get(*l) {
                merged.extend(catalog.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        merged
    }

    /// What `key` says in `locale` as written, overrides and fallbacks
    /// applied and its arguments left as `{name}`; `None` when nothing
    /// defines it, where [`I18n::translate`] would answer the key.
    pub fn message(&self, locale: &str, key: &str) -> Option<String> {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        self.fallbacks(&locale).find_map(|l| {
            overrides
                .get(l)
                .and_then(|c| c.get(key))
                .or_else(|| self.builtin.get(l).and_then(|c| c.get(key)))
                .cloned()
        })
    }

    /// Checks an override of a label its caller vouches for, such as a
    /// custom profile field's, which no built-in catalog need define: the
    /// locale is one the site serves, and the message is 1 to `max_chars`
    /// characters with every `{` doubled (a label takes no arguments).
    /// Answers the locale as it's stored; problems are under `path`.
    pub fn check_label(
        &self,
        path: &str,
        locale: &str,
        message: &str,
        max_chars: usize,
    ) -> Result<String, Vec<FieldError>> {
        let normalized = normalize(locale);
        let problem = if !well_formed_locale(&normalized) {
            Some((
                "invalid_locale",
                "A BCP 47 language tag, for example `en` or `pt-BR`.".to_owned(),
            ))
        } else if !self.has_locale(&normalized) {
            Some((
                "unserved_locale",
                "The site has no messages in that language.".to_owned(),
            ))
        } else if message.trim().is_empty() {
            Some(("required", "Write the text.".to_owned()))
        } else if message.chars().count() > max_chars.min(MAX_MESSAGE_CHARS) {
            Some(("too_long", format!("At most {max_chars} characters.")))
        } else if !arguments(message).is_some_and(|used| used.is_empty()) {
            Some((
                "invalid_placeholder",
                "A label takes no arguments: write a literal brace as `{{`.".to_owned(),
            ))
        } else {
            None
        };
        match problem {
            Some((code, text)) => Err(vec![FieldError::new(path, code, text)]),
            None => Ok(normalized),
        }
    }

    /// The message the binary ships for `key` in `locale`, fallbacks
    /// applied: what the key says without overrides.
    pub fn builtin_message(&self, locale: &str, key: &str) -> Option<&str> {
        let locale = normalize(locale);
        self.fallbacks(&locale)
            .find_map(|l| self.builtin.get(l).and_then(|c| c.get(key)))
            .map(String::as_str)
    }

    /// The locales the site serves: the catalogs' default one and every
    /// locale a built-in catalog has, sorted, with `first` (the site's own
    /// default language, `site.default_locale`) at the front when it is one
    /// of them, else the catalogs' default. Only the built-in catalogs
    /// count, as in [`I18n::has_locale`].
    pub fn locales(&self, first: &str) -> Vec<String> {
        let mut locales: Vec<String> = self
            .builtin
            .keys()
            .filter(|l| **l != self.default_locale)
            .cloned()
            .collect();
        locales.sort();
        locales.insert(0, self.default_locale.clone());
        let first = normalize(first);
        if let Some(at) = locales.iter().position(|l| *l == first) {
            let first = locales.remove(at);
            locales.insert(0, first);
        }
        locales
    }

    /// Whether `locale` or its language has messages of its own. Only the
    /// built-in catalogs count: a site doesn't add languages yet.
    pub fn has_locale(&self, locale: &str) -> bool {
        let locale = normalize(locale);
        let language = locale.split('-').next().unwrap_or(&locale);
        language == self.default_locale
            || self.builtin.contains_key(&locale)
            || self.builtin.contains_key(language)
    }

    /// Checks an override of `key` in `locale` before it is stored, and
    /// answers the locale as it's stored.
    ///
    /// - The locale is well formed and one the site serves.
    /// - The key is one a built-in catalog defines: an override of a key
    ///   nothing looks up would never be shown, and a typo in the key
    ///   would go unnoticed. Labels that admins make up (custom profile
    ///   fields) will come with the definitions that use them, which can
    ///   then vouch for their keys.
    /// - The message is 1 to [`MAX_MESSAGE_CHARS`] characters, every `{`
    ///   opens an argument `{name}` or is doubled, and it names only
    ///   arguments the built-in message takes: the code passes those, and
    ///   any other would be shown as written.
    pub fn check_override(
        &self,
        locale: &str,
        key: &str,
        message: &str,
    ) -> Result<String, Vec<FieldError>> {
        let mut errors = Vec::new();
        let normalized = normalize(locale);
        if !well_formed_locale(&normalized) {
            errors.push(FieldError::new(
                "locale",
                "invalid_locale",
                "A BCP 47 language tag, for example `en` or `pt-BR`.",
            ));
        } else if !self.has_locale(&normalized) {
            errors.push(FieldError::new(
                "locale",
                "unserved_locale",
                "The site has no messages in that language.",
            ));
        }
        let builtin: Vec<&str> = self
            .builtin
            .values()
            .filter_map(|c| c.get(key).map(String::as_str))
            .collect();
        if key.len() > MAX_KEY_LEN || builtin.is_empty() {
            errors.push(FieldError::new(
                "key",
                "unknown_key",
                "No catalog defines that message key.",
            ));
        }
        let chars = message.chars().count();
        if message.trim().is_empty() {
            errors.push(FieldError::new(
                "message",
                "required",
                "Write the message; delete the override to restore the built-in one.",
            ));
        } else if chars > MAX_MESSAGE_CHARS {
            errors.push(FieldError::new(
                "message",
                "too_long",
                "At most 10000 characters.",
            ));
        } else {
            match arguments(message) {
                None => errors.push(FieldError::new(
                    "message",
                    "invalid_placeholder",
                    "Write an argument as `{name}` and a literal brace as `{{`.",
                )),
                Some(used) if !builtin.is_empty() => {
                    let known: BTreeSet<&str> =
                        builtin.iter().flat_map(|m| argument_names(m)).collect();
                    if let Some(unknown) = used.iter().find(|a| !known.contains(*a)) {
                        errors.push(FieldError::new(
                            "message",
                            "unknown_argument",
                            format!(
                                "`{{{unknown}}}` isn't an argument of this message; it takes {}.",
                                if known.is_empty() {
                                    "none".to_owned()
                                } else {
                                    known
                                        .iter()
                                        .map(|a| format!("`{{{a}}}`"))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                }
                            ),
                        ));
                    }
                }
                Some(_) => {}
            }
        }
        if errors.is_empty() {
            Ok(normalized)
        } else {
            Err(errors)
        }
    }

    /// Replaces the overrides with what `i18n_messages` holds.
    pub(crate) async fn reload_all(&self, db: &Db) -> anyhow::Result<()> {
        let _held = self.reloading.lock().await;
        // From the primary: a replica may not have the change announced.
        let rows = sqlx::query!("SELECT locale, key, message FROM i18n_messages")
            .fetch_all(db.rw())
            .await?;
        let mut by_locale: HashMap<String, HashMap<String, String>> = HashMap::new();
        for row in rows {
            by_locale
                .entry(row.locale)
                .or_default()
                .insert(row.key, row.message);
        }
        let catalogs = by_locale
            .into_iter()
            .map(|(locale, messages)| (locale, Arc::new(messages)))
            .collect();
        self.overrides.store(Arc::new(catalogs));
        Ok(())
    }

    /// Reads one override again, after a change to it was announced.
    pub(crate) async fn reload_one(&self, db: &Db, locale: &str, key: &str) -> anyhow::Result<()> {
        let _held = self.reloading.lock().await;
        let message = sqlx::query_scalar!(
            "SELECT message FROM i18n_messages WHERE locale = $1 AND key = $2",
            locale,
            key,
        )
        .fetch_optional(db.rw())
        .await?;
        let current = self.overrides.load_full();
        // Only this locale's map is copied; the others are shared.
        let mut messages = current
            .get(locale)
            .map(|c| HashMap::clone(c))
            .unwrap_or_default();
        match message {
            Some(message) => {
                messages.insert(key.to_owned(), message);
            }
            None => {
                messages.remove(key);
            }
        }
        let mut next = Catalogs::clone(&current);
        if messages.is_empty() {
            next.remove(locale);
        } else {
            next.insert(locale.to_owned(), Arc::new(messages));
        }
        self.overrides.store(Arc::new(next));
        Ok(())
    }

    /// `en-gb`, then `en`, then the default locale, without repeats.
    fn fallbacks<'a>(&'a self, locale: &'a str) -> impl Iterator<Item = &'a str> {
        let language = locale.split('-').next().filter(|l| *l != locale);
        std::iter::once(locale).chain(language).chain(
            std::iter::once(self.default_locale.as_str())
                .filter(move |d| *d != locale && Some(*d) != language),
        )
    }
}

/// A stored override.
#[derive(Debug, Clone)]
pub struct StoredMessage {
    pub locale: String,
    pub key: String,
    pub message: String,
    pub source: MessageSource,
    pub updated_at: DateTime<Utc>,
}

/// Stores an override checked with [`I18n::check_override`], in the
/// caller's transaction. Every server picks it up once it commits.
pub async fn set_message(
    conn: &mut PgConnection,
    locale: &str,
    key: &str,
    message: &str,
    source: MessageSource,
) -> sqlx::Result<StoredMessage> {
    let row = sqlx::query!(
        "INSERT INTO i18n_messages (locale, key, message, source) VALUES ($1, $2, $3, $4)
         ON CONFLICT (locale, key) DO UPDATE
             SET message = EXCLUDED.message, source = EXCLUDED.source, updated_at = now()
         RETURNING locale, key, message, source, updated_at",
        locale,
        key,
        message,
        source.as_str(),
    )
    .fetch_one(conn)
    .await?;
    Ok(StoredMessage {
        locale: row.locale,
        key: row.key,
        message: row.message,
        source: MessageSource::from_column(&row.source),
        updated_at: row.updated_at,
    })
}

/// Removes an override, so the built-in message shows again. Answers
/// whether there was one.
pub async fn remove_message(
    conn: &mut PgConnection,
    locale: &str,
    key: &str,
) -> sqlx::Result<bool> {
    let removed = sqlx::query!(
        "DELETE FROM i18n_messages WHERE locale = $1 AND key = $2",
        locale,
        key,
    )
    .execute(conn)
    .await?;
    Ok(removed.rows_affected() > 0)
}

/// Lower case with `-` between subtags, as catalogs are looked up.
pub fn normalize(locale: &str) -> String {
    locale.trim().replace('_', "-").to_ascii_lowercase()
}

/// A normalized tag as `i18n_messages` stores one: a language of 2 or 3
/// letters and up to four subtags of 1 to 8 letters and digits.
fn well_formed_locale(locale: &str) -> bool {
    let mut subtags = locale.split('-');
    let language = subtags.next().unwrap_or_default();
    (2..=3).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_lowercase())
        && subtags.clone().count() <= 4
        && subtags.all(|s| {
            (1..=8).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

fn is_argument_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    name.len() <= MAX_ARGUMENT_LEN
        && bytes
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b == b'_')
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// The arguments `template` names, read strictly: `None` when a `{` is
/// neither doubled nor the start of `{name}`.
fn arguments(template: &str) -> Option<Vec<&str>> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        if let Some(escaped) = after.strip_prefix('{') {
            rest = escaped;
            continue;
        }
        let close = after.find('}')?;
        let name = &after[..close];
        if !is_argument_name(name) {
            return None;
        }
        names.push(name);
        rest = &after[close + 1..];
    }
    Some(names)
}

/// The arguments a built-in message names, read the way [`interpolate`]
/// reads them.
fn argument_names(template: &str) -> Vec<&str> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        if let Some(escaped) = after.strip_prefix('{') {
            rest = escaped;
            continue;
        }
        let Some(close) = after.find('}') else { break };
        names.push(&after[..close]);
        rest = &after[close + 1..];
    }
    names
}

fn interpolate(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(escaped) = after.strip_prefix('{') {
            out.push('{');
            rest = escaped;
            continue;
        }
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match args.iter().find(|(k, _)| *k == name) {
                    Some((_, value)) => out.push_str(value),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i18n() -> I18n {
        I18n::new(
            "en",
            &[
                ("en", r#"{"greet": "Hello, {name}!", "only_en": "English", "braces": "{{literal}} {missing}"}"#),
                ("de", r#"{"greet": "Hallo, {name}!"}"#),
                ("de-AT", r#"{"greet": "Servus, {name}!"}"#),
            ],
        )
        .unwrap()
    }

    /// `i18n()` with `overrides` as if loaded from the table.
    fn overridden(overrides: &[(&str, &str, &str)]) -> I18n {
        let i18n = i18n();
        let mut catalogs: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (locale, key, message) in overrides {
            catalogs
                .entry((*locale).to_owned())
                .or_default()
                .insert((*key).to_owned(), (*message).to_owned());
        }
        i18n.overrides.store(Arc::new(
            catalogs
                .into_iter()
                .map(|(l, c)| (l, Arc::new(c)))
                .collect(),
        ));
        i18n
    }

    #[test]
    fn falls_back_through_language_and_default() {
        let i18n = i18n();
        assert_eq!(
            i18n.translate("de-AT", "greet", &[("name", "Ana")]),
            "Servus, Ana!"
        );
        assert_eq!(
            i18n.translate("de_ch", "greet", &[("name", "Ana")]),
            "Hallo, Ana!"
        );
        assert_eq!(i18n.translate("de-AT", "only_en", &[]), "English");
        assert_eq!(
            i18n.translate("fr", "greet", &[("name", "Ana")]),
            "Hello, Ana!"
        );
        assert_eq!(i18n.translate("en", "unknown.key", &[]), "unknown.key");
    }

    /// What a key says as written, overrides first, and `None` for a key
    /// nothing defines rather than the key itself.
    #[test]
    fn a_message_is_its_template_or_nothing() {
        let i18n = overridden(&[("de", "only_en", "Nur Englisch")]);
        assert_eq!(i18n.message("de-AT", "greet").unwrap(), "Servus, {name}!");
        assert_eq!(i18n.message("de", "only_en").unwrap(), "Nur Englisch");
        assert_eq!(i18n.message("fr", "only_en").unwrap(), "English");
        assert_eq!(i18n.message("en", "unknown.key"), None);
    }

    /// A label a caller vouches for needs no built-in key, but a served
    /// locale, words, and no arguments.
    #[test]
    fn labels_need_a_served_locale_and_no_arguments() {
        let i18n = i18n();
        assert_eq!(
            i18n.check_label("labels.de-AT", "de-AT", "Stadt", 200)
                .unwrap(),
            "de-at"
        );
        let code = |locale: &str, message: &str| {
            i18n.check_label("labels.x", locale, message, 10)
                .unwrap_err()
                .remove(0)
                .code
        };
        assert_eq!(code("fr", "Ville"), "unserved_locale");
        assert_eq!(code("e!", "City"), "invalid_locale");
        assert_eq!(code("en", "  "), "required");
        assert_eq!(code("en", "Much too long"), "too_long");
        assert_eq!(code("en", "Code {x}"), "invalid_placeholder");
        assert_eq!(code("en", "Open {"), "invalid_placeholder");
        assert!(i18n.check_label("labels.x", "en", "a {{b}}", 10).is_ok());
    }

    #[test]
    fn interpolation_keeps_escapes_and_unknown_names() {
        assert_eq!(
            i18n().translate("en", "braces", &[]),
            "{literal}} {missing}"
        );
        assert_eq!(interpolate("a { b", &[]), "a { b");
        assert_eq!(interpolate("ünï{x}ç", &[("x", "😀")]), "ünï😀ç");
    }

    #[test]
    fn catalog_merges_fallbacks() {
        let catalog = i18n().catalog("de-at");
        assert_eq!(catalog["greet"], "Servus, {name}!");
        assert_eq!(catalog["only_en"], "English");
        assert!(i18n().has_locale("de-AT"));
        assert!(!i18n().has_locale("fr"));
    }

    #[test]
    fn locales_list_the_default_first() {
        assert_eq!(i18n().locales("en"), ["en", "de", "de-at"]);
        assert_eq!(
            I18n::new("en", &[("en", "{}")]).unwrap().locales("en"),
            ["en"]
        );
    }

    #[test]
    fn locales_put_the_sites_default_first() {
        assert_eq!(i18n().locales("de"), ["de", "en", "de-at"]);
        assert_eq!(i18n().locales("de-AT"), ["de-at", "en", "de"]);
        // A default the site has no catalog for leaves the catalogs' first.
        assert_eq!(i18n().locales("fr"), ["en", "de", "de-at"]);
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        assert!(I18n::new("en", &[("en", r#"{"a": "1"}"#), ("en", r#"{"a": "2"}"#)]).is_err());
    }

    #[test]
    fn overrides_replace_their_locale_and_keep_the_fallbacks() {
        let i18n = overridden(&[
            ("en", "only_en", "Englisch"),
            ("de", "greet", "Grüß dich, {name}!"),
        ]);
        let ana = [("name", "Ana")];
        assert_eq!(i18n.translate("de", "greet", &ana), "Grüß dich, Ana!");
        assert_eq!(i18n.translate("de-ch", "greet", &ana), "Grüß dich, Ana!");
        // A locale's own built-in message beats its language's override.
        assert_eq!(i18n.translate("de-at", "greet", &ana), "Servus, Ana!");
        assert_eq!(i18n.translate("en", "greet", &ana), "Hello, Ana!");
        assert_eq!(i18n.translate("de", "only_en", &[]), "Englisch");

        let catalog = i18n.catalog("de-ch");
        assert_eq!(catalog["greet"], "Grüß dich, {name}!");
        assert_eq!(catalog["only_en"], "Englisch");
        assert_eq!(i18n.catalog("de-at")["greet"], "Servus, {name}!");
        assert_eq!(
            i18n.builtin_message("de-ch", "greet"),
            Some("Hallo, {name}!")
        );
    }

    #[test]
    fn overrides_are_checked() {
        let i18n = i18n();
        let codes = |locale: &str, key: &str, message: &str| -> Vec<(String, String)> {
            i18n.check_override(locale, key, message)
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| (e.field, e.code))
                .collect()
        };
        let one = |field: &str, code: &str| vec![(field.to_owned(), code.to_owned())];
        assert_eq!(
            i18n.check_override("de_AT", "greet", "Hi {name} {{x}}"),
            Ok("de-at".into())
        );
        assert_eq!(
            i18n.check_override("EN-gb", "only_en", "British"),
            Ok("en-gb".into())
        );
        assert_eq!(
            codes("fr", "greet", "Salut"),
            one("locale", "unserved_locale")
        );
        assert_eq!(codes("e", "greet", "Hi"), one("locale", "invalid_locale"));
        assert_eq!(codes("en-", "greet", "Hi"), one("locale", "invalid_locale"));
        assert_eq!(codes("en", "nope", "Hi"), one("key", "unknown_key"));
        assert_eq!(codes("en", "greet", "  "), one("message", "required"));
        assert_eq!(
            codes("en", "greet", &"x".repeat(MAX_MESSAGE_CHARS + 1)),
            one("message", "too_long")
        );
        assert!(
            i18n.check_override("en", "greet", &"ü".repeat(MAX_MESSAGE_CHARS))
                .is_ok()
        );
        for broken in [
            "Hi {name",
            "Hi {}",
            "Hi {Name}",
            "Hi { name }",
            "Hi {na-me}",
        ] {
            assert_eq!(
                codes("en", "greet", broken),
                one("message", "invalid_placeholder"),
                "{broken}"
            );
        }
        assert_eq!(
            codes("en", "greet", "Hi {nmae}"),
            one("message", "unknown_argument")
        );
        // Arguments of the key's message in any locale; none for `only_en`.
        assert_eq!(
            codes("en", "only_en", "{name}"),
            one("message", "unknown_argument")
        );
        // Dropping an argument is fine, and so is a lone `}`.
        assert!(i18n.check_override("en", "greet", "Hello } there").is_ok());
    }

    #[test]
    fn locales_are_well_formed_as_stored() {
        for good in ["en", "pt-br", "zh-hant-tw", "sr-latn-rs", "es-419"] {
            assert!(well_formed_locale(good), "{good}");
        }
        for bad in [
            "",
            "e",
            "english",
            "en-",
            "en--gb",
            "en-gb!",
            "en-a-b-c-d-e",
            "1a",
        ] {
            assert!(!well_formed_locale(bad), "{bad}");
        }
    }
}
