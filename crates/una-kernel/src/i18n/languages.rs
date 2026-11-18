//! The site's languages: the locales the built-in catalogs have and the
//! rows of `i18n_languages` (UNA's `sys_localization_languages`).
//!
//! A language is *known* with a row or a built-in catalog, and any known
//! language can be worded. Which of them the site *serves*:
//!
//! - one with a row, as the row says (`enabled`);
//! - English without a row: served, as the binary's own language;
//! - another built-in language without a row: offered, not imposed. A
//!   release that ships a catalog doesn't add a language to anyone's
//!   site. The site takes it by giving it a row: an admin switches it
//!   on, renames it, or makes it the default language (which writes the
//!   row, switched on). Until then it is listed after the site's own
//!   languages, and putting those in order leaves it alone;
//! - a built-in language without a row that is `site.default_locale` all
//!   the same (the setting was written by SQL): served, so that a site's
//!   default is never a language it lacks;
//! - and with nothing served at all (only SQL gets a site there),
//!   English.
//!
//! *Switched off* is a row that says so: someone decided, and neither the
//! default nor an import switches it back on.
//!
//! Servers keep the rows in memory with the catalogs. A trigger on the
//! table tells every server to read them again, and `site.default_locale`
//! is passed in by the caller from the settings it already holds, so
//! asking whether a locale is served never touches the database and
//! never answers from a default this module remembered.

use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use una_db::Db;

use super::{I18n, normalize};

/// Languages a site may add to the built-in ones. A row that renames,
/// moves or switches off a built-in language isn't one an admin added,
/// and doesn't count.
pub const MAX_LANGUAGES: i64 = 50;
/// Longest title of a language, in characters.
pub const MAX_TITLE_CHARS: usize = 60;
/// The last place in the list a language may be given.
pub const MAX_POSITION: i32 = 10_000;

/// The way a language is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Left to right.
    #[default]
    Ltr,
    /// Right to left, as Arabic and Hebrew are.
    Rtl,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ltr => "ltr",
            Self::Rtl => "rtl",
        }
    }

    fn from_column(value: &str) -> Self {
        match value {
            "rtl" => Self::Rtl,
            _ => Self::Ltr,
        }
    }
}

/// One of the site's languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    /// Normalized: `pt-br`.
    pub locale: String,
    /// Its own name, as its speakers write it.
    pub title: String,
    pub direction: Direction,
    /// Whether the site serves it. As [`I18n::languages`] and
    /// [`I18n::language`] answer it, this is the whole rule of the
    /// module's documentation, `site.default_locale` included.
    pub enabled: bool,
    pub position: i32,
    /// Whether a catalog built into the binary has it.
    pub builtin: bool,
    /// Whether `i18n_languages` has a row for it; a built-in language
    /// without one is as the binary describes it.
    pub stored: bool,
}

impl Language {
    /// Whether the site has taken the language up, as [`I18n::languages`]
    /// answers it: it has a row, or the site serves it. One that hasn't
    /// been is offered: a built-in language nobody decided about.
    pub fn adopted(&self) -> bool {
        self.stored || self.enabled
    }
}

/// A row of `i18n_languages`.
#[derive(Debug, Clone)]
pub(super) struct LanguageRow {
    title: String,
    direction: Direction,
    enabled: bool,
    position: i32,
}

impl LanguageRow {
    #[cfg(test)]
    pub(super) fn new(title: &str, direction: Direction, enabled: bool, position: i32) -> Self {
        Self {
            title: title.to_owned(),
            direction,
            enabled,
            position,
        }
    }
}

impl I18n {
    /// Every language with `rows` as the table has them, in the order they
    /// are listed: by position, English before the others at a position,
    /// then by locale. `enabled` is what the rows and the binary say
    /// alone; [`I18n::is_served`] adds what `site.default_locale` does.
    pub(super) fn languages_of(&self, mut rows: HashMap<String, LanguageRow>) -> Vec<Language> {
        // An offered language has no place of its own: it is listed after
        // the site's languages, and takes that place if it gets a row.
        let after = rows
            .values()
            .map(|r| r.position)
            .max()
            .map_or(0, |last| last.max(0))
            .saturating_add(1)
            .min(MAX_POSITION);
        let mut languages: Vec<Language> = self
            .builtin
            .keys()
            .chain(std::iter::once(&self.default_locale))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(|locale| match rows.remove(locale) {
                Some(row) => Language {
                    locale: locale.clone(),
                    title: row.title,
                    direction: row.direction,
                    enabled: row.enabled,
                    position: row.position,
                    builtin: true,
                    stored: true,
                },
                None => Language {
                    locale: locale.clone(),
                    title: default_title(locale),
                    direction: default_direction(locale),
                    // Another language's catalog is offered: served once
                    // it is switched on or made the site's default.
                    enabled: *locale == self.default_locale,
                    position: if *locale == self.default_locale {
                        0
                    } else {
                        after
                    },
                    builtin: true,
                    stored: false,
                },
            })
            .collect();
        languages.extend(rows.into_iter().map(|(locale, row)| Language {
            locale,
            title: row.title,
            direction: row.direction,
            enabled: row.enabled,
            position: row.position,
            builtin: false,
            stored: true,
        }));
        languages.sort_by(|a, b| {
            (a.position, a.locale != self.default_locale, &a.locale).cmp(&(
                b.position,
                b.locale != self.default_locale,
                &b.locale,
            ))
        });
        languages
    }

    /// Reads `i18n_languages` again. Servers do when the table's trigger
    /// says it changed; a process without the listener (the importer)
    /// calls it after writing rows.
    pub async fn reload_languages(&self, db: &Db) -> anyhow::Result<()> {
        let _held = self.reloading.lock().await;
        // From the primary: a replica may not have the change announced.
        let rows =
            sqlx::query!("SELECT locale, title, direction, enabled, position FROM i18n_languages")
                .fetch_all(db.rw())
                .await?
                .into_iter()
                .map(|r| {
                    (
                        r.locale,
                        LanguageRow {
                            title: r.title,
                            direction: Direction::from_column(&r.direction),
                            enabled: r.enabled,
                            position: r.position,
                        },
                    )
                })
                .collect();
        self.languages.store(Arc::new(self.languages_of(rows)));
        Ok(())
    }

    /// Whether the site serves `language`, one of `all` (the stored
    /// list), with `configured` (normalized) as `site.default_locale`:
    /// the rule of the module's documentation.
    fn is_served(&self, all: &[Language], language: &Language, configured: &str) -> bool {
        // Without a row it is a built-in language, and English is
        // `enabled` already.
        let offered = |l: &Language| !l.stored && l.locale == configured;
        language.enabled
            || offered(language)
            // The site always serves something.
            || (language.locale == self.default_locale
                && !all.iter().any(|l| l.enabled || offered(l)))
    }

    /// Every language the site knows, served or not, in the order they
    /// are listed, each with whether the site serves it (`enabled`).
    /// `configured` is `site.default_locale`.
    pub fn languages(&self, configured: &str) -> Vec<Language> {
        let configured = normalize(configured);
        let all = self.languages.load();
        all.iter()
            .map(|l| Language {
                enabled: self.is_served(&all, l, &configured),
                ..l.clone()
            })
            .collect()
    }

    /// One of the site's languages by its exact tag, served or not, with
    /// whether the site serves it. `configured` is `site.default_locale`.
    pub fn language(&self, locale: &str, configured: &str) -> Option<Language> {
        let locale = normalize(locale);
        let configured = normalize(configured);
        let all = self.languages.load();
        all.iter().find(|l| l.locale == locale).map(|l| Language {
            enabled: self.is_served(&all, l, &configured),
            ..l.clone()
        })
    }

    /// The locales the site serves, in the order they are listed, with the
    /// site's default language first ([`I18n::site_default`] of `first`,
    /// which is `site.default_locale`). Never empty.
    pub fn locales(&self, first: &str) -> Vec<String> {
        self.listed(first, Listed::Served)
    }

    /// The languages the site has taken up, in the same order: the ones
    /// it serves and the ones with a row, switched off or not. A built-in
    /// language nobody has decided about is left out: it is offered, and
    /// a site that never switches it on isn't asked to word its own
    /// things (the labels of its profile fields) in it.
    pub fn adopted_locales(&self, first: &str) -> Vec<String> {
        self.listed(first, Listed::Adopted)
    }

    fn listed(&self, configured: &str, which: Listed) -> Vec<String> {
        let configured = normalize(configured);
        let first = self.site_default(&configured);
        let all = self.languages.load();
        let mut locales: Vec<String> = all
            .iter()
            .filter(|l| match which {
                Listed::Adopted => l.stored || self.is_served(&all, l, &configured),
                Listed::Served => self.is_served(&all, l, &configured),
            })
            .filter(|l| l.locale != first)
            .map(|l| l.locale.clone())
            .collect();
        locales.insert(0, first);
        locales
    }

    /// The served languages in the order of [`I18n::locales`].
    pub fn served(&self, first: &str) -> Vec<Language> {
        let languages = self.languages(first);
        self.locales(first)
            .into_iter()
            .filter_map(|locale| languages.iter().find(|l| l.locale == locale).cloned())
            .collect()
    }

    /// The site's default language, always one it serves: `configured`
    /// (`site.default_locale`) when the site serves that locale (a
    /// built-in language without a row is served by being named here),
    /// else English when it serves that, else the first language it
    /// serves.
    pub fn site_default(&self, configured: &str) -> String {
        let configured = normalize(configured);
        let all = self.languages.load();
        let served = |l: &&Language| self.is_served(&all, l, &configured);
        let serves = |locale: &str| all.iter().filter(served).any(|l| l.locale == locale);
        if serves(&configured) {
            configured
        } else if serves(&self.default_locale) {
            self.default_locale.clone()
        } else {
            all.iter()
                .find(served)
                .map_or_else(|| self.default_locale.clone(), |l| l.locale.clone())
        }
    }

    /// Whether `locale` (normalized) may be made the site's default, by
    /// the rows as they are and whatever the default is now: `None` for a
    /// language the site doesn't know, and for one whose row says off,
    /// English too. The question isn't [`I18n::serves`]: that answers for
    /// a default already in place, and "a site always serves something"
    /// would say yes of an English that is switched off.
    pub fn as_default(&self, locale: &str) -> Option<AsDefault> {
        let all = self.languages.load();
        let language = all.iter().find(|l| l.locale == locale)?;
        match (language.stored, language.enabled) {
            (true, true) => Some(AsDefault::Served),
            (true, false) => None,
            (false, true) => Some(AsDefault::Served),
            (false, false) => Some(AsDefault::Offered(Language {
                enabled: true,
                stored: true,
                ..language.clone()
            })),
        }
    }

    /// Whether `locale` (normalized) is exactly one of the site's
    /// languages, served or not: one that can be worded.
    pub fn knows(&self, locale: &str) -> bool {
        self.languages.load().iter().any(|l| l.locale == locale)
    }

    /// Whether the site serves exactly `locale` (normalized), with
    /// `configured` as `site.default_locale`.
    pub fn serves(&self, locale: &str, configured: &str) -> bool {
        let configured = normalize(configured);
        let all = self.languages.load();
        all.iter()
            .any(|l| l.locale == locale && self.is_served(&all, l, &configured))
    }

    /// The served locale `locale` is read in: itself, else its language
    /// (`de-AT` as `de`); `None` when the tag is malformed or the site
    /// serves neither. `configured` is `site.default_locale`.
    pub fn resolve(&self, locale: &str, configured: &str) -> Option<String> {
        let locale = normalize(locale);
        if !super::well_formed_locale(&locale) {
            return None;
        }
        if self.serves(&locale, configured) {
            return Some(locale);
        }
        let language = locale.split('-').next().unwrap_or(&locale);
        self.serves(language, configured)
            .then(|| language.to_owned())
    }

    /// Whether the site serves `locale` or its language.
    pub fn has_locale(&self, locale: &str, configured: &str) -> bool {
        self.resolve(locale, configured).is_some()
    }

    /// The language text for someone is worded in, given the tag stored
    /// for them (an account's, a push device's): the served locale it
    /// resolves to ([`I18n::resolve`]), else the site's default
    /// ([`I18n::site_default`] of `configured`). Always a served language,
    /// so nobody is worded in one the site switched off.
    pub fn wording_locale(&self, stored: &str, configured: &str) -> String {
        self.resolve(stored, configured)
            .unwrap_or_else(|| self.site_default(configured))
    }

    /// The way `locale` is written: as the row or the built-in table says
    /// of that language, else of its base language, else as the tag does.
    pub fn direction(&self, locale: &str) -> Direction {
        let locale = normalize(locale);
        let languages = self.languages.load();
        let language = locale.split('-').next().unwrap_or(&locale);
        [locale.as_str(), language]
            .into_iter()
            .find_map(|tag| languages.iter().find(|l| l.locale == tag))
            .map_or_else(|| default_direction(&locale), |l| l.direction)
    }

    /// How many of the English keys `locale` words itself, in its built-in
    /// catalog or by an override, and how many there are.
    pub fn coverage(&self, locale: &str) -> (usize, usize) {
        let locale = normalize(locale);
        let overrides = self.overrides.load();
        let own = overrides.get(&locale);
        let builtin = self.builtin.get(&locale);
        let translated = self
            .english_keys
            .iter()
            .filter(|key| {
                builtin.is_some_and(|c| c.contains_key(*key))
                    || own.is_some_and(|c| c.contains_key(*key))
            })
            .count();
        (translated, self.english_keys.len())
    }
}

/// Which of the site's languages a list is of.
#[derive(Clone, Copy)]
enum Listed {
    Served,
    Adopted,
}

/// What it takes to make a language the site's default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AsDefault {
    /// The site serves it by what the table says: its row is on, or it
    /// is English without a row.
    Served,
    /// A built-in language nobody has decided about. Making it the
    /// default takes it: the caller gives it this row, switched on, with
    /// the setting.
    Offered(Language),
}

/// What a request changes of a language; `None` leaves a column as it is.
#[derive(Debug, Clone, Default)]
pub struct LanguageChange {
    pub title: Option<String>,
    pub direction: Option<Direction>,
    pub enabled: Option<bool>,
    pub position: Option<i32>,
}

/// Adds a language in the caller's transaction; a unique violation when
/// the table has it. Every server serves it once the change commits.
pub async fn add_language(conn: &mut PgConnection, language: &Language) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO i18n_languages (locale, title, direction, enabled, position)
         VALUES ($1, $2, $3, $4, $5)",
        language.locale,
        language.title,
        language.direction.as_str(),
        language.enabled,
        language.position,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Stores `change` to `language` in the caller's transaction: its row is
/// updated, or made when it had none (a built-in language as the binary
/// describes it, until now) with the rest as `language` has it.
pub async fn save_language(
    conn: &mut PgConnection,
    language: &Language,
    change: &LanguageChange,
) -> sqlx::Result<()> {
    sqlx::query!(
        "INSERT INTO i18n_languages (locale, title, direction, enabled, position)
         VALUES ($1, COALESCE($6::text, $2), COALESCE($7::text, $3),
                 COALESCE($8::boolean, $4), COALESCE($9::integer, $5))
         ON CONFLICT (locale) DO UPDATE
             SET title = COALESCE($6::text, i18n_languages.title),
                 direction = COALESCE($7::text, i18n_languages.direction),
                 enabled = COALESCE($8::boolean, i18n_languages.enabled),
                 position = COALESCE($9::integer, i18n_languages.position),
                 updated_at = now()",
        language.locale,
        language.title,
        language.direction.as_str(),
        language.enabled,
        language.position,
        change.title,
        change.direction.map(Direction::as_str),
        change.enabled,
        change.position,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Puts the languages in the order given, in the caller's transaction:
/// each gets its place in `ordered` as its position, in one statement. A
/// language without a row (a built-in one as the binary describes it)
/// gets one, with the rest as it is.
pub async fn order_languages(conn: &mut PgConnection, ordered: &[Language]) -> sqlx::Result<()> {
    let locales: Vec<String> = ordered.iter().map(|l| l.locale.clone()).collect();
    let titles: Vec<String> = ordered.iter().map(|l| l.title.clone()).collect();
    let directions: Vec<String> = ordered
        .iter()
        .map(|l| l.direction.as_str().to_owned())
        .collect();
    let enabled: Vec<bool> = ordered.iter().map(|l| l.enabled).collect();
    let positions: Vec<i32> = (0..ordered.len() as i32).collect();
    sqlx::query!(
        "INSERT INTO i18n_languages (locale, title, direction, enabled, position)
         SELECT * FROM UNNEST($1::text[], $2::text[], $3::text[], $4::boolean[], $5::integer[])
         ON CONFLICT (locale) DO UPDATE
             SET position = EXCLUDED.position, updated_at = now()
             WHERE i18n_languages.position <> EXCLUDED.position",
        &locales,
        &titles,
        &directions,
        &enabled,
        &positions,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Removes a language's row and every message stored for it, in the
/// caller's transaction: the locale's own, and those of its regions that
/// aren't languages themselves (`ru-ru` with `ru`; `known` are the site's
/// languages, which keep theirs). Answers whether there was a row, and how
/// many messages went with it.
pub async fn remove_language(
    conn: &mut PgConnection,
    locale: &str,
    known: &[String],
) -> sqlx::Result<(bool, u64)> {
    let removed = sqlx::query!("DELETE FROM i18n_languages WHERE locale = $1", locale)
        .execute(&mut *conn)
        .await?
        .rows_affected()
        > 0;
    if !removed {
        return Ok((false, 0));
    }
    // One statement: a locale has at most a message per key of the
    // catalogs, the site's custom keys and its fields' labels.
    let messages = sqlx::query!(
        "DELETE FROM i18n_messages
         WHERE locale = $1 OR (starts_with(locale, $1 || '-') AND locale <> ALL($2))",
        locale,
        known,
    )
    .execute(conn)
    .await?
    .rows_affected();
    Ok((true, messages))
}

/// A language's title as it is stored: trimmed, 1 to
/// [`MAX_TITLE_CHARS`] characters, none a control or a format character
/// (a direction override, a zero-width mark): it is shown to everyone in
/// a list of languages, and one that reorders or hides what is beside it
/// would mislead. `None` when it isn't.
pub fn check_title(title: &str) -> Option<String> {
    let title = title.trim();
    let length = title.chars().count();
    ((1..=MAX_TITLE_CHARS).contains(&length)
        && !title
            .chars()
            .any(|c| c.is_control() || is_format_character(c)))
    .then(|| title.to_owned())
}

/// Unicode's format characters (general category Cf).
fn is_format_character(c: char) -> bool {
    matches!(
        u32::from(c),
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
    )
}

/// Languages by their own names. Data, not translated prose: a language
/// is called the same whatever language the reader has.
const NAMES: &[(&str, &str)] = &[
    ("ar", "العربية"),
    ("bg", "Български"),
    ("cs", "Čeština"),
    ("da", "Dansk"),
    ("de", "Deutsch"),
    ("el", "Ελληνικά"),
    ("en", "English"),
    ("es", "Español"),
    ("et", "Eesti"),
    ("fa", "فارسی"),
    ("fi", "Suomi"),
    ("fr", "Français"),
    ("he", "עברית"),
    ("hi", "हिन्दी"),
    ("hr", "Hrvatski"),
    ("hu", "Magyar"),
    ("id", "Bahasa Indonesia"),
    ("it", "Italiano"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("lt", "Lietuvių"),
    ("lv", "Latviešu"),
    ("nb", "Norsk bokmål"),
    ("nl", "Nederlands"),
    ("pl", "Polski"),
    ("pt", "Português"),
    ("pt-br", "Português (Brasil)"),
    ("ro", "Română"),
    ("ru", "Русский"),
    ("sk", "Slovenčina"),
    ("sl", "Slovenščina"),
    ("sr", "Српски"),
    ("sv", "Svenska"),
    ("th", "ไทย"),
    ("tr", "Türkçe"),
    ("uk", "Українська"),
    ("ur", "اردو"),
    ("vi", "Tiếng Việt"),
    ("zh", "中文"),
    ("zh-hans", "简体中文"),
    ("zh-hant", "繁體中文"),
];

/// Languages written right to left, and the scripts that are.
const RTL_LANGUAGES: &[&str] = &[
    "ar", "ckb", "dv", "fa", "he", "ks", "nqo", "ps", "sd", "syr", "ug", "ur", "yi",
];
const RTL_SCRIPTS: &[&str] = &["adlm", "arab", "hebr", "nkoo", "rohg", "syrc", "thaa"];
const LTR_SCRIPTS: &[&str] = &["cyrl", "deva", "latn"];

fn name(tag: &str) -> Option<&'static str> {
    NAMES.iter().find(|(t, _)| *t == tag).map(|(_, name)| *name)
}

/// What a language is called before anyone names it: its own name, with
/// the rest of the tag for a region of it (`Deutsch (AT)`), else the tag.
pub fn default_title(locale: &str) -> String {
    let locale = normalize(locale);
    if let Some(name) = name(&locale) {
        return name.to_owned();
    }
    match locale.split_once('-') {
        Some((language, rest)) => match name(language) {
            Some(name) => format!("{name} ({})", rest.to_ascii_uppercase()),
            None => locale,
        },
        None => locale,
    }
}

/// The way a tag's language is written: by its script subtag when it has
/// one (`ku-Arab`), else by its language.
pub fn default_direction(locale: &str) -> Direction {
    let locale = normalize(locale);
    let mut subtags = locale.split('-');
    let language = subtags.next().unwrap_or_default();
    for subtag in subtags {
        if RTL_SCRIPTS.contains(&subtag) {
            return Direction::Rtl;
        }
        if LTR_SCRIPTS.contains(&subtag) {
            return Direction::Ltr;
        }
    }
    if RTL_LANGUAGES.contains(&language) {
        Direction::Rtl
    } else {
        Direction::Ltr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_named_and_directed_by_their_tags() {
        for tag in [
            "en", "ru", "de", "es", "fr", "it", "pt", "uk", "pl", "tr", "nl", "ar", "he", "fa",
            "zh", "ja", "ko",
        ] {
            assert_ne!(default_title(tag), tag, "{tag} has a name");
        }
        assert_eq!(default_title("ru"), "Русский");
        assert_eq!(default_title("de-AT"), "Deutsch (AT)");
        assert_eq!(default_title("pt_BR"), "Português (Brasil)");
        assert_eq!(default_title("tlh"), "tlh");
        assert_eq!(default_title("tlh-x"), "tlh-x");
        assert_eq!(check_title("  Русский  ").as_deref(), Some("Русский"));
        assert_eq!(check_title(&"ü".repeat(60)).map(|t| t.len()), Some(120));
        for bad in [
            "",
            "   ",
            &"x".repeat(61),
            "Tab\tbed",
            "Nul\0",
            // A right-to-left override, an isolate, zero-width marks, a
            // byte-order mark and a soft hyphen.
            "English\u{202E}hsilgnE",
            "\u{2067}English",
            "Eng\u{200B}lish",
            "Eng\u{200D}lish",
            "\u{FEFF}English",
            "Eng\u{AD}lish",
        ] {
            assert_eq!(check_title(bad), None, "{bad:?}");
        }
        // Markup is text like any other; clients escape it.
        assert!(check_title("<b>English</b>").is_some());
        for (tag, direction) in [
            ("en", Direction::Ltr),
            ("ar", Direction::Rtl),
            ("ar-EG", Direction::Rtl),
            ("he", Direction::Rtl),
            ("fa", Direction::Rtl),
            ("ku", Direction::Ltr),
            ("ku-Arab", Direction::Rtl),
            ("sd-Deva", Direction::Ltr),
            ("uz-Cyrl", Direction::Ltr),
            ("tlh", Direction::Ltr),
        ] {
            assert_eq!(default_direction(tag), direction, "{tag}");
        }
    }
}
