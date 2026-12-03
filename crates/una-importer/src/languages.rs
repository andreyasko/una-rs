//! The site's languages: UNA's `sys_localization_languages`.
//!
//! A language UNA has enabled becomes a row of `i18n_languages` unless
//! una-rs has that language already (English, or a row an admin made).
//! One una-rs ships a catalog for and nobody has switched on or off here
//! (Russian) gets its row too, switched on: the site served it in UNA, so
//! it goes on serving it, with the built-in catalog under whatever of its
//! wording is imported. It runs first: accounts' languages and the labels
//! of profile fields are then checked against what the site serves with
//! them.
//!
//! - **Re-runnable.** Each imported language has an `import_ids` row with
//!   what the importer last wrote of it (`written`). A run over an
//!   unchanged source writes nothing. A title or direction changed in UNA
//!   follows while the row still is what the importer wrote.
//! - **What an admin did here stays.** A language deleted, switched off,
//!   renamed or moved in una-rs since is left as it is, and counted. One
//!   una-rs had already when the importer first met it is remembered as
//!   not the importer's (an `import_ids` row with nothing `written`), so
//!   that it isn't imported after an admin deletes it.
//! - **Bounded and tolerant.** A site holds 50 languages besides the
//!   built-in ones (whose rows don't count); the rest are counted. Two of UNA's names that are one tag here (`pt_BR` and
//!   `pt-br`) are one language, the first; a direction UNA doesn't name
//!   is the tag's.
//! - **Nothing is taken away.** A language UNA switched off or dropped
//!   after it was imported stays: deleting it would take the site's
//!   wording in it too. It is counted, for an admin to decide.
//!
//! UNA's default language (`lang_default`) is not written: the report says
//! when it differs from `site.default_locale`.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_kernel::SiteSettings;
use una_kernel::i18n::{self, Direction, Language};

use crate::Import;
use crate::source::{clip, int, missing_table, text};

pub(crate) const LANGUAGE: &str = "language";

/// What the importer last wrote of a language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Written {
    locale: String,
    title: String,
    direction: Direction,
}

/// What a run knows of una-rs's languages, and what it has done so far.
struct Run {
    known: HashMap<i64, Option<Written>>,
    stored: HashMap<String, (String, String, bool)>,
    languages: Vec<Language>,
    rows_held: i64,
    last: i32,
    taken: HashSet<String>,
    wrote: bool,
    seen: HashSet<String>,
}

impl Run {
    fn language(&self, locale: &str) -> Option<&Language> {
        self.languages.iter().find(|l| l.locale == locale)
    }
}

pub(crate) async fn languages(import: &mut Import<'_>) -> anyhow::Result<()> {
    let rows = match sqlx::query(
        "SELECT ID, Name, Title, Direction, Enabled FROM sys_localization_languages ORDER BY ID",
    )
    .fetch_all(&import.source)
    .await
    {
        Ok(rows) => rows,
        Err(e) if missing_table(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    let state = import.state;
    let i18n = state.i18n();
    // The step's own writes aside, nothing else changes the table during
    // a run this process would have to hear of.
    i18n.reload_languages(state.db()).await?;
    let mut tx = state.db().rw().begin().await?;
    let mut run = read_run(&mut tx, import).await?;
    for row in &rows {
        language_row(import, &mut tx, &mut run, row).await?;
    }
    // Imported languages the source no longer lists stay too.
    let listed: Vec<i64> = rows.iter().map(|r| int(r, "ID")).collect();
    for (legacy, written) in &run.known {
        if !listed.contains(legacy)
            && written
                .as_ref()
                .is_some_and(|w| run.stored.contains_key(&w.locale))
        {
            import.report.note(LANGUAGE, "dropped_in_una");
        }
    }
    let held = sqlx::query_scalar!(
        r#"SELECT count(*) AS "n!" FROM import_ids i
           WHERE i.entity = $1 AND i.legacy_id = ANY($2)
             AND EXISTS (SELECT 1 FROM i18n_languages l WHERE l.locale = i.written->>'locale')"#,
        LANGUAGE,
        &listed,
    )
    .fetch_one(&mut *tx)
    .await?;
    give_default_its_row(import, &mut tx, &mut run).await?;
    tx.commit().await?;
    import.report.counts(LANGUAGE).imported_total = held;
    if run.wrote {
        // Accounts and labels, next, ask this process what the site
        // serves. `una import` runs no listener to hear of the rows it
        // wrote, so they are read again here.
        i18n.reload_languages(state.db()).await?;
    }
    report_default(import).await
}

async fn read_run(tx: &mut PgConnection, import: &Import<'_>) -> anyhow::Result<Run> {
    let known: HashMap<i64, Option<Written>> = sqlx::query!(
        "SELECT legacy_id, written FROM import_ids WHERE entity = $1",
        LANGUAGE
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|r| {
        (
            r.legacy_id,
            r.written.and_then(|w| serde_json::from_value(w).ok()),
        )
    })
    .collect();
    let stored: HashMap<String, (String, String, bool)> =
        sqlx::query!("SELECT locale, title, direction, enabled FROM i18n_languages")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|r| (r.locale, (r.title, r.direction, r.enabled)))
            .collect();
    // The languages the site added: rows of built-in ones don't count.
    let languages = import.state.languages();
    let language = |locale: &str| languages.iter().find(|l| l.locale == locale);
    let rows_held = stored
        .keys()
        .filter(|locale| !language(locale).is_some_and(|l| l.builtin))
        .count() as i64;
    // After the site's own; a built-in language it hasn't taken is
    // listed after them all without a place of its own.
    let last = languages
        .iter()
        .filter(|l| l.adopted())
        .map(|l| l.position)
        .max()
        .unwrap_or(0);
    Ok(Run {
        known,
        stored,
        languages,
        rows_held,
        last,
        taken: HashSet::new(),
        wrote: false,
        seen: HashSet::new(),
    })
}

/// The language as UNA names it, with its title and direction.
fn desired(row: &MySqlRow, locale: &str) -> Written {
    Written {
        title: i18n::check_title(&clip(text(row, "Title").trim(), i18n::MAX_TITLE_CHARS))
            .unwrap_or_else(|| i18n::default_title(locale)),
        direction: match text(row, "Direction").to_ascii_lowercase().as_str() {
            "rtl" => Direction::Rtl,
            "ltr" => Direction::Ltr,
            // Empty or something else: as the language is written.
            _ => i18n::default_direction(locale),
        },
        locale: locale.to_owned(),
    }
}

async fn language_row(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    run: &mut Run,
    row: &MySqlRow,
) -> anyhow::Result<()> {
    let counts = import.report.counts(LANGUAGE);
    counts.read += 1;
    counts.source_total += 1;
    let legacy = int(row, "ID");
    let enabled = int(row, "Enabled") != 0;
    let locale = i18n::normalize(&text(row, "Name"));
    if !i18n::well_formed_locale(&locale) {
        import.report.skip(LANGUAGE, "invalid_locale");
        return Ok(());
    }
    // Two names that are one tag here: the first is the language.
    if !run.seen.insert(locale.clone()) {
        import.report.skip(LANGUAGE, "duplicate");
        return Ok(());
    }
    let desired = desired(row, &locale);
    // What una-rs makes of a language that isn't the importer's.
    let ours = run.language(&locale);
    // A built-in language without a row that isn't served is as gone
    // as one that was deleted: nobody here has it switched off.
    let theirs = match ours {
        Some(language) if language.enabled => "served",
        Some(language) if language.stored => "switched_off_in_una_rs",
        _ => "removed_in_una_rs",
    };
    // A catalog una-rs ships for a language nobody here has decided
    // about: no row, and not English, which is served without one.
    // Whether `site.default_locale` happens to serve it now doesn't
    // make it someone's decision.
    let offered = ours.is_some_and(|l| l.builtin && !l.stored && l.locale != i18n::DEFAULT_LOCALE);
    let has = ours.is_some();
    let written = match run.known.get(&legacy) {
        // Not met yet.
        None => {
            let met = Met {
                legacy,
                enabled,
                has,
                offered,
                theirs,
            };
            return first_met(import, tx, run, met, desired).await;
        }
        // Met when una-rs had it already.
        Some(None) => {
            import.report.skip(LANGUAGE, theirs);
            return Ok(());
        }
        Some(Some(written)) => written.clone(),
    };
    follow(import, tx, run, legacy, enabled, &written, &desired).await
}

/// A language of UNA's the importer hasn't met, and what una-rs has of it.
struct Met {
    legacy: i64,
    enabled: bool,
    has: bool,
    offered: bool,
    theirs: &'static str,
}

async fn first_met(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    run: &mut Run,
    met: Met,
    desired: Written,
) -> anyhow::Result<()> {
    let Met {
        legacy,
        enabled,
        has,
        offered,
        theirs,
    } = met;
    if !enabled {
        import.report.skip(LANGUAGE, "disabled");
    } else if has && !offered {
        // una-rs has it, English or an admin's: never the
        // importer's, also once an admin deletes it.
        import.report.skip(LANGUAGE, theirs);
        remember(tx, legacy, None).await?;
    } else if !offered && run.rows_held >= i18n::MAX_LANGUAGES {
        import.report.skip(LANGUAGE, "language_limit");
    } else {
        run.last = (run.last + 1).min(i18n::MAX_POSITION);
        i18n::add_language(
            &mut *tx,
            &Language {
                locale: desired.locale.clone(),
                title: desired.title.clone(),
                direction: desired.direction,
                enabled: true,
                position: run.last,
                builtin: offered,
                stored: true,
            },
        )
        .await?;
        remember(tx, legacy, Some(&desired)).await?;
        run.taken.insert(desired.locale.clone());
        // A built-in language's row isn't one the site added.
        if !offered {
            run.rows_held += 1;
        }
        run.wrote = true;
        import.report.counts(LANGUAGE).imported += 1;
    }
    Ok(())
}

/// Imported by an earlier run: the row is the importer's to change only
/// while it is what the importer wrote.
async fn follow(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    run: &mut Run,
    legacy: i64,
    enabled: bool,
    written: &Written,
    desired: &Written,
) -> anyhow::Result<()> {
    match run.stored.get(&written.locale) {
        None => import.report.skip(LANGUAGE, "removed_in_una_rs"),
        Some((title, direction, on))
            if *title != written.title || direction != written.direction.as_str() || !*on =>
        {
            import.report.note(LANGUAGE, "changed_in_una_rs");
        }
        Some(_) if !enabled => import.report.note(LANGUAGE, "disabled_in_una"),
        Some(_) if desired == written => {}
        // UNA gave the tag to another language: not this row's.
        Some(_) if desired.locale != written.locale => {
            import.report.note(LANGUAGE, "renamed_in_una");
        }
        Some(_) => {
            sqlx::query!(
                "UPDATE i18n_languages SET title = $2, direction = $3, updated_at = now()
                     WHERE locale = $1",
                desired.locale,
                desired.title,
                desired.direction.as_str(),
            )
            .execute(&mut *tx)
            .await?;
            remember(tx, legacy, Some(desired)).await?;
            run.wrote = true;
            import.report.counts(LANGUAGE).imported += 1;
        }
    }
    Ok(())
}

/// A default language that is a built-in one without a row (the setting
/// was written before the site took the language, by SQL or by a build
/// that served it so) is served only while it is the default. It gets its
/// row, switched on, whatever UNA says of that language: accounts and
/// labels in it then stay when the default moves. The settings route does
/// the same when it makes one the default.
async fn give_default_its_row(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    run: &mut Run,
) -> anyhow::Result<()> {
    let state = import.state;
    let configured = i18n::normalize(&state.settings().get::<SiteSettings>().default_locale);
    if !run.taken.contains(&configured)
        && let Some(i18n::AsDefault::Offered(language)) = state.i18n().as_default(&configured)
    {
        run.last = (run.last + 1).min(i18n::MAX_POSITION);
        let on = i18n::LanguageChange {
            enabled: Some(true),
            ..i18n::LanguageChange::default()
        };
        let language = Language {
            position: run.last,
            ..language
        };
        i18n::save_language(tx, &language, &on).await?;
        run.wrote = true;
        import.report.note(LANGUAGE, "default_given_its_row");
    }
    Ok(())
}

/// The default language is a setting of the site's, for an admin to
/// choose; the report says when UNA's is another.
async fn report_default(import: &mut Import<'_>) -> anyhow::Result<()> {
    let default = match sqlx::query("SELECT value FROM sys_options WHERE name = 'lang_default'")
        .fetch_optional(&import.source)
        .await
    {
        Ok(row) => row.map(|r| i18n::normalize(&text(&r, "value"))),
        Err(e) if missing_table(&e) => None,
        Err(e) => return Err(e.into()),
    };
    let ours = import.state.site_locale();
    import.report.default_language_differs =
        default.filter(|d| i18n::well_formed_locale(d) && *d != ours);
    Ok(())
}

/// Records a language of UNA's as met: with what the importer wrote of
/// it, or nothing when una-rs had it already and it isn't the importer's.
async fn remember(
    conn: &mut sqlx::PgConnection,
    legacy: i64,
    written: Option<&Written>,
) -> anyhow::Result<()> {
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, imported_at, written) VALUES ($1, $2, 0, now(), $3)
         ON CONFLICT (entity, legacy_id) DO UPDATE SET imported_at = now(), written = EXCLUDED.written",
        LANGUAGE,
        legacy,
        written.map(serde_json::to_value).transpose()?,
    )
    .execute(conn)
    .await?;
    Ok(())
}
