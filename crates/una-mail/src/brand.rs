//! What brands an email: the site's name, its logo and the colour of its
//! buttons. The branding module knows them ([`BrandSource`], installed in
//! `Registrar::install`); without one, emails carry the site's name.

use std::sync::{Arc, RwLock};

use futures::future::BoxFuture;
use una_kernel::{AppState, SiteSettings};

/// The colour of buttons and links when the site sets none.
pub const DEFAULT_ACCENT: &str = "#2563eb";

#[derive(Debug, Clone)]
pub struct Brand {
    pub name: String,
    /// An absolute URL of the logo for light backgrounds.
    pub logo_url: Option<String>,
    /// `#rrggbb`.
    pub accent: String,
}

/// Where emails read the site's branding from.
pub trait BrandSource: Send + Sync + 'static {
    fn brand<'a>(&'a self, state: &'a AppState) -> BoxFuture<'a, anyhow::Result<Brand>>;
}

/// The installed [`BrandSource`].
#[derive(Default)]
pub struct Branding(RwLock<Option<Arc<dyn BrandSource>>>);

impl Branding {
    pub fn install(&self, source: Arc<dyn BrandSource>) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }

    pub async fn brand(&self, state: &AppState) -> anyhow::Result<Brand> {
        let source = self.0.read().unwrap_or_else(|e| e.into_inner()).clone();
        match source {
            Some(source) => source.brand(state).await,
            None => Ok(Brand {
                name: state.settings().get::<SiteSettings>().name.clone(),
                logo_url: None,
                accent: DEFAULT_ACCENT.to_owned(),
            }),
        }
    }
}
