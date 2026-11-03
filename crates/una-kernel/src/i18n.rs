//! Message catalogs.
//!
//! Modules ship flat JSON objects of `key → message` per locale. Messages
//! take named arguments written `{name}`; `{{` is a literal brace. Lookups
//! fall back from `en-gb` to `en` to the default locale, then to the key.

use std::collections::{BTreeMap, HashMap};

use anyhow::{Context, bail};

pub const DEFAULT_LOCALE: &str = "en";

#[derive(Debug, Default)]
pub struct I18n {
    default_locale: String,
    catalogs: HashMap<String, HashMap<String, String>>,
}

impl I18n {
    pub(crate) fn new(
        default_locale: &str,
        sources: &[(&'static str, &'static str)],
    ) -> anyhow::Result<Self> {
        let mut catalogs: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (locale, json) in sources {
            let messages: HashMap<String, String> = serde_json::from_str(json)
                .with_context(|| format!("invalid translations for locale `{locale}`"))?;
            let catalog = catalogs.entry(normalize(locale)).or_default();
            for (key, message) in messages {
                if catalog.contains_key(&key) {
                    bail!("message key `{key}` is defined twice for locale `{locale}`");
                }
                catalog.insert(key, message);
            }
        }
        Ok(Self {
            default_locale: normalize(default_locale),
            catalogs,
        })
    }

    pub fn translate(&self, locale: &str, key: &str, args: &[(&str, &str)]) -> String {
        let locale = normalize(locale);
        let template = self
            .fallbacks(&locale)
            .find_map(|l| self.catalogs.get(l).and_then(|c| c.get(key)))
            .map_or(key, String::as_str);
        interpolate(template, args)
    }

    /// Every message for `locale`, with fallbacks filled in.
    pub fn catalog(&self, locale: &str) -> BTreeMap<String, String> {
        let locale = normalize(locale);
        let chain: Vec<&str> = self.fallbacks(&locale).collect();
        let mut merged = BTreeMap::new();
        for l in chain.iter().rev() {
            if let Some(catalog) = self.catalogs.get(*l) {
                merged.extend(catalog.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        merged
    }

    /// Whether `locale` or its language has messages of its own.
    pub fn has_locale(&self, locale: &str) -> bool {
        let locale = normalize(locale);
        let language = locale.split('-').next().unwrap_or(&locale);
        language == self.default_locale
            || self.catalogs.contains_key(&locale)
            || self.catalogs.contains_key(language)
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

fn normalize(locale: &str) -> String {
    locale.trim().replace('_', "-").to_ascii_lowercase()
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
    fn duplicate_keys_are_rejected() {
        assert!(I18n::new("en", &[("en", r#"{"a": "1"}"#), ("en", r#"{"a": "2"}"#)]).is_err());
    }
}
