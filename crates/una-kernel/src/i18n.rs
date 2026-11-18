//! Message catalogs.
//!
//! Modules ship flat JSON objects of `key → message` per locale. Messages
//! take named arguments written `{name}` and choose words by a number with
//! `{name, plural, one {…} other {…}}`; `{{` is a literal brace (`message`
//! has the whole format). Lookups fall back from `en-gb` to `en` to the
//! default locale, then to the key. A plural's branch is chosen by the
//! rules of the language the message was found in (`plural`), so an
//! English message shown to a Russian reader still reads as English.
//!
//! A site changes the wording with overrides, rows of `i18n_messages`
//! (UNA's Polyglot). Within a locale an override replaces the built-in
//! message; the fallbacks are as before, so an override for `en` also
//! answers for `en-gb` unless `en-gb` has a message of its own. Servers
//! keep the overrides in memory: triggers on the table announce each
//! change and the listener reads it again (`listener`), so lookups never
//! touch the database and every path that writes the table reaches every
//! server.
//!
//! Which languages the site has is data too (`languages`): the locales the
//! built-in catalogs have and the rows of `i18n_languages`, which add a
//! language no catalog ships, rename one or switch one on or off. A
//! language is *known* when it is one of them. It is *served* when its row
//! says so; without a row, English is served and any other built-in
//! language is only offered, until an admin switches it on or makes it
//! `site.default_locale`: a release that ships a catalog adds no language
//! to a site that didn't ask for it. Any known language can be worded, so
//! one is made ready before it goes public; only served ones are shown,
//! and text for a person is worded in the served language their own
//! resolves to ([`I18n::wording_locale`]). The English built-in messages
//! are the last fallback of every lookup.
//!
//! Admins word every key (`keys`): the built-in ones, and keys of their own
//! under `custom.`, which no module may define. A module that words keys
//! through an API of its own (labels of custom profile fields) declares
//! their prefixes. A stored message that is none of these, or is of a
//! locale the site doesn't know, is an *orphan*: no lookup answers it, no
//! catalog carries it, and an admin can delete it.

mod keys;
mod languages;
mod message;
mod plural;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Context, bail};
use arc_swap::ArcSwap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::FieldError;
use una_db::Db;

pub use keys::{
    CheckedImport, ImportOutcome, KeyFilter, KeyState, MessageKey, ModuleKeys, import_messages,
};
use message::{Flaw, Selector, argument_names, arguments};
use plural::{Rules, RulesCache};

pub use languages::{
    AsDefault, Direction, Language, LanguageChange, MAX_LANGUAGES, MAX_POSITION, MAX_TITLE_CHARS,
    add_language, check_title, default_direction, default_title, order_languages, remove_language,
    save_language,
};

pub const DEFAULT_LOCALE: &str = "en";

/// The prefix of the keys a site makes up (titles and labels of the pages,
/// menus and blocks it composes). No module defines a key under it.
pub const CUSTOM_PREFIX: &str = "custom.";
/// The module custom keys are listed under.
pub const CUSTOM_MODULE: &str = "custom";
/// Custom keys one locale may have.
pub const MAX_CUSTOM_KEYS: usize = 2_000;

/// Longest override, in characters. The longest built-in message (an
/// email's body) is well under it.
pub const MAX_MESSAGE_CHARS: usize = 10_000;
/// Longest key an override may have, in bytes.
pub const MAX_KEY_LEN: usize = 200;
/// Longest argument name, in bytes.
const MAX_ARGUMENT_LEN: usize = 64;

/// An override as servers keep it.
#[derive(Debug, Clone)]
struct Stored {
    message: String,
    source: MessageSource,
    updated_at: DateTime<Utc>,
}

type Catalogs = HashMap<String, Arc<HashMap<String, Stored>>>;

#[derive(Debug, Default)]
pub struct I18n {
    default_locale: String,
    builtin: HashMap<String, HashMap<String, String>>,
    /// The module whose catalog declares each built-in key.
    key_modules: HashMap<String, &'static str>,
    /// `(module, prefix)`: keys a module words through an API of its own.
    label_prefixes: Vec<(&'static str, &'static str)>,
    /// The English catalog's keys, sorted: every key the code looks up.
    english_keys: Vec<String>,
    /// The site's overrides by locale, as `i18n_messages` has them.
    overrides: ArcSwap<Catalogs>,
    /// Every language the site has, served or not, in the order they are
    /// listed: the catalogs' and `i18n_languages`' together.
    languages: ArcSwap<Vec<Language>>,
    /// The plural rules of each language a message was rendered in.
    plural_rules: RulesCache,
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
    /// Builds the catalogs from `(module, locale, json)` as modules
    /// registered them. Refuses a key defined twice in a locale, a key under
    /// `custom.` (the site's own), and a catalog in another language with a
    /// key English lacks or an argument the English message doesn't take:
    /// the code looks up the English keys and passes their arguments, so
    /// either would never be shown or be shown as written. Refuses a
    /// message that isn't written as an override must be, and a plural
    /// without a branch for a category its language gives whole numbers:
    /// some counts would read as `other`'s do.
    pub(crate) fn new(
        default_locale: &str,
        sources: &[(&'static str, &'static str, &'static str)],
    ) -> anyhow::Result<Self> {
        let default_locale = normalize(default_locale);
        let mut builtin: HashMap<String, HashMap<String, String>> = HashMap::new();
        let mut key_modules: HashMap<String, &'static str> = HashMap::new();
        for (module, locale, json) in sources {
            let messages: HashMap<String, String> =
                serde_json::from_str(json).with_context(|| {
                    format!("invalid translations for locale `{locale}` in module `{module}`")
                })?;
            let locale = normalize(locale);
            let catalog = builtin.entry(locale.clone()).or_default();
            for (key, message) in messages {
                if key.starts_with(CUSTOM_PREFIX) {
                    bail!(
                        "module `{module}` defines message key `{key}`: keys under `{CUSTOM_PREFIX}` are the site's own"
                    );
                }
                if catalog.contains_key(&key) {
                    bail!("message key `{key}` is defined twice for locale `{locale}`");
                }
                if locale == default_locale || !key_modules.contains_key(&key) {
                    key_modules.insert(key.clone(), module);
                }
                catalog.insert(key, message);
            }
        }
        let english = builtin.get(&default_locale);
        for (locale, catalog) in builtin.iter().filter(|(l, _)| **l != default_locale) {
            let mut keys: Vec<&String> = catalog.keys().collect();
            keys.sort();
            for key in keys {
                let Some(reference) = english.and_then(|c| c.get(key)) else {
                    bail!(
                        "the `{locale}` catalog of module `{}` has message key `{key}`, which the `{default_locale}` catalogs lack",
                        key_modules.get(key).copied().unwrap_or("?"),
                    );
                };
                let known = argument_names(reference);
                if let Some(unknown) = argument_names(&catalog[key])
                    .into_iter()
                    .find(|a| !known.contains(a))
                {
                    bail!(
                        "the `{locale}` message for `{key}` names `{{{unknown}}}`, which the `{default_locale}` message doesn't take"
                    );
                }
            }
        }
        let mut locales: Vec<&String> = builtin.keys().collect();
        locales.sort();
        for locale in locales {
            let needed = Rules::of(locale).categories();
            let mut messages: Vec<(&String, &String)> = builtin[locale].iter().collect();
            messages.sort();
            for (key, message) in messages {
                if let Err(flaw) = arguments(message) {
                    bail!(
                        "the `{locale}` message for `{key}` can't be read: {}",
                        flaw_sentence(&flaw)
                    );
                }
                for plural in message::plurals(message) {
                    let missing = needed.iter().find(|c| {
                        !plural
                            .branches()
                            .iter()
                            .any(|b| b.selector == Selector::Category(**c))
                    });
                    if let Some(missing) = missing {
                        bail!(
                            "the `{locale}` message for `{key}` has a plural on `{}` without the form `{}`, which `{locale}` uses",
                            plural.name,
                            missing.name(),
                        );
                    }
                }
            }
        }
        let mut english_keys: Vec<String> = english
            .map(|c| c.keys().cloned().collect())
            .unwrap_or_default();
        english_keys.sort();
        let i18n = Self {
            default_locale,
            builtin,
            key_modules,
            english_keys,
            ..Self::default()
        };
        i18n.languages
            .store(Arc::new(i18n.languages_of(HashMap::new())));
        Ok(i18n)
    }

    /// The prefixes of keys modules word through their own APIs
    /// (`Registrar::labels`), as `(module, prefix)`.
    pub(crate) fn with_labels(mut self, prefixes: Vec<(&'static str, &'static str)>) -> Self {
        self.label_prefixes = prefixes;
        self
    }

    /// What `key` is to the site's wording.
    pub fn key_kind(&self, key: &str) -> KeyKind {
        if let Some(module) = self.key_modules.get(key) {
            KeyKind::Builtin(module)
        } else if is_custom_key(key) {
            KeyKind::Custom
        } else if let Some((module, _)) = self
            .label_prefixes
            .iter()
            .find(|(_, prefix)| key.len() > prefix.len() && key.starts_with(prefix))
        {
            KeyKind::Label(module)
        } else {
            KeyKind::Unknown
        }
    }

    /// Whether a message stored for `locale` (normalized) and `key` is an
    /// orphan: of a locale the site doesn't know, or of a key that is
    /// neither built in, nor the site's own, nor a label a module words.
    pub fn is_orphan(&self, locale: &str, key: &str) -> bool {
        !self.knows(locale) || self.key_kind(key) == KeyKind::Unknown
    }

    /// The overrides of `locale` that lookups answer: none of a locale
    /// the site doesn't know.
    fn worded<'a>(
        &self,
        overrides: &'a Catalogs,
        locale: &str,
    ) -> Option<&'a HashMap<String, Stored>> {
        overrides
            .get(locale)
            .filter(|_| self.knows(locale))
            .map(|c| &**c)
    }

    /// The message for `key` with `args` filled in. Its plurals are
    /// chosen by the rules of the language the message was found in along
    /// the fallbacks, not of the one asked for: a message borrowed from
    /// English reads as English does.
    pub fn translate(&self, locale: &str, key: &str, args: &[(&str, &str)]) -> String {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        let found = self.fallbacks(&locale).find_map(|l| {
            self.worded(&overrides, l)
                .and_then(|c| c.get(key))
                .map(|s| &s.message)
                .or_else(|| self.builtin.get(l).and_then(|c| c.get(key)))
                .map(|message| (l, message.as_str()))
        });
        match found {
            // Only a message that may hold a plural needs its language's
            // rules; most hold none.
            Some((language, message)) if message.contains("plural") => {
                message::render(message, args, Some(&self.plural_rules.get(language)))
            }
            Some((_, message)) => message::render(message, args, None),
            None => message::render(key, args, None),
        }
    }

    /// The forms a plural written in `locale` has, in the order `zero`,
    /// `one`, `two`, `few`, `many`, `other`: the categories the language's
    /// rules give the whole numbers 0 to 200 and a million, and `other`,
    /// which every plural has. What a translator writes a plural with,
    /// and what a built-in catalog's plurals must have.
    pub fn plural_forms(&self, locale: &str) -> Vec<&'static str> {
        self.plural_rules.get(&normalize(locale)).forms()
    }

    /// Every message for `locale`, with fallbacks and overrides filled in:
    /// what a client is served. Orphans are left out.
    pub fn catalog(&self, locale: &str) -> BTreeMap<String, String> {
        self.catalog_with_plurals(locale).0
    }

    /// [`I18n::catalog`], and for each of its messages that has a plural
    /// and was found in another language than `locale` (its base language,
    /// or English), that language: the one whose rules choose the
    /// plural's branch.
    pub fn catalog_with_plurals(
        &self,
        locale: &str,
    ) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        let chain: Vec<&str> = self.fallbacks(&locale).collect();
        // Each key with its message and the language it is in; a nearer
        // language replaces a farther one's.
        let mut merged: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
        for l in chain.iter().copied().rev() {
            if let Some(catalog) = self.builtin.get(l) {
                merged.extend(catalog.iter().map(|(k, v)| (k.as_str(), (v.as_str(), l))));
            }
            if let Some(catalog) = self.worded(&overrides, l) {
                merged.extend(
                    catalog
                        .iter()
                        .filter(|(k, _)| self.key_kind(k) != KeyKind::Unknown)
                        .map(|(k, v)| (k.as_str(), (v.message.as_str(), l))),
                );
            }
        }
        let mut messages = BTreeMap::new();
        let mut plurals = BTreeMap::new();
        for (key, (message, language)) in merged {
            if language != locale && message::has_plural(message) {
                plurals.insert(key.to_owned(), language.to_owned());
            }
            messages.insert(key.to_owned(), message.to_owned());
        }
        (messages, plurals)
    }

    /// What `key` says in `locale` as written, overrides and fallbacks
    /// applied and its arguments left as `{name}`; `None` when nothing
    /// defines it, where [`I18n::translate`] would answer the key.
    pub fn message(&self, locale: &str, key: &str) -> Option<String> {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        self.fallbacks(&locale).find_map(|l| {
            self.worded(&overrides, l)
                .and_then(|c| c.get(key))
                .map(|s| &s.message)
                .or_else(|| self.builtin.get(l).and_then(|c| c.get(key)))
                .cloned()
        })
    }

    /// Checks an override of a label its caller vouches for, such as a
    /// custom profile field's, which no built-in catalog need define: the
    /// locale is one of the site's languages, served or not, and the
    /// message is 1 to `max_chars` characters, none a control character
    /// but a line break or a tab, with every `{` doubled (a label takes
    /// no arguments). Answers the locale as it's stored; problems are
    /// under `path`.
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
        } else if !self.knows(&normalized) {
            Some(("unserved_locale", NOT_A_LANGUAGE.to_owned()))
        } else if message.trim().is_empty() {
            Some(("required", "Write the text.".to_owned()))
        } else if message.chars().count() > max_chars.min(MAX_MESSAGE_CHARS) {
            Some(("too_long", format!("At most {max_chars} characters.")))
        } else if has_control_characters(message) {
            Some(("invalid_characters", NO_CONTROL_CHARACTERS.to_owned()))
        } else if !arguments(message).is_ok_and(|used| used.is_empty()) {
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

    /// The message the binary ships for `key` in exactly `locale`
    /// (normalized), without fallbacks.
    pub fn own_builtin_message(&self, locale: &str, key: &str) -> Option<&str> {
        self.builtin
            .get(locale)
            .and_then(|c| c.get(key))
            .map(String::as_str)
    }

    /// Whether a built-in catalog defines `key`.
    pub fn is_builtin_key(&self, key: &str) -> bool {
        self.key_modules.contains_key(key)
    }

    /// Whether `key` is one the site's wording may set: a built-in key, or
    /// one of the site's own under `custom.`. A label a module words
    /// belongs to that module's API; anything else is an orphan.
    pub fn is_editable_key(&self, key: &str) -> bool {
        matches!(self.key_kind(key), KeyKind::Builtin(_) | KeyKind::Custom)
    }

    /// How many custom keys `locale` words.
    pub fn custom_keys(&self, locale: &str) -> usize {
        self.overrides
            .load()
            .get(&normalize(locale))
            .map_or(0, |c| c.keys().filter(|k| is_custom_key(k)).count())
    }

    /// Whether `locale` has an override of `key`.
    pub fn has_override(&self, locale: &str, key: &str) -> bool {
        self.overrides
            .load()
            .get(&normalize(locale))
            .is_some_and(|c| c.contains_key(key))
    }

    /// Checks an override of `key` in `locale` before it is stored, and
    /// answers the locale as it's stored.
    ///
    /// - The locale is well formed and exactly one of the site's
    ///   languages, served or not: a language is worded before it goes
    ///   public, and English, the last fallback, even while switched off.
    ///   A region that isn't a language of its own (`en-gb` beside `en`)
    ///   is not: anyone could make up as many as they liked.
    /// - The key is one a built-in catalog defines, or one of the site's
    ///   own under `custom.`: an override of any other key would never be
    ///   shown, and a typo in the key would go unnoticed. Labels another
    ///   API makes up (custom profile fields) are vouched for by it
    ///   ([`I18n::check_label`]) and aren't set here.
    /// - The message is 1 to [`MAX_MESSAGE_CHARS`] characters, every `{`
    ///   opens an argument `{name}` or a well-formed plural or is
    ///   doubled, and it names only arguments the built-in message takes,
    ///   a plural's own included: the code passes those, and any other
    ///   would be shown as written. A custom key takes none, so it has no
    ///   plurals. No control character but a line break or a tab.
    pub fn check_override(
        &self,
        locale: &str,
        key: &str,
        message: &str,
    ) -> Result<String, Vec<FieldError>> {
        let mut errors = Vec::new();
        let normalized = match self.check_locale(locale) {
            Ok(normalized) => normalized,
            Err(e) => {
                errors.push(e);
                String::new()
            }
        };
        errors.extend(self.check_message(key, message));
        if errors.is_empty() {
            Ok(normalized)
        } else {
            Err(errors)
        }
    }

    /// A locale an override may be stored for, normalized: well formed and
    /// exactly one of the site's languages, served or not.
    pub fn check_locale(&self, locale: &str) -> Result<String, FieldError> {
        let normalized = normalize(locale);
        if !well_formed_locale(&normalized) {
            Err(FieldError::new(
                "locale",
                "invalid_locale",
                "A BCP 47 language tag, for example `en` or `pt-BR`.",
            ))
        } else if !self.knows(&normalized) {
            Err(FieldError::new("locale", "unserved_locale", NOT_A_LANGUAGE))
        } else {
            Ok(normalized)
        }
    }

    /// What's wrong with `message` as the site's wording of `key`, in any
    /// locale: the checks of [`I18n::check_override`] but the locale's.
    pub fn check_message(&self, key: &str, message: &str) -> Vec<FieldError> {
        let mut errors = Vec::new();
        let builtin: Vec<&str> = if key.len() > MAX_KEY_LEN {
            Vec::new()
        } else {
            self.builtin
                .values()
                .filter_map(|c| c.get(key).map(String::as_str))
                .collect()
        };
        let custom = builtin.is_empty() && is_custom_key(key);
        if builtin.is_empty() && !custom {
            errors.push(if key.starts_with(CUSTOM_PREFIX) {
                FieldError::new(
                    "key",
                    "invalid_key",
                    "A custom key is `custom.` and 1 to 193 of letters, digits, `_`, `.` and `-`.",
                )
            } else {
                FieldError::new(
                    "key",
                    "unknown_key",
                    "No catalog defines that message key; the site's own keys start with `custom.`.",
                )
            });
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
        } else if has_control_characters(message) {
            errors.push(FieldError::new(
                "message",
                "invalid_characters",
                NO_CONTROL_CHARACTERS,
            ));
        } else {
            match arguments(message) {
                Err(Flaw::Placeholder) => errors.push(FieldError::new(
                    "message",
                    "invalid_placeholder",
                    "Write an argument as `{name}` and a literal brace as `{{`.",
                )),
                Err(Flaw::Plural(flaw)) => {
                    errors.push(FieldError::new(
                        "message",
                        "invalid_plural",
                        flaw.sentence(),
                    ));
                }
                Ok(used) if custom && !used.is_empty() => errors.push(FieldError::new(
                    "message",
                    "invalid_placeholder",
                    "A custom message takes no arguments: write a literal brace as `{{`.",
                )),
                Ok(used) if !builtin.is_empty() => {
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
                Ok(_) => {}
            }
        }
        errors
    }

    /// Replaces the overrides with what `i18n_messages` holds. Servers do
    /// when the table's triggers say many rows changed, and when their
    /// listener is back; the server that stored a translator's file does
    /// once it has, so that its next answer has it.
    pub async fn reload_all(&self, db: &Db) -> anyhow::Result<()> {
        let _held = self.reloading.lock().await;
        // From the primary: a replica may not have the change announced.
        let rows =
            sqlx::query!("SELECT locale, key, message, source, updated_at FROM i18n_messages")
                .fetch_all(db.rw())
                .await?;
        let mut by_locale: HashMap<String, HashMap<String, Stored>> = HashMap::new();
        for row in rows {
            by_locale.entry(row.locale).or_default().insert(
                row.key,
                Stored {
                    message: row.message,
                    source: MessageSource::from_column(&row.source),
                    updated_at: row.updated_at,
                },
            );
        }
        let catalogs = by_locale
            .into_iter()
            .map(|(locale, messages)| (locale, Arc::new(messages)))
            .collect();
        self.overrides.store(Arc::new(catalogs));
        Ok(())
    }

    /// Reads one override again, after a change to it was announced, or
    /// on the server that made the change, once it is committed.
    pub async fn reload_one(&self, db: &Db, locale: &str, key: &str) -> anyhow::Result<()> {
        let _held = self.reloading.lock().await;
        let stored = sqlx::query!(
            "SELECT message, source, updated_at FROM i18n_messages WHERE locale = $1 AND key = $2",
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
        match stored {
            Some(row) => {
                messages.insert(
                    key.to_owned(),
                    Stored {
                        message: row.message,
                        source: MessageSource::from_column(&row.source),
                        updated_at: row.updated_at,
                    },
                );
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

const NOT_A_LANGUAGE: &str = "The site has no such language.";
const NO_CONTROL_CHARACTERS: &str = "No control characters but line breaks and tabs.";

/// What a key is to the site's wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// A built-in catalog of this module defines it.
    Builtin(&'static str),
    /// One of the site's own, under `custom.`.
    Custom,
    /// A label this module words through its own API
    /// (`Registrar::labels`), which no catalog defines.
    Label(&'static str),
    /// None of them: a message stored for it is an orphan.
    Unknown,
}

/// Whether `text` has a control character other than a line break or a
/// tab: a NUL the database refuses, or what a terminal or a mail client
/// might act on.
pub fn has_control_characters(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
}

/// What's wrong with the arguments a stored `message` of `key` names, if
/// anything: the checks of [`I18n::check_message`] on them.
fn stale_arguments(i18n: &I18n, key: &str, message: &str) -> bool {
    let Ok(used) = arguments(message) else {
        return true;
    };
    match i18n.key_kind(key) {
        KeyKind::Builtin(_) => {
            let known: BTreeSet<&str> = i18n
                .builtin
                .values()
                .filter_map(|c| c.get(key))
                .flat_map(|m| argument_names(m))
                .collect();
            used.iter().any(|a| !known.contains(a))
        }
        KeyKind::Custom | KeyKind::Label(_) => !used.is_empty(),
        KeyKind::Unknown => false,
    }
}

/// Whether `key` is shaped as one of the site's own: `custom.` and a name
/// of the characters `i18n_messages` stores.
pub fn is_custom_key(key: &str) -> bool {
    key.len() <= MAX_KEY_LEN
        && key.strip_prefix(CUSTOM_PREFIX).is_some_and(|name| {
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        })
}

/// Lower case with `-` between subtags, as catalogs are looked up.
pub fn normalize(locale: &str) -> String {
    locale.trim().replace('_', "-").to_ascii_lowercase()
}

/// A normalized tag as `i18n_messages` stores one: a language of 2 or 3
/// letters and up to four subtags of 1 to 8 letters and digits.
pub fn well_formed_locale(locale: &str) -> bool {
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

/// What is wrong with a message that can't be read strictly, in a
/// sentence.
fn flaw_sentence(flaw: &Flaw<'_>) -> String {
    match flaw {
        Flaw::Placeholder => {
            "a `{` neither opens an argument `{name}` or a plural nor is doubled".to_owned()
        }
        Flaw::Plural(flaw) => flaw.sentence(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn i18n() -> I18n {
        I18n::new(
            "en",
            &[
                (
                    "greeter",
                    "en",
                    r#"{"greet": "Hello, {name}!", "only_en": "English"}"#,
                ),
                ("braces", "en", r#"{"braces": "{{literal}} {missing}"}"#),
                ("greeter", "de", r#"{"greet": "Hallo, {name}!"}"#),
                ("greeter", "de-AT", r#"{"greet": "Servus, {name}!"}"#),
            ],
        )
        .unwrap()
    }

    fn stored(message: &str) -> Stored {
        Stored {
            message: message.to_owned(),
            source: MessageSource::Admin,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    /// `i18n` with `rows` as if read from `i18n_languages`:
    /// `(locale, enabled, position)`.
    fn with_languages(i18n: I18n, rows: &[(&str, bool, i32)]) -> I18n {
        let rows = rows
            .iter()
            .map(|(locale, enabled, position)| {
                (
                    (*locale).to_owned(),
                    languages::LanguageRow::new(
                        &languages::default_title(locale),
                        languages::default_direction(locale),
                        *enabled,
                        *position,
                    ),
                )
            })
            .collect();
        i18n.languages.store(Arc::new(i18n.languages_of(rows)));
        i18n
    }

    /// Every language the site knows, as they are listed.
    fn known(i18n: &I18n) -> Vec<String> {
        i18n.languages("en").into_iter().map(|l| l.locale).collect()
    }

    /// `i18n()` with `overrides` as if loaded from the table.
    fn overridden(overrides: &[(&str, &str, &str)]) -> I18n {
        with_overrides(i18n(), overrides)
    }

    /// `i18n` with `overrides` as if loaded from the table.
    fn with_overrides(i18n: I18n, overrides: &[(&str, &str, &str)]) -> I18n {
        let mut catalogs: HashMap<String, HashMap<String, Stored>> = HashMap::new();
        for (locale, key, message) in overrides {
            catalogs
                .entry((*locale).to_owned())
                .or_default()
                .insert((*key).to_owned(), stored(message));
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
        assert_eq!(message::render("a { b", &[], None), "a { b");
        assert_eq!(message::render("ünï{x}ç", &[("x", "😀")], None), "ünï😀ç");
    }

    #[test]
    fn catalog_merges_fallbacks() {
        let catalog = i18n().catalog("de-at");
        assert_eq!(catalog["greet"], "Servus, {name}!");
        assert_eq!(catalog["only_en"], "English");
        // A catalog makes a language known; a site that named it its
        // default, or switched it on, serves it.
        assert!(i18n().knows("de-at") && !i18n().has_locale("de-AT", "en"));
        assert!(i18n().has_locale("de-AT", "de-AT"));
        assert!(!i18n().has_locale("fr", "fr"));
    }

    /// Catalogs in other languages are offered: none is served for
    /// shipping with the binary.
    #[test]
    fn locales_list_the_default_first() {
        assert_eq!(i18n().locales("en"), ["en"]);
        assert_eq!(known(&i18n()), ["en", "de", "de-at"]);
        assert_eq!(
            I18n::new("en", &[("m", "en", "{}")]).unwrap().locales("en"),
            ["en"]
        );
        let on = with_languages(i18n(), &[("de", true, 0), ("de-at", true, 0)]);
        assert_eq!(on.locales("en"), ["en", "de", "de-at"]);
    }

    #[test]
    fn locales_put_the_sites_default_first() {
        // The default serves a built-in language that has no row: itself,
        // not the other catalogs.
        assert_eq!(i18n().locales("de"), ["de", "en"]);
        assert_eq!(i18n().locales("de-AT"), ["de-at", "en"]);
        let on = with_languages(i18n(), &[("de", true, 0), ("de-at", true, 0)]);
        assert_eq!(on.locales("de"), ["de", "en", "de-at"]);
        assert_eq!(on.locales("de-AT"), ["de-at", "en", "de"]);
        // A default the site has no catalog for leaves English first.
        assert_eq!(on.locales("fr"), ["en", "de", "de-at"]);
        assert_eq!(i18n().locales("fr"), ["en"]);
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        assert!(
            I18n::new(
                "en",
                &[("a", "en", r#"{"a": "1"}"#), ("b", "en", r#"{"a": "2"}"#)]
            )
            .is_err()
        );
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
        // A region that isn't a language of the site's isn't worded: any
        // number of them could be made up.
        assert_eq!(
            codes("EN-gb", "only_en", "British"),
            one("locale", "unserved_locale")
        );
        assert_eq!(
            codes("de-CH", "greet", "Grüezi"),
            one("locale", "unserved_locale")
        );
        // No control characters but line breaks and tabs.
        assert!(i18n.check_override("en", "greet", "Hi\n\t{name}").is_ok());
        for bad in ["Hi\0", "Hi\u{1b}[31m", "Hi\r\n", "Hi\u{7f}", "Hi\u{85}"] {
            assert_eq!(
                codes("en", "greet", bad),
                one("message", "invalid_characters"),
                "{bad:?}"
            );
        }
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

    /// English's catalog is served as it is. Another language's is
    /// offered: known, and served once a row switches it on or the site's
    /// default names it. A row adds a language no catalog has, switches
    /// one on or off, or moves it.
    #[test]
    fn the_served_languages_are_english_the_rows_and_the_default() {
        // Built-in only: English is served, the others are known.
        let i18n = i18n();
        assert_eq!(i18n.locales("en"), ["en"]);
        assert_eq!(known(&i18n), ["en", "de", "de-at"]);
        assert!(i18n.knows("de") && !i18n.serves("de", "en"));
        assert!(!i18n.has_locale("de-CH", "en") && !i18n.has_locale("fr", "en"));
        assert_eq!(i18n.resolve("de_AT", "en"), None);
        assert_eq!(i18n.wording_locale("de", "en"), "en");
        let german = i18n.language("de", "en").unwrap();
        assert_eq!(
            (
                german.title.as_str(),
                german.direction,
                german.builtin,
                german.stored,
                german.enabled
            ),
            ("Deutsch", Direction::Ltr, true, false, false)
        );
        assert_eq!(i18n.languages("en").len(), 3, "listed, served or not");
        // Known is enough to word it: a language is made ready first.
        assert_eq!(i18n.check_override("de", "greet", "Hallo"), Ok("de".into()));

        // The site's default serves a built-in language without a row:
        // that one, not every catalog.
        assert_eq!(i18n.site_default("DE"), "de");
        assert_eq!(i18n.locales("de"), ["de", "en"]);
        assert!(i18n.serves("de", "de") && i18n.language("de", "DE").unwrap().enabled);
        assert!(!i18n.serves("de-at", "de"));
        assert_eq!(i18n.resolve("de-CH", "de").as_deref(), Some("de"));
        assert_eq!(i18n.resolve("de_AT", "de").as_deref(), Some("de"));
        assert_eq!(i18n.wording_locale("de-AT", "de"), "de");
        assert_eq!(i18n.locales("de-AT"), ["de-at", "en"]);
        assert_eq!(i18n.resolve("de", "de-AT"), None, "the region alone");
        // A default that is no language of the site's serves nothing.
        assert_eq!(i18n.site_default("fr"), "en");
        assert_eq!(i18n.locales("fr"), ["en"]);

        // Rows switch the built-in ones on, and add one after the others
        // by its position.
        let i18n = with_languages(
            i18n,
            &[
                ("de", true, 0),
                ("de-at", true, 0),
                ("ar", true, 3),
                ("fr", true, 2),
            ],
        );
        assert_eq!(i18n.locales("en"), ["en", "de", "de-at", "fr", "ar"]);
        assert!(i18n.has_locale("de-CH", "en"));
        assert_eq!(i18n.resolve("de_AT", "en").as_deref(), Some("de-at"));
        assert_eq!(i18n.resolve("de-CH", "en").as_deref(), Some("de"));
        assert!(
            i18n.has_locale("fr-CA", "en")
                && i18n.serves("ar", "en")
                && !i18n.serves("fr-ca", "en")
        );
        assert_eq!(i18n.resolve("fr-CA", "en").as_deref(), Some("fr"));
        assert_eq!(i18n.direction("ar-EG"), Direction::Rtl);
        assert_eq!(i18n.direction("fr"), Direction::Ltr);
        let german = i18n.language("de", "en").unwrap();
        assert!(german.builtin && german.stored && german.enabled);
        let arabic = i18n.language("AR", "en").unwrap();
        assert!(!arabic.builtin && arabic.stored && arabic.enabled);
        assert_eq!(
            i18n.check_override("fr", "greet", "Salut, {name} !"),
            Ok("fr".into())
        );
        assert_eq!(i18n.check_label("l", "ar", "مدينة", 20), Ok("ar".into()));
        // The site's default first, whichever it is.
        assert_eq!(i18n.locales("fr"), ["fr", "en", "de", "de-at", "ar"]);
        assert_eq!(i18n.site_default("FR"), "fr");

        // A row switches a built-in one off: it is known and not served.
        // Its regions go with it unless they are languages of their own.
        let i18n = with_languages(
            i18n,
            &[("de", false, 0), ("de-at", true, 0), ("fr", true, 0)],
        );
        assert_eq!(i18n.locales("en"), ["en", "de-at", "fr"]);
        assert_eq!(known(&i18n), ["en", "de", "de-at", "fr"]);
        assert!(
            !i18n.has_locale("de", "en")
                && !i18n.has_locale("de-CH", "en")
                && i18n.has_locale("de-AT", "en")
        );
        assert!(i18n.knows("de") && !i18n.serves("de", "en") && !i18n.knows("de-ch"));
        // Known is enough to word it: a language is made ready first.
        assert_eq!(i18n.check_override("de", "greet", "Hallo"), Ok("de".into()));
        assert_eq!(i18n.check_label("l", "de", "Stadt", 20), Ok("de".into()));
        assert_eq!(
            i18n.check_label("l", "de-CH", "Stadt", 20)
                .unwrap_err()
                .remove(0)
                .code,
            "unserved_locale"
        );
        let german = i18n.language("de", "en").unwrap();
        assert!(german.builtin && german.stored && !german.enabled);
        assert_eq!(i18n.languages("en").len(), 4, "listed, served or not");

        // Someone whose language it is is worded in the default: the
        // served language their tag resolves to, else the site's.
        assert_eq!(i18n.wording_locale("de", "fr"), "fr");
        assert_eq!(i18n.wording_locale("de-CH", "en"), "en");
        assert_eq!(i18n.wording_locale("de_AT", "en"), "de-at");
        assert_eq!(i18n.wording_locale("fr-CA", "en"), "fr");
        assert_eq!(i18n.wording_locale("EN-us", "fr"), "en");
        assert_eq!(i18n.wording_locale("not a locale", "fr"), "fr");
        assert_eq!(i18n.wording_locale("", "pt"), "en");
        assert_eq!(i18n.resolve("en-", "en"), None, "malformed");
        assert_eq!(i18n.resolve(&format!("en-{}", "z".repeat(40)), "en"), None);

        // A default the site doesn't serve is English's place. A row
        // that switches a language off holds against the default too:
        // only a built-in language nobody decided about is served by it.
        assert_eq!(i18n.site_default("de"), "en");
        assert!(!i18n.serves("de", "de") && !i18n.language("de", "de").unwrap().enabled);
        assert_eq!(i18n.locales("de"), ["en", "de-at", "fr"]);
        assert_eq!(i18n.locales("pt"), ["en", "de-at", "fr"]);
        // English itself may be switched off where another is the default,
        // and is still worded and still the last fallback.
        let i18n = with_languages(
            i18n,
            &[
                ("en", false, 0),
                ("de", true, 0),
                ("de-at", true, 0),
                ("fr", true, 0),
            ],
        );
        assert_eq!(i18n.locales("fr"), ["fr", "de", "de-at"]);
        assert!(!i18n.has_locale("en-GB", "fr") && i18n.knows("en"));
        assert_eq!(
            i18n.check_override("en", "greet", "Hi, {name}"),
            Ok("en".into())
        );
        assert_eq!(
            i18n.translate("fr", "only_en", &[]),
            "English",
            "still the last fallback"
        );
        // With neither the configured default nor English served, the
        // default is the first language that is: always one of them.
        assert_eq!(i18n.site_default("en"), "de");
        assert_eq!(i18n.site_default("pt"), "de");
        assert_eq!(i18n.locales("en"), ["de", "de-at", "fr"]);
        assert_eq!(i18n.wording_locale("en-US", "en"), "de");

        // And with every language switched off, English is served.
        let i18n = with_languages(
            i18n,
            &[("en", false, 0), ("de", false, 0), ("de-at", false, 0)],
        );
        assert_eq!(i18n.locales("de"), ["en"]);
        assert_eq!(i18n.site_default("de"), "en");
        assert!(i18n.serves("en", "de") && i18n.language("en", "de").unwrap().enabled);

        // English switched off beside a built-in default without a row:
        // the default is what the site serves, and English stays off.
        let i18n = with_languages(i18n, &[("en", false, 0)]);
        assert_eq!(i18n.locales("de"), ["de"]);
        assert!(!i18n.serves("en", "de") && !i18n.language("en", "de").unwrap().enabled);
        // Without that default nothing is served, so English is.
        assert_eq!(i18n.locales("en"), ["en"]);
        assert!(i18n.language("en", "en").unwrap().enabled);
    }

    /// The languages a site has taken up are those with a row, on or off,
    /// and one served only by being the default. An offered one is listed
    /// after them, and what making a language the default takes is read
    /// from the rows as they are.
    #[test]
    fn adopted_languages_have_a_row_or_are_the_default() {
        let i18n = i18n();
        assert_eq!(i18n.adopted_locales("en"), ["en"]);
        assert!(!i18n.language("de", "en").unwrap().adopted());
        // Served only by being the default: no row, and adopted.
        assert_eq!(i18n.adopted_locales("de"), ["de", "en"]);
        assert!(i18n.language("de", "de").unwrap().adopted());
        assert!(!i18n.language("de-at", "de").unwrap().adopted());

        // A row, switched off or on.
        let i18n = with_languages(i18n, &[("de", false, 1), ("fr", true, 2)]);
        assert_eq!(i18n.adopted_locales("en"), ["en", "de", "fr"]);
        assert_eq!(i18n.locales("en"), ["en", "fr"]);
        assert_eq!(i18n.adopted_locales("de-AT"), ["de-at", "en", "de", "fr"]);
        // The one still offered comes after the rows, in the place it
        // would take.
        assert_eq!(known(&i18n), ["en", "de", "fr", "de-at"]);
        let offered = i18n.language("de-at", "en").unwrap();
        assert_eq!(
            (offered.position, offered.stored, offered.enabled),
            (3, false, false)
        );

        // What it takes to make each the default.
        assert_eq!(i18n.as_default("en"), Some(AsDefault::Served));
        assert_eq!(i18n.as_default("fr"), Some(AsDefault::Served));
        assert_eq!(i18n.as_default("de"), None, "its row says off");
        assert_eq!(i18n.as_default("pt"), None, "no language of the site's");
        let Some(AsDefault::Offered(taken)) = i18n.as_default("de-at") else {
            panic!("a built-in language nobody decided about is taken");
        };
        assert_eq!(
            (
                taken.locale.as_str(),
                taken.enabled,
                taken.stored,
                taken.position
            ),
            ("de-at", true, true, 3)
        );
        // English switched off is refused like any other, though the site
        // would fall back to serving it were it the default.
        let i18n = with_languages(i18n, &[("en", false, 0)]);
        assert!(i18n.serves("en", "en"));
        assert_eq!(i18n.as_default("en"), None);
        assert!(matches!(i18n.as_default("de"), Some(AsDefault::Offered(_))));
    }

    /// A language's direction is its row's, whatever its tag says.
    #[test]
    fn a_row_says_how_a_language_is_written() {
        let i18n = i18n();
        let rows = [
            ("he", Direction::Ltr),
            ("de", Direction::Rtl),
            ("ku", Direction::Rtl),
        ]
        .into_iter()
        .map(|(locale, direction)| {
            (
                locale.to_owned(),
                languages::LanguageRow::new(locale, direction, true, 1),
            )
        })
        .collect();
        i18n.languages.store(Arc::new(i18n.languages_of(rows)));
        assert_eq!(i18n.direction("he"), Direction::Ltr);
        assert_eq!(i18n.direction("he-IL"), Direction::Ltr, "its language's");
        assert_eq!(i18n.direction("de"), Direction::Rtl);
        assert_eq!(i18n.direction("de-CH"), Direction::Rtl);
        // A language of its own beside it keeps its own.
        assert_eq!(i18n.direction("de-AT"), Direction::Ltr);
        assert_eq!(i18n.direction("ku-Latn"), Direction::Rtl);
        assert_eq!(i18n.direction("ar"), Direction::Rtl, "no row: the tag's");
    }

    #[test]
    fn coverage_counts_what_a_language_words_itself() {
        let i18n = with_languages(i18n(), &[("fr", true, 1)]);
        assert_eq!(i18n.coverage("en"), (3, 3));
        assert_eq!(i18n.coverage("de"), (1, 3));
        assert_eq!(i18n.coverage("fr"), (0, 3));
        i18n.overrides.store(Arc::new(
            [(
                "fr".to_owned(),
                Arc::new(
                    [
                        ("greet".to_owned(), stored("Salut, {name} !")),
                        ("custom.motto".to_owned(), stored("Devise")),
                    ]
                    .into(),
                ),
            )]
            .into(),
        ));
        assert_eq!(
            i18n.coverage("fr"),
            (1, 3),
            "custom keys aren't the catalogs'"
        );
    }

    /// A catalog in another language is held to the English one, and no
    /// module takes the site's own prefix: a server refuses to start.
    #[test]
    fn other_languages_catalogs_are_checked_against_english() {
        let english = ("m", "en", r#"{"greet": "Hello, {name}!", "bye": "Bye"}"#);
        let refused = |locale: &'static str, json: &'static str| {
            I18n::new("en", &[english, ("m", locale, json)])
                .unwrap_err()
                .to_string()
        };
        assert!(
            I18n::new(
                "en",
                &[english, ("m", "ru", r#"{"greet": "Привет, {name}!"}"#)]
            )
            .is_ok()
        );
        // Dropping an argument is fine.
        assert!(I18n::new("en", &[english, ("m", "ru", r#"{"greet": "Привет!"}"#)]).is_ok());
        let unknown = refused("ru", r#"{"greet": "Привет!", "hello": "Привет"}"#);
        assert!(
            unknown.contains("`hello`") && unknown.contains("`ru`"),
            "{unknown}"
        );
        let argument = refused("ru", r#"{"greet": "Привет, {imya}!"}"#);
        assert!(
            argument.contains("{imya}") && argument.contains("`greet`"),
            "{argument}"
        );
        assert!(refused("en-GB", r#"{"bye": "Cheerio, {name}"}"#).contains("{name}"));
        // English may come from any module, in any order.
        assert!(
            I18n::new(
                "en",
                &[
                    ("a", "ru", r#"{"bye": "Пока"}"#),
                    ("b", "en", r#"{"bye": "Bye"}"#)
                ]
            )
            .is_ok()
        );
        let custom = I18n::new("en", &[("m", "en", r#"{"custom.title": "Ours"}"#)])
            .unwrap_err()
            .to_string();
        assert!(
            custom.contains("`custom.title`") && custom.contains("`m`"),
            "{custom}"
        );
    }

    #[test]
    fn custom_keys_are_the_sites_own_and_take_no_arguments() {
        let i18n = i18n();
        assert_eq!(
            i18n.check_override("de", "custom.pages.about", "Über uns"),
            Ok("de".into())
        );
        assert!(i18n.is_editable_key("custom.x") && i18n.is_editable_key("greet"));
        assert!(!i18n.is_editable_key("form.fields.hobby") && !i18n.is_editable_key("custom."));
        let code = |key: &str, message: &str| {
            let mut errors = i18n.check_override("en", key, message).unwrap_err();
            assert_eq!(errors.len(), 1, "{errors:?}");
            let e = errors.remove(0);
            (e.field, e.code)
        };
        let of = |f: &str, c: &str| (f.to_owned(), c.to_owned());
        assert_eq!(
            code("custom.x", "Hi {name}"),
            of("message", "invalid_placeholder")
        );
        assert_eq!(
            code("custom.x", "Open {"),
            of("message", "invalid_placeholder")
        );
        assert_eq!(code("custom.x", " "), of("message", "required"));
        assert_eq!(code("custom.", "Hi"), of("key", "invalid_key"));
        assert_eq!(code("custom.a b", "Hi"), of("key", "invalid_key"));
        assert_eq!(code("custom.a:b", "Hi"), of("key", "invalid_key"));
        assert_eq!(
            code(&format!("custom.{}", "x".repeat(194)), "Hi"),
            of("key", "invalid_key")
        );
        assert!(
            i18n.check_override("en", &format!("custom.{}", "x".repeat(193)), "Hi")
                .is_ok()
        );
        assert_eq!(code("form.fields.hobby", "Hobby"), of("key", "unknown_key"));
        assert!(i18n.check_override("en", "custom.x", "a {{b}}").is_ok());
    }

    /// `i18n()` with French added and some of the site's wording.
    fn worded() -> I18n {
        let i18n = with_languages(
            i18n().with_labels(vec![("fields", "form.fields.")]),
            &[("fr", true, 1)],
        );
        let mut catalogs: HashMap<String, HashMap<String, Stored>> = HashMap::new();
        for (locale, key, message) in [
            ("en", "custom.motto", "Fair winds"),
            ("en", "form.fields.boat", "Boat"),
            ("de", "only_en", "Nur Englisch"),
            ("de", "custom.motto", "Guten Wind"),
            ("fr", "greet", "Salut, {name} !"),
            ("fr", "custom.promo", "Soldes"),
        ] {
            catalogs
                .entry(locale.to_owned())
                .or_default()
                .insert(key.to_owned(), stored(message));
        }
        i18n.overrides.store(Arc::new(
            catalogs
                .into_iter()
                .map(|(l, c)| (l, Arc::new(c)))
                .collect(),
        ));
        i18n
    }

    fn listed(i18n: &I18n, locale: &str, filter: KeyFilter<'_>) -> Vec<String> {
        i18n.keys(
            locale,
            &KeyFilter {
                limit: if filter.limit == 0 { 100 } else { filter.limit },
                ..filter
            },
        )
        .into_iter()
        .map(|k| k.key)
        .collect()
    }

    #[test]
    fn keys_are_listed_with_what_a_language_says() {
        let i18n = worded();
        let all = KeyFilter::default();
        // Every built-in key, and every custom key and module's label
        // whatever language words it.
        assert_eq!(
            listed(&i18n, "de", all),
            [
                "braces",
                "custom.motto",
                "custom.promo",
                "form.fields.boat",
                "greet",
                "only_en"
            ]
        );
        let german = i18n.keys("de", &KeyFilter { limit: 100, ..all });
        let key = |name: &str| german.iter().find(|k| k.key == name).unwrap();
        let greet = key("greet");
        assert_eq!(
            (
                greet.module.as_deref(),
                greet.arguments.as_slice(),
                greet.english.as_deref(),
                greet.builtin.as_deref(),
                greet.message.as_deref(),
                greet.source,
                greet.editable,
            ),
            (
                Some("greeter"),
                &["name".to_owned()][..],
                Some("Hello, {name}!"),
                Some("Hallo, {name}!"),
                None,
                None,
                true
            )
        );
        let only = key("only_en");
        assert_eq!(
            (
                only.builtin.as_deref(),
                only.message.as_deref(),
                only.source
            ),
            (None, Some("Nur Englisch"), Some(MessageSource::Admin))
        );
        assert!(only.updated_at.is_some() && only.arguments.is_empty());
        assert_eq!(key("braces").module.as_deref(), Some("braces"));
        let motto = key("custom.motto");
        assert_eq!(
            (
                motto.module.as_deref(),
                motto.english.as_deref(),
                motto.message.as_deref(),
                motto.editable
            ),
            (Some("custom"), Some("Fair winds"), Some("Guten Wind"), true)
        );
        // Worded in French alone: no English to show.
        let promo = key("custom.promo");
        assert_eq!(
            (promo.english.as_deref(), promo.message.as_deref()),
            (None, None)
        );
        // A module's label: listed, not this API's to set, and no orphan.
        let boat = key("form.fields.boat");
        assert_eq!(
            (
                boat.module.as_deref(),
                boat.english.as_deref(),
                boat.editable,
                boat.orphaned
            ),
            (Some("fields"), Some("Boat"), false, false)
        );
        assert!(german.iter().all(|k| k.locale == "de" && !k.stale));

        // What's left to translate: built-in and custom keys only.
        let missing = KeyFilter {
            state: KeyState::Missing,
            ..all
        };
        assert_eq!(listed(&i18n, "de", missing), ["braces", "custom.promo"]);
        assert_eq!(
            listed(&i18n, "fr", missing),
            ["braces", "custom.motto", "only_en"]
        );
        assert_eq!(listed(&i18n, "en", missing), ["custom.promo"]);
        let overridden = KeyFilter {
            state: KeyState::Overridden,
            ..all
        };
        assert_eq!(listed(&i18n, "de", overridden), ["custom.motto", "only_en"]);
        assert_eq!(
            listed(&i18n, "en", overridden),
            ["custom.motto", "form.fields.boat"]
        );

        // By module.
        let module = |m: &'static str| KeyFilter {
            module: Some(m),
            ..all
        };
        assert_eq!(listed(&i18n, "de", module("greeter")), ["greet", "only_en"]);
        assert_eq!(
            listed(&i18n, "de", module("custom")),
            ["custom.motto", "custom.promo"]
        );
        assert!(listed(&i18n, "de", module("nope")).is_empty());
        let modules: Vec<(String, usize)> = i18n
            .key_modules()
            .into_iter()
            .map(|m| (m.module, m.keys))
            .collect();
        assert_eq!(
            modules,
            [
                ("braces".to_owned(), 1),
                ("custom".to_owned(), 2),
                ("greeter".to_owned(), 2)
            ]
        );

        // Search: the key, the English message, the language's own
        // built-in message and the site's wording, whatever the case.
        let q = |q: &'static str| KeyFilter { q: Some(q), ..all };
        assert_eq!(listed(&i18n, "de", q("ONLY")), ["only_en"]);
        assert_eq!(listed(&i18n, "de", q("hello")), ["greet"]);
        assert_eq!(listed(&i18n, "de", q("hallo")), ["greet"]);
        assert_eq!(listed(&i18n, "de", q("nur eng")), ["only_en"]);
        assert_eq!(listed(&i18n, "fr", q("SALUT")), ["greet"]);
        assert!(
            listed(&i18n, "fr", q("hallo")).is_empty(),
            "German's, not French's"
        );
        assert_eq!(listed(&i18n, "de", q("  ")).len(), 6, "blank is no search");
        assert_eq!(
            listed(
                &i18n,
                "fr",
                KeyFilter {
                    q: Some("e"),
                    state: KeyState::Missing,
                    ..all
                }
            ),
            ["braces", "only_en"]
        );

        // Pages by key, none twice.
        let mut seen = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = listed(
                &i18n,
                "de",
                KeyFilter {
                    after: after.as_deref(),
                    limit: 2,
                    ..all
                },
            );
            let Some(last) = page.last().cloned() else {
                break;
            };
            seen.extend(page);
            after = Some(last);
        }
        assert_eq!(seen, listed(&i18n, "de", all));
    }

    /// Stored messages nothing answers with are orphans: listed apart,
    /// in no catalog and no lookup. And one that names an argument its
    /// key no longer takes is flagged.
    #[test]
    fn orphans_and_stale_wording_are_told_apart() {
        let i18n = with_languages(
            i18n().with_labels(vec![("fields", "form.fields."), ("fields", "list.")]),
            &[("fr", true, 1)],
        );
        let mut catalogs: HashMap<String, HashMap<String, Stored>> = HashMap::new();
        for (locale, key, message) in [
            // A key a release renamed, and one never anyone's.
            ("de", "greeting.old", "Alt"),
            ("de", "custom.", "Leer"),
            // Fine ones beside them.
            ("de", "only_en", "Nur Englisch"),
            ("de", "custom.motto", "Guter Wind"),
            ("de", "list.Boats.1", "Schaluppe"),
            // Stale: an argument the key doesn't take, a broken one, and
            // arguments where none are taken.
            ("fr", "greet", "Salut, {nom} !"),
            ("fr", "only_en", "Anglais {"),
            ("fr", "custom.motto", "Bon vent, {name}"),
            ("fr", "form.fields.boat", "Bateau {x}"),
            // Locales the site doesn't know: a region and a language.
            ("de-ch", "greet", "Grüezi, {name}!"),
            ("pt", "custom.motto", "Bons ventos"),
            ("pt", "form.fields.boat", "Barco"),
        ] {
            catalogs
                .entry(locale.to_owned())
                .or_default()
                .insert(key.to_owned(), stored(message));
        }
        i18n.overrides.store(Arc::new(
            catalogs
                .into_iter()
                .map(|(l, c)| (l, Arc::new(c)))
                .collect(),
        ));
        assert!(i18n.is_orphan("de", "greeting.old") && i18n.is_orphan("de-ch", "greet"));
        assert!(!i18n.is_orphan("de", "list.Boats.1") && !i18n.is_orphan("de", "greet"));
        assert_eq!(i18n.key_kind("list.Boats.1"), KeyKind::Label("fields"));
        assert_eq!(i18n.key_kind("list."), KeyKind::Unknown);
        assert_eq!(i18n.key_kind("greet"), KeyKind::Builtin("greeter"));

        let orphaned = KeyFilter {
            state: KeyState::Orphaned,
            ..KeyFilter::default()
        };
        assert_eq!(listed(&i18n, "de", orphaned), ["custom.", "greeting.old"]);
        assert!(listed(&i18n, "fr", orphaned).is_empty());
        // Of a locale the site doesn't know, everything stored.
        assert_eq!(listed(&i18n, "de-ch", orphaned), ["greet"]);
        assert_eq!(
            listed(&i18n, "pt", orphaned),
            ["custom.motto", "form.fields.boat"]
        );
        let all: Vec<(String, String)> = i18n
            .orphans(None, 100)
            .into_iter()
            .map(|k| {
                assert!(k.orphaned && !k.editable, "{k:?}");
                (k.locale, k.key)
            })
            .collect();
        let at = |l: &str, k: &str| (l.to_owned(), k.to_owned());
        assert_eq!(
            all,
            [
                at("de", "custom."),
                at("de", "greeting.old"),
                at("de-ch", "greet"),
                at("pt", "custom.motto"),
                at("pt", "form.fields.boat"),
            ]
        );
        // Paged by locale and key, none twice.
        let mut seen = Vec::new();
        let mut after: Option<(String, String)> = None;
        loop {
            let page = i18n.orphans(after.as_ref().map(|(l, k)| (l.as_str(), k.as_str())), 2);
            let Some(last) = page.last() else { break };
            after = Some((last.locale.clone(), last.key.clone()));
            seen.extend(page.into_iter().map(|k| (k.locale, k.key)));
        }
        assert_eq!(seen, all);

        // A language's own listing shows its orphans, flagged, and not
        // those of others; what's left to translate never has one.
        let german = i18n.keys(
            "de",
            &KeyFilter {
                limit: 100,
                ..KeyFilter::default()
            },
        );
        let flags: Vec<(&str, bool, bool)> = german
            .iter()
            .map(|k| (k.key.as_str(), k.orphaned, k.editable))
            .collect();
        assert_eq!(
            flags,
            [
                ("braces", false, true),
                ("custom.", true, false),
                ("custom.motto", false, true),
                ("form.fields.boat", false, false),
                ("greet", false, true),
                ("greeting.old", true, false),
                ("list.Boats.1", false, false),
                ("only_en", false, true),
            ]
        );
        let missing = KeyFilter {
            state: KeyState::Missing,
            ..KeyFilter::default()
        };
        assert_eq!(listed(&i18n, "de", missing), ["braces"]);
        assert_eq!(
            i18n.key_modules().len(),
            3,
            "custom counts known locales' keys"
        );

        // No catalog carries an orphan, and no lookup answers one.
        let catalog = i18n.catalog("de");
        assert!(!catalog.contains_key("greeting.old") && !catalog.contains_key("custom."));
        assert_eq!(catalog["custom.motto"], "Guter Wind");
        assert_eq!(catalog["list.Boats.1"], "Schaluppe");
        assert_eq!(i18n.catalog("de-ch")["greet"], "Hallo, {name}!", "German's");
        assert_eq!(
            i18n.translate("de-CH", "greet", &[("name", "Ana")]),
            "Hallo, Ana!"
        );
        assert_eq!(i18n.message("pt", "custom.motto"), None);
        assert!(!i18n.catalog("pt").contains_key("form.fields.boat"));
        assert!(!i18n.export("de", false, "en").contains_key("greeting.old"));

        // Stale wording is flagged where it is listed.
        let french = i18n.keys(
            "fr",
            &KeyFilter {
                limit: 100,
                ..KeyFilter::default()
            },
        );
        let stale: Vec<&str> = french
            .iter()
            .filter(|k| k.stale)
            .map(|k| k.key.as_str())
            .collect();
        assert_eq!(
            stale,
            ["custom.motto", "form.fields.boat", "greet", "only_en"]
        );
        assert!(german.iter().all(|k| !k.stale));
    }

    #[test]
    fn a_translators_file_goes_out_and_is_checked_coming_in() {
        let i18n = worded();
        let export = |locale: &str, missing: bool| -> Vec<(String, String)> {
            i18n.export(locale, missing, "en").into_iter().collect()
        };
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        // Its own messages, built in or the site's, and no other API's.
        assert_eq!(
            export("de", false),
            [
                pair("custom.motto", "Guten Wind"),
                pair("greet", "Hallo, {name}!"),
                pair("only_en", "Nur Englisch")
            ]
        );
        // What it lacks, with the text to translate: English, or for a
        // custom key English doesn't word, whichever language does (the
        // default's first).
        assert_eq!(
            export("de", true),
            [
                pair("braces", "{{literal}} {missing}"),
                pair("custom.promo", "Soldes")
            ]
        );
        assert_eq!(
            i18n.export("en", true, "fr")
                .into_iter()
                .collect::<Vec<_>>(),
            [pair("custom.promo", "Soldes")]
        );
        assert_eq!(
            export("FR", true),
            [
                pair("braces", "{{literal}} {missing}"),
                pair("custom.motto", "Fair winds"),
                pair("only_en", "English")
            ]
        );

        let file = |entries: &[(&str, &str)]| -> BTreeMap<String, String> {
            entries
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect()
        };
        // What says the built-in message is removed, the rest is set.
        let entries = file(&[
            ("greet", "Hallo, {name}!"),
            ("only_en", "Nur auf Englisch"),
            ("custom.new", "Neu"),
        ]);
        let checked = i18n.check_import("de", &entries).unwrap();
        assert_eq!(
            checked.set,
            [("custom.new", "Neu"), ("only_en", "Nur auf Englisch")]
        );
        assert_eq!(checked.remove, ["greet"]);
        // Every refused entry is named by its key.
        let entries = file(&[
            ("greet", "Hallo, {nmae}!"),
            ("only_en", " "),
            ("braces", "fine"),
            ("form.fields.boat", "Boot"),
            ("custom.x", "{y}"),
            ("nope", "x"),
        ]);
        let problems: Vec<(String, String)> = i18n
            .check_import("de", &entries)
            .unwrap_err()
            .into_iter()
            .map(|e| (e.field, e.code))
            .collect();
        assert_eq!(
            problems,
            [
                pair("custom.x", "invalid_placeholder"),
                pair("form.fields.boat", "unknown_key"),
                pair("greet", "unknown_argument"),
                pair("nope", "unknown_key"),
                pair("only_en", "required"),
            ]
        );
    }

    const ITEMS_EN: &str = "{count, plural, one {# item} other {# items}}";
    const ITEMS_PT: &str = "{count, plural, one {# item} many {# de itens} other {# itens}}";
    const FILES_RU: &str =
        "{count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}}";

    /// English, Russian and Portuguese catalogs that count, with Brazilian
    /// Portuguese and a language no one's rules know added by the site.
    fn counting(overrides: &[(&str, &str, &str)]) -> I18n {
        let english = format!(
            r#"{{"items": "{ITEMS_EN}", "files": "{{count, plural, one {{# file}} other {{# files}}}}", "plain": "Hello, {{name}}!"}}"#
        );
        let russian = format!(r#"{{"files": "{FILES_RU}"}}"#);
        let portuguese = format!(r#"{{"items": "{ITEMS_PT}"}}"#);
        let sources = [
            ("m", "en", &*english.leak()),
            ("m", "ru", &*russian.leak()),
            ("m", "pt", &*portuguese.leak()),
        ];
        let i18n = with_languages(
            I18n::new("en", &sources).unwrap(),
            &[("pt-br", true, 5), ("qqq", true, 6)],
        );
        with_overrides(i18n, overrides)
    }

    /// A plural's branch is chosen by the rules of the language its
    /// message is written in, wherever along the fallbacks that is.
    #[test]
    fn a_plural_is_chosen_by_the_language_of_its_message() {
        let i18n = counting(&[]);
        let count = |locale: &str, key: &str, n: &str| i18n.translate(locale, key, &[("count", n)]);
        for (n, expected) in [
            ("0", "0 файлов"),
            ("1", "1 файл"),
            ("2", "2 файла"),
            ("5", "5 файлов"),
            ("11", "11 файлов"),
            ("21", "21 файл"),
            ("22", "22 файла"),
            ("25", "25 файлов"),
            ("101", "101 файл"),
        ] {
            assert_eq!(count("ru", "files", n), expected);
            assert_eq!(count("ru-RU", "files", n), expected);
        }
        for (n, expected) in [
            ("0", "0 files"),
            ("1", "1 file"),
            ("2", "2 files"),
            ("21", "21 files"),
            ("101", "101 files"),
        ] {
            assert_eq!(count("en", "files", n), expected);
        }
        // Russian has no message for `items`: English's, by English's
        // rules. By Russian's, 21 and 101 would be "item".
        for (n, expected) in [
            ("1", "1 item"),
            ("2", "2 items"),
            ("21", "21 items"),
            ("101", "101 items"),
            ("0", "0 items"),
        ] {
            assert_eq!(count("ru", "items", n), expected);
        }
        // Brazilian Portuguese has Portuguese's message, where 0 is one.
        assert_eq!(count("pt-br", "items", "0"), "0 item");
        assert_eq!(count("pt-br", "items", "2"), "2 itens");
        assert_eq!(count("pt-br", "items", "1000000"), "1000000 de itens");
        assert_eq!(count("pt-br", "files", "0"), "0 files");
        // Nothing to choose by: as written.
        assert_eq!(i18n.translate("en", "items", &[]), ITEMS_EN);
        assert_eq!(count("en", "items", "a few"), "a few items");

        let i18n = counting(&[
            // The site's own wording is in the language it is stored for.
            (
                "ru",
                "items",
                "{count, plural, one {# вещь} few {# вещи} many {# вещей} other {# вещи}}",
            ),
            // Rules Brazilian Portuguese doesn't have are Portuguese's.
            (
                "pt-br",
                "files",
                "{count, plural, one {# arquivo} other {# arquivos}}",
            ),
            // A language no rules know: `other`, or an exact number.
            (
                "qqq",
                "files",
                "{count, plural, =1 {one qqq} one {# q} other {# qs}}",
            ),
        ]);
        let count = |locale: &str, key: &str, n: &str| i18n.translate(locale, key, &[("count", n)]);
        assert_eq!(count("ru", "items", "21"), "21 вещь");
        assert_eq!(count("ru", "items", "3"), "3 вещи");
        assert_eq!(count("pt-br", "files", "0"), "0 arquivo");
        assert_eq!(count("pt-br", "files", "2"), "2 arquivos");
        assert_eq!(count("qqq", "files", "1"), "one qqq");
        assert_eq!(count("qqq", "files", "21"), "21 qs");
        assert_eq!(count("qqq", "items", "1"), "1 item");
    }

    /// A catalog says which of its messages with a plural it borrowed,
    /// and from which language.
    #[test]
    fn a_catalog_names_the_language_of_a_borrowed_plural() {
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let plurals = |i18n: &I18n, locale: &str| -> Vec<(String, String)> {
            let (messages, plurals) = i18n.catalog_with_plurals(locale);
            assert_eq!(messages, i18n.catalog(locale));
            assert!(plurals.keys().all(|k| messages.contains_key(k)));
            plurals.into_iter().collect()
        };
        let i18n = counting(&[]);
        assert_eq!(plurals(&i18n, "en"), []);
        // Its own `files`; English's `items`. `plain` has no plural.
        assert_eq!(plurals(&i18n, "ru"), [pair("items", "en")]);
        assert_eq!(plurals(&i18n, "RU"), [pair("items", "en")]);
        assert_eq!(
            plurals(&i18n, "pt-br"),
            [pair("files", "en"), pair("items", "pt")]
        );
        assert_eq!(plurals(&i18n, "pt"), [pair("files", "en")]);
        assert_eq!(
            plurals(&i18n, "qqq"),
            [pair("files", "en"), pair("items", "en")]
        );

        let i18n = counting(&[
            (
                "ru",
                "items",
                "{count, plural, one {# вещь} few {# вещи} many {# вещей} other {# вещи}}",
            ),
            ("en", "plain", "{name, plural, other {Hello}}"),
            ("pt-br", "files", "Arquivos: {count}"),
        ]);
        assert_eq!(plurals(&i18n, "en"), []);
        assert_eq!(plurals(&i18n, "ru"), [pair("plain", "en")]);
        assert_eq!(
            plurals(&i18n, "pt-br"),
            [pair("items", "pt"), pair("plain", "en")]
        );
    }

    /// A catalog that couldn't be shown as meant stops the server: a
    /// message that can't be read, or a plural without a form its
    /// language uses.
    #[test]
    fn built_in_plurals_are_checked_against_their_language() {
        let refused = |sources: &[(&'static str, &'static str, &'static str)]| {
            I18n::new("en", sources).unwrap_err().to_string()
        };
        let english = (
            "m",
            "en",
            r#"{"files": "{count, plural, one {# file} other {# files}}"}"#,
        );
        assert!(
            I18n::new(
                "en",
                &[
                    english,
                    (
                        "m",
                        "ru",
                        r#"{"files": "{count, plural, one {# файл} few {# файла} many {# файлов} other {# файла}}"}"#
                    )
                ]
            )
            .is_ok()
        );
        let few = refused(&[
            english,
            (
                "m",
                "ru",
                r#"{"files": "{count, plural, one {# файл} many {# файлов} other {# файла}}"}"#,
            ),
        ]);
        assert!(
            few.contains("`few`") && few.contains("`files`") && few.contains("`ru`"),
            "{few}"
        );
        // An exact number is not the category's form.
        let many = refused(&[
            english,
            (
                "m",
                "ru",
                r#"{"files": "{count, plural, =5 {пять} one {# файл} few {# файла} other {# файла}}"}"#,
            ),
        ]);
        assert!(many.contains("`many`"), "{many}");
        let one = refused(&[(
            "m",
            "en",
            r#"{"files": "{count, plural, other {# files}}"}"#,
        )]);
        assert!(one.contains("`one`") && one.contains("`en`"), "{one}");
        // A region is held to its language's rules.
        let region = refused(&[
            english,
            (
                "m",
                "ru-ua",
                r#"{"files": "{count, plural, one {a} other {b}}"}"#,
            ),
        ]);
        assert!(region.contains("`few`"), "{region}");
        // A language with one form needs only `other`.
        assert!(
            I18n::new(
                "en",
                &[
                    english,
                    ("m", "ja", r#"{"files": "{count, plural, other {#}}"}"#)
                ]
            )
            .is_ok()
        );
        let other = refused(&[("m", "en", r#"{"files": "{count, plural, one {# file}}"}"#)]);
        assert!(
            other.contains("`other`") && other.contains("`files`"),
            "{other}"
        );
        let open = refused(&[("m", "en", r#"{"greet": "Hello, {name"}"#)]);
        assert!(open.contains("`greet`"), "{open}");
        let spaced = refused(&[("m", "en", r#"{"greet": "Hello, { name }"}"#)]);
        assert!(spaced.contains("`greet`"), "{spaced}");
        // A plural on an argument English doesn't take.
        let argument = refused(&[
            ("m", "en", r#"{"greet": "Hello"}"#),
            (
                "m",
                "ru",
                r#"{"greet": "{n, plural, one {a} few {b} many {c} other {d}}"}"#,
            ),
        ]);
        assert!(argument.contains("{n}"), "{argument}");
    }

    #[test]
    fn plurals_are_checked_before_they_are_stored() {
        let i18n = counting(&[]);
        let code = |key: &str, message: &str| -> Vec<(String, String)> {
            i18n.check_message(key, message)
                .into_iter()
                .map(|e| (e.field, e.code))
                .collect()
        };
        let one = |code: &str| vec![("message".to_owned(), code.to_owned())];
        for good in [
            "{count, plural, other {#}}",
            "} {count, plural, other {#}} {{count}",
            "{count,plural,=0{none}one{# item}other{# items}}",
            "{count, plural, zero {a} one {b} two {c} few {d} many {e} other {f} =0 {g} =1 {h} =2 {i} =3 {j} =4 {k} =5 {l}}",
            "{count} {count, plural, other {{count} {{ ##}} and {count, plural, one {x} other {y}}",
        ] {
            assert_eq!(code("items", good), [], "{good}");
        }
        for bad in [
            "{count, plural, one {# item}}",
            "{count, plural, one {a} one {b} other {c}}",
            "{count, plural, some {a} other {c}}",
            "{count, plural, other {a } b}}",
            "{count, plural, other {{count, plural, other {x}}}}",
            "{count, plural, other {{}}}",
            "{count, plural, =01 {a} other {c}}",
            "{count, plural, other {a {{b}} c}}",
            "{count, plural, other {c}} }",
            "{count, plural, other {c}",
            "{count, select, other {c}}",
            "{count, plural, =1{a} =2{a} =3{a} =4{a} =5{a} =6{a} =7{a} =8{a} =9{a} =10{a} =11{a} =12{a} other{b}}",
        ] {
            assert_eq!(code("items", bad), one("invalid_plural"), "{bad}");
        }
        // What is wrong is said.
        let said = |message: &str| i18n.check_message("items", message).remove(0).message;
        assert!(said("{count, plural, one {a}}").contains("`other`"));
        assert!(said("{count, plural, one {a} one {b} other {c}}").contains("`one` twice"));
        let unknown = said("{count, plural, some {a} other {c}}");
        assert!(
            unknown.contains("`some`")
                && unknown.contains("`zero`, `one`, `two`, `few`, `many`, `other`"),
            "{unknown}"
        );
        assert!(said("{count, plural, other {a } b}}").contains("can't hold a `}`"));
        assert!(
            said("{count, plural, other {{count, plural, other {x}}}}").contains("another plural")
        );
        assert!(said("{count, plural, =1{a} =2{a} =3{a} =4{a} =5{a} =6{a} =7{a} =8{a} =9{a} =10{a} =11{a} =12{a} other{b}}").contains("at most 12"));
        // A plural chooses by an argument the key takes, and names only
        // those in its branches.
        assert_eq!(
            code("items", "{total, plural, other {#}}"),
            one("unknown_argument")
        );
        assert_eq!(
            code("items", "{count, plural, other {# of {total}}}"),
            one("unknown_argument")
        );
        assert_eq!(code("plain", "{name, plural, other {Hello}}"), []);
        // A key of the site's own takes no arguments, so no plural.
        assert_eq!(
            code("custom.x", "{count, plural, other {#}}"),
            one("invalid_placeholder")
        );
        assert_eq!(
            code("custom.x", "{count, plural, one {#}}"),
            one("invalid_plural")
        );
        assert_eq!(
            i18n.check_label("labels.en", "en", "{n, plural, other {x}}", 100)
                .unwrap_err()
                .remove(0)
                .code,
            "invalid_placeholder"
        );
        // A translator's file is held to the same.
        let entries: BTreeMap<String, String> = [
            (
                "items",
                "{count, plural, one {# вещь} few {# вещи} many {# вещей} other {# вещи}}",
            ),
            ("files", "{count, plural, one {# файл} few {# файла}}"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let refused = i18n.check_import("ru", &entries).unwrap_err();
        assert_eq!(refused.len(), 1);
        assert_eq!(
            (refused[0].field.as_str(), refused[0].code.as_str()),
            ("files", "invalid_plural")
        );
        // What a release left malformed is flagged, not shown as a plural.
        assert!(stale_arguments(&i18n, "items", "{count, plural, one {#}}"));
        assert!(!stale_arguments(&i18n, "items", ITEMS_EN));
        assert_eq!(
            i18n.keys(
                "en",
                &KeyFilter {
                    limit: 10,
                    ..KeyFilter::default()
                }
            )
            .into_iter()
            .map(|k| (k.key, k.arguments))
            .collect::<Vec<_>>(),
            [
                ("files".to_owned(), vec!["count".to_owned()]),
                ("items".to_owned(), vec!["count".to_owned()]),
                ("plain".to_owned(), vec!["name".to_owned()]),
            ]
        );
    }

    /// What a stricter check would refuse today but is stored (from an
    /// older release, or written past the API) is shown as written.
    #[test]
    fn a_stored_malformed_plural_is_shown_as_written() {
        let open = "{count, plural, one {# вещь} few {# вещи}";
        let i18n = counting(&[
            ("ru", "items", open),
            ("en", "files", "{count, plural, other {a {{b}} c}}"),
            ("en", "items", "{count, plural, one {# item}}"),
            ("pt-br", "plain", "{name, plurals, other {x}} {name}"),
        ]);
        assert_eq!(i18n.translate("ru", "items", &[("count", "3")]), open);
        assert_eq!(i18n.translate("ru", "items", &[]), open);
        // Read as the plural it is, with the text left after it.
        assert_eq!(i18n.translate("en", "files", &[("count", "1")]), "a {b c}}");
        assert_eq!(
            i18n.translate("en", "items", &[("count", "1")]),
            "{count, plural, one {# item}}"
        );
        assert_eq!(
            i18n.translate("pt-br", "plain", &[("name", "Ana")]),
            "{name, plurals, other {x}} Ana"
        );
        assert!(stale_arguments(&i18n, "items", open));
        assert!(stale_arguments(
            &i18n,
            "files",
            "{count, plural, other {a {{b}} c}}"
        ));
        // Only a plural that is read as one has its language named.
        let (_, plurals) = i18n.catalog_with_plurals("qqq");
        assert_eq!(
            plurals.into_iter().collect::<Vec<_>>(),
            [("files".to_owned(), "en".to_owned())]
        );
    }

    #[test]
    fn a_language_has_the_forms_its_plurals_are_written_with() {
        let i18n = counting(&[]);
        assert_eq!(i18n.plural_forms("ru"), ["one", "few", "many", "other"]);
        assert_eq!(i18n.plural_forms("RU_ua"), ["one", "few", "many", "other"]);
        assert_eq!(i18n.plural_forms("en"), ["one", "other"]);
        assert_eq!(i18n.plural_forms("pt-br"), ["one", "many", "other"]);
        assert_eq!(i18n.plural_forms("sr-Latn"), ["one", "few", "other"]);
        assert_eq!(i18n.plural_forms("ja"), ["other"]);
        assert_eq!(i18n.plural_forms("qqq"), ["other"]);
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
