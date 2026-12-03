//! Every message key as an admin words it (UNA's Polyglot, its Keys): the
//! built-in keys with what a locale says for each, the site's own keys
//! under `custom.`, and the stored messages other APIs own. All of it is
//! answered from the catalogs and the overrides servers keep in memory.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_core::FieldError;

use super::{
    CUSTOM_MODULE, Catalogs, I18n, KeyKind, MAX_CUSTOM_KEYS, MessageSource, Stored, argument_names,
    is_custom_key, normalize, stale_arguments,
};

/// One message key, with what a locale says for it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MessageKey {
    /// The locale this is the wording of.
    pub locale: String,
    pub key: String,
    /// The module whose catalog declares the key, or which words it as a
    /// label through its own API (a custom profile field's, by `fields`);
    /// `custom` for the site's own keys; `null` for an orphan's.
    pub module: Option<String>,
    /// The arguments the message takes, written `{name}` in it.
    pub arguments: Vec<String>,
    /// The built-in English message; for a key no catalog declares, the
    /// site's English one, `null` when it has none.
    pub english: Option<String>,
    /// The message the binary ships for this locale itself, without
    /// fallbacks; `null` when it ships none.
    pub builtin: Option<String>,
    /// The site's own wording in this locale; `null` when it has none.
    pub message: Option<String>,
    /// Who wrote `message`.
    pub source: Option<MessageSource>,
    /// When `message` was last written.
    pub updated_at: Option<DateTime<Utc>>,
    /// Whether `PUT /admin/i18n/{locale}/{key}` may set it: a built-in or
    /// custom key in one of the site's languages. A module's label is
    /// changed where it was made; an orphan can only be deleted.
    pub editable: bool,
    /// A stored message nothing answers with: its key is neither built
    /// in, nor the site's own, nor a module's label (a release renamed
    /// it), or its locale isn't one of the site's languages. No catalog
    /// carries it; `DELETE /admin/i18n/{locale}/{key}` removes it.
    pub orphaned: bool,
    /// `message` names an argument the key doesn't take (any more): it
    /// would be shown as written, `{name}`. Stored messages aren't checked
    /// again when a release changes a built-in one.
    pub stale: bool,
}

/// What a listing of one locale's keys reads each key against.
struct Listing<'a> {
    locale: &'a str,
    filter: &'a KeyFilter<'a>,
    known: bool,
    own: Option<&'a HashMap<String, Stored>>,
    english_overrides: Option<&'a HashMap<String, Stored>>,
    builtin: Option<&'a HashMap<String, String>>,
    english: Option<&'a HashMap<String, String>>,
    q: Option<String>,
}

/// Which keys a listing wants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeyState {
    /// Every key.
    #[default]
    All,
    /// Built-in and custom keys the locale words neither in its built-in
    /// catalog nor by an override: what's left to translate.
    Missing,
    /// Keys the site has its own wording for in the locale.
    Overridden,
    /// Stored messages nothing answers with, to delete.
    Orphaned,
}

/// What a listing of keys is narrowed by.
#[derive(Debug, Clone, Copy, Default)]
pub struct KeyFilter<'a> {
    /// Part of the key, the English message or the locale's own, whatever
    /// its case.
    pub q: Option<&'a str>,
    /// Keys this module's catalog declares; `custom` for the site's own.
    pub module: Option<&'a str>,
    pub state: KeyState,
    /// Keys sorting after this one.
    pub after: Option<&'a str>,
    pub limit: usize,
}

/// A module and how many keys its catalogs declare.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ModuleKeys {
    /// `custom` for the keys the site made up.
    pub module: String,
    pub keys: usize,
}

impl I18n {
    /// Keys in order, narrowed by `filter`, with what `locale` (normalized)
    /// says for each: at most `filter.limit` of them. Every built-in key,
    /// every custom key and module's label worded in any of the site's
    /// languages (one worded in one language is to be worded in the
    /// others), and the orphans stored for this locale. For a locale the
    /// site doesn't know, everything stored for it, all of it orphaned.
    pub fn keys(&self, locale: &str, filter: &KeyFilter<'_>) -> Vec<MessageKey> {
        let overrides = self.overrides.load();
        let known = self.knows(locale);
        let own = overrides.get(locale).map(|c| &**c);
        let listing = Listing {
            locale,
            filter,
            known,
            own,
            english_overrides: self.worded(&overrides, &self.default_locale),
            builtin: self.builtin.get(locale).filter(|_| known),
            english: self.builtin.get(&self.default_locale),
            q: filter
                .q
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(str::to_lowercase),
        };
        let stored = self.stored_keys(&overrides, own, known);
        let mut found = Vec::new();
        let declared: &[String] = if known { &self.english_keys } else { &[] };
        let mut declared = declared.iter().map(String::as_str).peekable();
        let mut stored = stored.into_iter().peekable();
        loop {
            // Two sorted runs without a key in common, merged.
            let key = match (declared.peek(), stored.peek()) {
                (Some(d), Some(s)) if d <= s => declared.next(),
                (Some(_), Some(_)) | (None, Some(_)) => stored.next(),
                (Some(_), None) => declared.next(),
                (None, None) => None,
            };
            let Some(key) = key else { break };
            if filter.after.is_some_and(|after| key <= after) {
                continue;
            }
            let Some(entry) = self.listed_key(&listing, key) else {
                continue;
            };
            found.push(entry);
            if found.len() >= filter.limit {
                break;
            }
        }
        found
    }

    /// The stored keys a listing of `locale` takes in besides the declared
    /// ones, sorted.
    fn stored_keys<'a>(
        &self,
        overrides: &'a Catalogs,
        own: Option<&'a HashMap<String, Stored>>,
        known: bool,
    ) -> BTreeSet<&'a str> {
        let mut stored: BTreeSet<&str> = BTreeSet::new();
        if known {
            for (l, catalog) in overrides.iter() {
                if !self.knows(l) {
                    continue;
                }
                stored.extend(
                    catalog
                        .keys()
                        .filter(|k| matches!(self.key_kind(k), KeyKind::Custom | KeyKind::Label(_)))
                        .map(String::as_str),
                );
            }
        }
        if let Some(own) = own {
            // Its own stored keys that no catalog declares: orphans among
            // them. Of a locale the site doesn't know, all it has stored.
            stored.extend(
                own.keys()
                    .filter(|k| !known || !self.key_modules.contains_key(*k))
                    .map(String::as_str),
            );
        }
        stored
    }

    /// `key` as the listing shows it, or `None` when its filter leaves it
    /// out.
    fn listed_key(&self, listing: &Listing<'_>, key: &str) -> Option<MessageKey> {
        let Listing {
            locale,
            filter,
            known,
            own,
            english_overrides,
            builtin,
            english,
            ref q,
        } = *listing;
        let kind = self.key_kind(key);
        let module = match kind {
            KeyKind::Builtin(module) | KeyKind::Label(module) => Some(module),
            KeyKind::Custom => Some(CUSTOM_MODULE),
            KeyKind::Unknown => None,
        };
        if filter.module.is_some_and(|m| module != Some(m)) {
            return None;
        }
        let written = own.and_then(|c| c.get(key));
        let shipped = builtin.and_then(|c| c.get(key));
        let orphaned = written.is_some() && (!known || kind == KeyKind::Unknown);
        let editable = known && matches!(kind, KeyKind::Builtin(_) | KeyKind::Custom);
        match filter.state {
            KeyState::All => {}
            KeyState::Missing if editable && written.is_none() && shipped.is_none() => {}
            KeyState::Overridden if written.is_some() => {}
            KeyState::Orphaned if orphaned => {}
            KeyState::Missing | KeyState::Overridden | KeyState::Orphaned => return None,
        }
        let reference = english.and_then(|c| c.get(key)).or_else(|| {
            english_overrides
                .and_then(|c| c.get(key))
                .map(|s| &s.message)
        });
        if let Some(q) = q {
            let has = |text: Option<&String>| text.is_some_and(|t| t.to_lowercase().contains(q));
            if !(key.to_lowercase().contains(q)
                || has(reference)
                || has(shipped)
                || has(written.map(|s| &s.message)))
            {
                return None;
            }
        }
        let arguments: BTreeSet<&str> = self
            .builtin
            .values()
            .filter_map(|c| c.get(key))
            .flat_map(|m| argument_names(m))
            .collect();
        Some(MessageKey {
            locale: locale.to_owned(),
            key: key.to_owned(),
            module: module.map(str::to_owned),
            arguments: arguments.into_iter().map(str::to_owned).collect(),
            english: reference.cloned(),
            builtin: shipped.cloned(),
            message: written.map(|s| s.message.clone()),
            source: written.map(|s| s.source),
            updated_at: written.map(|s| s.updated_at),
            editable,
            orphaned,
            stale: written.is_some_and(|s| stale_arguments(self, key, &s.message)),
        })
    }

    /// The orphans of every locale, by locale and key, after `after`: at
    /// most `limit` of them.
    pub fn orphans(&self, after: Option<(&str, &str)>, limit: usize) -> Vec<MessageKey> {
        let overrides = self.overrides.load();
        let mut locales: Vec<&String> = overrides.keys().collect();
        locales.sort();
        let mut found = Vec::new();
        for locale in locales {
            let after_key = match after {
                Some((l, _)) if locale.as_str() < l => continue,
                Some((l, key)) if locale.as_str() == l => Some(key),
                _ => None,
            };
            let filter = KeyFilter {
                state: KeyState::Orphaned,
                after: after_key,
                limit: limit - found.len(),
                ..KeyFilter::default()
            };
            found.extend(self.keys(locale, &filter));
            if found.len() >= limit {
                break;
            }
        }
        found
    }

    /// The modules whose catalogs declare keys, by name, each with how
    /// many; and `custom` with the site's own, when it has any.
    pub fn key_modules(&self) -> Vec<ModuleKeys> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for key in &self.english_keys {
            if let Some(module) = self.key_modules.get(key) {
                *counts.entry(module).or_default() += 1;
            }
        }
        let overrides = self.overrides.load();
        let custom: BTreeSet<&String> = overrides
            .iter()
            .filter(|(locale, _)| self.knows(locale))
            .flat_map(|(_, c)| c.keys())
            .filter(|k| is_custom_key(k))
            .collect();
        if !custom.is_empty() {
            counts.insert(CUSTOM_MODULE, custom.len());
        }
        counts
            .into_iter()
            .map(|(module, keys)| ModuleKeys {
                module: module.to_owned(),
                keys,
            })
            .collect()
    }

    /// A locale's own messages by key, for a translator's file: what its
    /// built-in catalog and the site's overrides say for the built-in and
    /// custom keys, without fallbacks. With `missing`, the keys it words
    /// in neither instead, each with the text to translate: the English
    /// message, or for a custom key English doesn't word, the wording of
    /// the site's default language (`default`), else of the first
    /// language that has one.
    pub fn export(&self, locale: &str, missing: bool, default: &str) -> BTreeMap<String, String> {
        let filter = KeyFilter {
            state: if missing {
                KeyState::Missing
            } else {
                KeyState::All
            },
            limit: usize::MAX,
            ..KeyFilter::default()
        };
        let overrides = self.overrides.load();
        let languages = self.languages.load();
        let elsewhere = |key: &str| -> Option<String> {
            std::iter::once(default)
                .chain(languages.iter().map(|l| l.locale.as_str()))
                .find_map(|l| self.worded(&overrides, l).and_then(|c| c.get(key)))
                .map(|s| s.message.clone())
        };
        self.keys(&normalize(locale), &filter)
            .into_iter()
            .filter(|k| k.editable)
            .filter_map(|k| {
                let text = if missing {
                    k.english.or_else(|| elsewhere(&k.key))
                } else {
                    k.message.or(k.builtin)
                };
                text.map(|text| (k.key, text))
            })
            .collect()
    }

    /// Checks a translator's file for `locale` (normalized and one of the
    /// site's languages, [`I18n::check_locale`]) before any of it is stored: every entry as
    /// [`I18n::check_message`] checks one, each problem under its key.
    /// Answers what to store and what to remove: an entry that says what
    /// the locale's built-in message says needs no override, and takes
    /// away one that is there.
    pub fn check_import<'a>(
        &self,
        locale: &str,
        entries: &'a BTreeMap<String, String>,
    ) -> Result<CheckedImport<'a>, Vec<FieldError>> {
        let builtin = self.builtin.get(locale);
        let mut errors = Vec::new();
        let mut set = Vec::new();
        let mut remove = Vec::new();
        let mut new_custom = 0;
        for (key, message) in entries {
            let problems = self.check_message(key, message);
            if !problems.is_empty() {
                errors.extend(
                    problems
                        .into_iter()
                        .map(|p| FieldError::new(key.clone(), p.code, p.message)),
                );
                continue;
            }
            if is_custom_key(key) && !self.has_override(locale, key) {
                new_custom += 1;
            }
            if builtin.and_then(|c| c.get(key)) == Some(message) {
                remove.push(key.as_str());
            } else {
                set.push((key.as_str(), message.as_str()));
            }
        }
        if new_custom > 0 && self.custom_keys(locale) + new_custom > MAX_CUSTOM_KEYS {
            errors.push(FieldError::new(
                "custom",
                "too_many",
                format!("A locale has at most {MAX_CUSTOM_KEYS} custom keys."),
            ));
        }
        if errors.is_empty() {
            Ok(CheckedImport { set, remove })
        } else {
            Err(errors)
        }
    }
}

/// A translator's file that passed [`I18n::check_import`].
#[derive(Debug, PartialEq, Eq)]
pub struct CheckedImport<'a> {
    /// Messages to store, by key.
    pub set: Vec<(&'a str, &'a str)>,
    /// Keys whose override goes: the file says what the built-in message
    /// says.
    pub remove: Vec<&'a str>,
}

/// What storing a translator's file changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportOutcome {
    /// Messages stored: new overrides and ones that now say something else.
    pub set: u64,
    /// Overrides removed for saying what the built-in message says.
    pub removed: u64,
}

/// Stores a file checked with [`I18n::check_import`] in the caller's
/// transaction: two statements whatever its size. A message that is
/// already stored as the file has it is left alone, its source too.
pub async fn import_messages(
    conn: &mut PgConnection,
    locale: &str,
    file: &CheckedImport<'_>,
    source: MessageSource,
) -> sqlx::Result<ImportOutcome> {
    let keys: Vec<String> = file.set.iter().map(|(k, _)| (*k).to_owned()).collect();
    let messages: Vec<String> = file.set.iter().map(|(_, m)| (*m).to_owned()).collect();
    let stored = sqlx::query!(
        "INSERT INTO i18n_messages (locale, key, message, source)
         SELECT $1, u.key, u.message, $4 FROM UNNEST($2::text[], $3::text[]) AS u (key, message)
         ON CONFLICT (locale, key) DO UPDATE
             SET message = EXCLUDED.message, source = EXCLUDED.source, updated_at = now()
             WHERE i18n_messages.message <> EXCLUDED.message",
        locale,
        &keys,
        &messages,
        source.as_str(),
    )
    .execute(&mut *conn)
    .await?
    .rows_affected();
    let remove: Vec<String> = file.remove.iter().map(|k| (*k).to_owned()).collect();
    let removed = sqlx::query!(
        "DELETE FROM i18n_messages WHERE locale = $1 AND key = ANY($2)",
        locale,
        &remove,
    )
    .execute(conn)
    .await?
    .rows_affected();
    Ok(ImportOutcome {
        set: stored,
        removed,
    })
}
