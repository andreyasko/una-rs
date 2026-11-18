//! Which form of a word a number takes in a language: CLDR's cardinal
//! plural rules, as ICU4X compiles them in.

use std::collections::HashMap;
use std::sync::{Arc, PoisonError, RwLock};

use icu_locale_core::Locale;
use icu_plurals::{PluralCategory, PluralRules};

/// A plural category, as CLDR names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Category {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl Category {
    pub const ALL: [Self; 6] = [
        Self::Zero,
        Self::One,
        Self::Two,
        Self::Few,
        Self::Many,
        Self::Other,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}

/// A language's cardinal rules. A language the rules don't know has its
/// base language's (`pt-br` as `pt`), and with none known every number is
/// `other`.
#[derive(Debug)]
pub(super) struct Rules(Option<PluralRules>);

/// The code CLDR keeps a language's rules under, for the older codes of
/// some.
fn current_code(language: &str) -> &str {
    match language {
        "iw" => "he",
        "ji" => "yi",
        "mo" => "ro",
        "sh" => "sr",
        "tl" => "fil",
        other => other,
    }
}

/// Whether a subtag is a region's: two letters or three digits.
fn is_region(subtag: &str) -> bool {
    (subtag.len() == 2 && subtag.bytes().all(|b| b.is_ascii_alphabetic()))
        || (subtag.len() == 3 && subtag.bytes().all(|b| b.is_ascii_digit()))
}

impl Rules {
    /// The rules of `language`, a normalized tag.
    ///
    /// Plural rules are a language's, and for a few a region's (`pt-pt`
    /// counts 0 unlike `pt`); none is a script's. ICU is asked for the
    /// language and region alone: asked for `sr-latn` it answers with
    /// rules where every number is `other`. A region without rules of its
    /// own, and a tag ICU can't read, has its language's.
    pub fn of(language: &str) -> Self {
        let mut subtags = language.split('-');
        let base = current_code(subtags.next().unwrap_or_default());
        // After the language comes a script (four letters), or not, and
        // then the region, or not.
        let region = subtags
            .find(|s| !(s.len() == 4 && s.bytes().all(|b| b.is_ascii_alphabetic())))
            .filter(|s| is_region(s));
        region
            .and_then(|region| Self::ask(&format!("{base}-{region}")))
            .filter(Self::has_forms)
            .or_else(|| Self::ask(base))
            .unwrap_or(Self(None))
    }

    /// What ICU has for `tag`, which falls back to rules where every
    /// number is `other`.
    fn ask(tag: &str) -> Option<Self> {
        let locale = Locale::try_from_str(tag).ok()?;
        let rules = PluralRules::try_new_cardinal(locale.into()).ok()?;
        Some(Self(Some(rules)))
    }

    /// Whether some whole number has a form other than `other`.
    fn has_forms(&self) -> bool {
        self.categories() != [Category::Other]
    }

    pub fn category(&self, n: u64) -> Category {
        match self.0.as_ref().map(|rules| rules.category_for(n)) {
            Some(PluralCategory::Zero) => Category::Zero,
            Some(PluralCategory::One) => Category::One,
            Some(PluralCategory::Two) => Category::Two,
            Some(PluralCategory::Few) => Category::Few,
            Some(PluralCategory::Many) => Category::Many,
            Some(PluralCategory::Other) | None => Category::Other,
        }
    }

    /// The categories the language gives whole numbers that a count can
    /// be: those of 0 to 200 and of a million, where every language's
    /// rules for whole numbers show.
    pub fn categories(&self) -> Vec<Category> {
        let mut found: Vec<Category> = (0..=200)
            .chain([1_000_000])
            .map(|n| self.category(n))
            .collect();
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The forms a plural in the language is written with: its
    /// [`Rules::categories`] and `other`, which every plural has.
    pub fn forms(&self) -> Vec<&'static str> {
        let mut forms = self.categories();
        if !forms.contains(&Category::Other) {
            forms.push(Category::Other);
        }
        forms.into_iter().map(Category::name).collect()
    }
}

/// The most languages whose rules are kept: far more than a site has.
const MAX_KEPT: usize = 256;

/// Rules by language, built once each: building them reads ICU's data.
#[derive(Debug, Default)]
pub(super) struct RulesCache(RwLock<HashMap<String, Arc<Rules>>>);

impl RulesCache {
    #[cfg(test)]
    fn kept(&self) -> usize {
        self.0.read().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub fn get(&self, language: &str) -> Arc<Rules> {
        if let Some(rules) = self
            .0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(language)
        {
            return rules.clone();
        }
        let rules = Arc::new(Rules::of(language));
        let mut kept = self.0.write().unwrap_or_else(PoisonError::into_inner);
        // Languages come and go over a server's life; their rules don't
        // pile up.
        if kept.len() >= MAX_KEPT {
            kept.clear();
        }
        kept.entry(language.to_owned()).or_insert(rules).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(language: &str) -> Vec<&'static str> {
        Rules::of(language)
            .categories()
            .into_iter()
            .map(Category::name)
            .collect()
    }

    #[test]
    fn languages_have_their_own_categories() {
        assert_eq!(names("en"), ["one", "other"]);
        assert_eq!(names("ru"), ["one", "few", "many"]);
        assert_eq!(names("ja"), ["other"]);
        assert_eq!(names("ar"), ["zero", "one", "two", "few", "many", "other"]);
        // French and Portuguese count 0 as one, and a million as many.
        assert_eq!(names("fr"), ["one", "many", "other"]);
        assert_eq!(Rules::of("fr").category(0), Category::One);
        assert_eq!(Rules::of("pt").category(0), Category::One);
    }

    #[test]
    fn a_region_has_its_languages_rules_and_an_unknown_language_none() {
        assert_eq!(names("pt-br"), names("pt"));
        assert_eq!(names("ru-ua"), names("ru"));
        // A tag ICU can't read is tried by its language.
        assert_eq!(names("ru-1-2-3-4"), names("ru"));
        assert_eq!(names("ru-abcdefgh-ijklmnop"), names("ru"));
        assert_eq!(names("qqq"), ["other"]);
        assert_eq!(names("qqq-zz"), ["other"]);
        assert_eq!(names(""), ["other"]);
        assert_eq!(names("-ru"), ["other"]);
    }

    /// A few regions count unlike their language.
    #[test]
    fn a_region_with_rules_of_its_own_keeps_them() {
        assert_eq!(Rules::of("pt").category(0), Category::One);
        assert_eq!(Rules::of("pt-br").category(0), Category::One);
        assert_eq!(Rules::of("pt-pt").category(0), Category::Other);
        assert_eq!(Rules::of("pt-pt").category(1), Category::One);
        // With a script between them too.
        assert_eq!(Rules::of("pt-latn-pt").category(0), Category::Other);
    }

    /// A script changes how a language is written, not how it counts.
    #[test]
    fn a_script_has_its_languages_rules() {
        for tag in ["sr-latn", "sr-latn-rs", "sr-cyrl-me", "sr"] {
            let rules = Rules::of(tag);
            assert_eq!(rules.category(1), Category::One, "{tag}");
            assert_eq!(rules.category(2), Category::Few, "{tag}");
            assert_eq!(rules.category(5), Category::Other, "{tag}");
        }
        for (tag, language) in [
            ("uz-cyrl", "uz"),
            ("az-cyrl", "az"),
            ("bs-cyrl", "bs"),
            ("pa-arab", "pa"),
            ("ha-arab", "ha"),
            ("zh-hant-tw", "zh"),
        ] {
            assert_eq!(names(tag), names(language), "{tag}");
        }
        assert_eq!(names("bs-cyrl"), ["one", "few", "other"]);
        assert_eq!(Rules::of("pa-arab").category(0), Category::One);
    }

    /// Languages still tagged by a code CLDR has replaced.
    #[test]
    fn an_older_code_has_its_languages_rules() {
        for (old, current) in [
            ("iw", "he"),
            ("ji", "yi"),
            ("mo", "ro"),
            ("sh", "sr"),
            ("tl", "fil"),
        ] {
            assert_eq!(names(old), names(current), "{old}");
        }
        // Not only because neither has rules.
        for old in ["iw", "mo", "sh", "tl"] {
            assert_ne!(names(old), ["other"], "{old}");
        }
        assert_eq!(Rules::of("mo-md").category(2), Category::Few);
        assert_eq!(Rules::of("sh-latn-ba").category(2), Category::Few);
    }

    #[test]
    fn forms_are_the_categories_and_other() {
        assert_eq!(Rules::of("ru").forms(), ["one", "few", "many", "other"]);
        assert_eq!(Rules::of("en").forms(), ["one", "other"]);
        assert_eq!(Rules::of("ja").forms(), ["other"]);
        assert_eq!(Rules::of("qqq").forms(), ["other"]);
        assert_eq!(
            Rules::of("ar").forms(),
            ["zero", "one", "two", "few", "many", "other"]
        );
    }

    #[test]
    fn rules_are_built_once() {
        let cache = RulesCache::default();
        let first = cache.get("ru");
        assert!(Arc::ptr_eq(&first, &cache.get("ru")));
        assert_eq!(cache.get("en").category(1), Category::One);
    }

    /// The cache keeps 256 languages and starts over with the next.
    #[test]
    fn rules_kept_are_bounded() {
        let cache = RulesCache::default();
        let first = cache.get("ru");
        for n in 1..MAX_KEPT {
            cache.get(&format!("qa{n}"));
        }
        assert_eq!(cache.kept(), MAX_KEPT);
        assert!(Arc::ptr_eq(&first, &cache.get("ru")));
        // One more, and what was kept goes.
        cache.get("qb");
        assert_eq!(cache.kept(), 1);
        let again = cache.get("ru");
        assert!(!Arc::ptr_eq(&first, &again));
        assert_eq!(again.category(21), Category::One);
        assert_eq!(cache.kept(), 2);
    }
}
