//! The splash guests see instead of the home page, as UNA shows them in
//! its apps: a title, a slogan, an illustration, the sign-in form and a
//! link to sign up.
//!
//! UNA keeps the splash as free HTML and CSS that admins edit, filtered per
//! platform on the way out. Here it's typed settings that each client draws
//! its own way, so nothing admins type is ever run as markup.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use una_core::FieldError;
use una_kernel::SettingsGroup;
use utoipa::ToSchema;

use crate::model::Platform;

/// The splash's words in one language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SplashText {
    pub title: String,
    pub slogan: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SplashSettings {
    /// Guests opening `/` on the web see the splash before the home page.
    pub web: bool,
    /// The same, in the iOS and Android apps.
    pub native: bool,
    pub title: String,
    pub slogan: String,
    /// Title and slogan in other languages, by locale (`de`, `pt-BR`).
    pub translations: BTreeMap<String, SplashText>,
    /// The picture beside the words.
    pub illustration: bool,
    /// The sign-in form.
    pub sign_in: bool,
    /// The link to create an account.
    pub sign_up: bool,
}

impl Default for SplashSettings {
    fn default() -> Self {
        Self {
            // A stage before the home page: the web's landing is the /home
            // page, built in the Pages builder.
            web: false,
            native: true,
            title: "Connect. Share. Create.".into(),
            // UNA's default site description, which its splash shows under the title.
            slogan: "UNA is an online community where people share, discuss and stay in touch with others who care about the same things.".into(),
            translations: BTreeMap::new(),
            illustration: true,
            sign_in: true,
            sign_up: true,
        }
    }
}

const MAX_TITLE: usize = 120;
const MAX_SLOGAN: usize = 300;

impl SettingsGroup for SplashSettings {
    const KEY: &'static str = "splash";
    /// Designer's, as UNA's.
    const STUDIO: Option<&'static str> = Some("studio.appearance");

    fn validate(&self) -> std::result::Result<(), Vec<FieldError>> {
        let mut errors = Vec::new();
        let mut check_text = |field: String, text: &SplashText| {
            if !(1..=MAX_TITLE).contains(&text.title.trim().chars().count()) {
                errors.push(FieldError::new(
                    format!("{field}title"),
                    "invalid_length",
                    format!("1 to {MAX_TITLE} characters."),
                ));
            }
            if text.slogan.chars().count() > MAX_SLOGAN {
                errors.push(FieldError::new(
                    format!("{field}slogan"),
                    "too_long",
                    format!("At most {MAX_SLOGAN} characters."),
                ));
            }
        };
        check_text(
            String::new(),
            &SplashText {
                title: self.title.clone(),
                slogan: self.slogan.clone(),
            },
        );
        for (locale, text) in &self.translations {
            check_text(format!("translations.{locale}."), text);
        }
        if self.translations.len() > crate::MAX_TRANSLATIONS {
            errors.push(FieldError::new(
                "translations",
                "too_many",
                format!("At most {} languages.", crate::MAX_TRANSLATIONS),
            ));
        }
        if !self.translations.keys().all(|l| crate::valid_locale(l)) {
            errors.push(FieldError::new(
                "translations",
                "invalid_locale",
                "Name each language by its locale, such as `de` or `pt-BR`.",
            ));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

impl SplashSettings {
    pub(crate) fn shown_on(&self, platform: Platform) -> bool {
        match platform {
            Platform::Web => self.web,
            Platform::Native => self.native,
        }
    }
}

/// The splash a guest gets instead of the home page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Splash {
    pub title: String,
    pub slogan: String,
    /// Title and slogan in other languages; clients show the viewer's.
    pub translations: BTreeMap<String, SplashText>,
    pub illustration: bool,
    pub sign_in: bool,
    /// The link to create an account: off too while the `identity`
    /// settings don't let people register.
    pub sign_up: bool,
}

impl From<SplashSettings> for Splash {
    fn from(s: SplashSettings) -> Self {
        Self {
            title: s.title,
            slogan: s.slogan,
            translations: s.translations,
            illustration: s.illustration,
            sign_in: s.sign_in,
            sign_up: s.sign_up,
        }
    }
}
