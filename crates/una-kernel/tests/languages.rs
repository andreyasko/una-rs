//! Catalogs are checked when a server starts: one in another language is
//! held to the English catalogs, and no module takes the site's own
//! prefix. And the languages are read from the database at start: a
//! catalog in another language is offered, and served once a row or the
//! site's default says so.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use sqlx::PgPool;
use una_db::Db;
use una_kernel::i18n::Direction;
use una_kernel::{Config, Kernel, KernelOptions, Manifest, Module, Registrar, Registry};

struct Words(&'static [(&'static str, &'static str)]);

impl Module for Words {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "words",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        for (locale, json) in self.0 {
            r.translations(locale, json);
        }
    }
}

async fn start(
    pool: &PgPool,
    catalogs: &'static [(&'static str, &'static str)],
) -> anyhow::Result<Kernel> {
    let registry = Registry::build(&[Arc::new(Words(catalogs)) as Arc<dyn Module>])?;
    Kernel::new(
        Config::for_tests(),
        registry,
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
}

async fn refused(pool: &PgPool, catalogs: &'static [(&'static str, &'static str)]) -> String {
    match start(pool, catalogs).await {
        Ok(_) => panic!("the server started"),
        Err(e) => format!("{e:#}"),
    }
}

const ENGLISH: (&str, &str) = (
    "en",
    r#"{"words.hello": "Hello, {name}!", "words.bye": "Bye"}"#,
);

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_refuses_a_catalog_english_doesnt_back(pool: PgPool) {
    // A key the English catalogs lack would never be looked up.
    let error = refused(
        &pool,
        &[ENGLISH, ("ru", r#"{"words.hullo": "Привет, {name}!"}"#)],
    )
    .await;
    assert!(
        error.contains("`words.hullo`") && error.contains("`ru`") && error.contains("`words`"),
        "{error}"
    );
    // An argument the English message doesn't take would show as written.
    let error = refused(
        &pool,
        &[ENGLISH, ("ru", r#"{"words.hello": "Привет, {imya}!"}"#)],
    )
    .await;
    assert!(
        error.contains("{imya}") && error.contains("`words.hello`"),
        "{error}"
    );
    // `custom.` is the site's.
    let error = refused(&pool, &[("en", r#"{"custom.motto": "Fair winds"}"#)]).await;
    assert!(
        error.contains("`custom.motto`") && error.contains("`words`"),
        "{error}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_serves_english_and_the_stored_languages(pool: PgPool) {
    sqlx::query(
        "INSERT INTO i18n_languages (locale, title, direction, enabled, position) VALUES
            ('he', 'עברית', 'rtl', true, 2), ('ru', 'По-русски', 'ltr', true, 1), ('de', 'Deutsch', 'ltr', false, 3)",
    )
    .execute(&pool)
    .await
    .unwrap();
    let kernel = start(
        &pool,
        &[
            ENGLISH,
            ("ru", r#"{"words.hello": "Привет, {name}!"}"#),
            ("uk", r#"{"words.bye": "Бувай"}"#),
        ],
    )
    .await
    .unwrap();
    let i18n = kernel.state().i18n();
    // English and the rows that are on, a row's place and name over the
    // tag's. Ukrainian ships a catalog and has no row: it is known, for
    // an admin to switch on, and served to nobody meanwhile.
    assert_eq!(i18n.locales("en"), ["en", "ru", "he"]);
    assert_eq!(i18n.resolve("uk-UA", "en"), None);
    assert_eq!(i18n.wording_locale("uk", "en"), "en");
    let all: Vec<(String, String, bool, bool)> = i18n
        .languages("en")
        .iter()
        .map(|l| (l.locale.clone(), l.title.clone(), l.builtin, l.enabled))
        .collect();
    let row = |l: &str, t: &str, builtin, enabled| (l.to_owned(), t.to_owned(), builtin, enabled);
    assert_eq!(
        all,
        [
            row("en", "English", true, true),
            row("ru", "По-русски", true, true),
            row("he", "עברית", false, true),
            row("de", "Deutsch", false, false),
            // Offered: after the site's own.
            row("uk", "Українська", true, false),
        ]
    );
    // As the site's default it is served, without a row.
    assert_eq!(i18n.locales("uk"), ["uk", "en", "ru", "he"]);
    assert!(i18n.language("uk", "uk").unwrap().enabled);
    assert_eq!(i18n.resolve("uk-UA", "uk").as_deref(), Some("uk"));
    assert_eq!(i18n.direction("he-IL"), Direction::Rtl);
    assert_eq!(i18n.coverage("ru"), (1, 2));
    assert_eq!(i18n.coverage("he"), (0, 2));
    assert_eq!(i18n.translate("ru", "words.bye", &[]), "Bye");
    assert_eq!(
        i18n.translate("ru-RU", "words.hello", &[("name", "Ада")]),
        "Привет, Ада!"
    );
}

struct Labels(&'static str);

impl Module for Labels {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "labels",
            version: "0.0.0",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.labels(self.0);
    }
}

/// A module names the keys it words through its own API by a prefix,
/// which is never the site's own and never everything.
#[test]
fn label_prefixes_are_checked_when_modules_register() {
    let built = |prefix: &'static str| {
        Registry::build(&[Arc::new(Labels(prefix)) as Arc<dyn Module>]).map(|_| ())
    };
    built("form.fields.").unwrap();
    built("list.").unwrap();
    for bad in ["", ".", "list", "custom.", "custom.labels.", "with space."] {
        let error = built(bad).unwrap_err().to_string();
        assert!(error.contains("label prefix"), "{bad:?}: {error}");
    }
}
