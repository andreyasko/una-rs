//! Imports a UNA site's MariaDB database into una-rs.
//!
//! - **Re-runnable.** Imported rows get ids derived from their legacy id and
//!   creation time, and every write is an upsert, so running again updates
//!   rather than duplicates. Later runs read only rows added or changed
//!   since the last one; `--full` reads everything and also removes what
//!   the source no longer has. What someone deleted in una-rs stays
//!   deleted, whatever the source does with its copy.
//! - **Faithful, or narrower.** Privacy settings una-rs can't express
//!   (selected friends, custom lists) import as private to the author, and
//!   the report counts them; nothing becomes more visible than it was.
//! - **Quiet.** Imported mentions, comments, reactions, follows and bans
//!   announce nothing: no notifications or emails go out. Activities
//!   within the home feed window are queued for fan-out so home feeds
//!   fill.
//! - **Checked.** The report compares each entity's rows in the source with
//!   what una-rs holds, with the reasons rows were skipped.
//!
//! The site's languages come first (see `languages`): UNA's enabled ones
//! that una-rs doesn't have yet, so that accounts keep their language and
//! labels come in every language the site had.
//!
//! Profile fields come right after profiles: UNA's person and organization
//! form inputs, their pre-lists, labels and values, with each owner's
//! choice of who sees a value (see `fields`). Polls, link previews and
//! invitations come after the items they belong to (see `extras`). Photos,
//! videos, files and albums bring their files from UNA's storage directory
//! (see `media`), and so do profiles (picture and cover), posts (cover and
//! attachments), discussions and timeline posts (attachments), with the
//! pictures UNA's editor put into their text, which become attachments
//! (see `attachments`). Each file is stored once; a picture or an
//! attachment someone changed or removed in una-rs stays as they left it.
//! Notification settings come
//! after profiles too: the site's defaults and each member's choices per
//! kind and channel (see `notify`), and with the accounts their switches
//! for notification emails and news; each follows UNA on later runs only
//! until someone changes it in una-rs.
//!
//! Events come as items after posts and discussions (see `events`): UNA's
//! event is a profile with fans, una-rs's an item with answers, so its
//! fans are answers (`marks`), and what names it as a profile (a follow,
//! content in its context) is counted or kept to its author, never shown
//! wider. Private messages of UNA's messenger and of its conversations
//! module, whichever a site has, come as conversations with exactly UNA's
//! members, read state and files, announcing nothing (see `messages`), and
//! the messenger's reactions to them, where the site offers the emoji (see
//! `message_reactions`), and the messages its members saved (see
//! `saved_messages`).
//!
//! What members did to content and to each other comes last of all (see
//! `marks`): comments on everything, timeline posts too; likes and
//! reactions as reactions, one of a member on an item; scores as votes;
//! favorites; follows and friendships; the bans of groups and mutes; open
//! reports. A mark follows UNA while it is as the importer wrote it,
//! which it remembers for each one; what someone changed, took back or
//! made here stays, and counters are made equal to the rows with every
//! batch.
//!
//! The pages the site made in UNA's Studio come after everything else,
//! with their blocks as una-rs's block kinds, and the items it added to
//! the menus una-rs has, after the menus' own (see `layout`). The pages
//! and menus una-rs ships stay as they are: what the site changed of
//! UNA's own (blocks added or switched off, items switched off), pages of
//! modules una-rs lacks and the words of its own nothing brought uses are
//! counted (`Report::site_changes`).
//!
//! Not imported yet: the pictures of comments and of link previews, lists
//! of favorites and marks on profiles, events' repeats, sessions and
//! tickets, saved messages and the messenger's reaction votes (counted, see
//! `Report::not_imported`),
//! the notifications themselves (the list starts empty) and the wording of
//! emails (edited templates are counted). Sessions never are: people sign
//! in again, and their UNA password still works once; push devices
//! neither, which UNA doesn't keep.
//!
//! Ids of imported rows are made from their legacy ids and dates, each
//! entity in a part of the id space of its own (see `map::Entity`).
//!
//! The source side uses runtime queries: the UNA schema isn't available to
//! check them at compile time. Writes to una-rs are checked as usual.

mod attachments;
mod check;
mod content;
mod events;
mod extras;
mod fields;
mod languages;
mod layout;
pub mod map;
mod marks;
mod media;
mod message_reactions;
mod messages;
pub mod notify;
mod people;
pub mod php;
mod picks;
mod saved_messages;
mod source;
mod studio;
mod timeline;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use serde::Serialize;
use sqlx::MySqlPool;
use sqlx::mysql::MySqlPoolOptions;
use una_core::Id;
use una_kernel::AppState;

use crate::map::Entity;

pub use check::{CheckOptions, CheckReport, ModuleAssessment, ModuleStatus, SiteSummary, check};

pub struct Options {
    /// `mysql://user:password@host:port/database`
    pub source: String,
    /// Read every row, and remove what the source no longer has.
    pub full: bool,
    /// UNA's `storage/` directory, for the files of photos, videos, files
    /// and albums, and of profiles, posts, discussions, timeline posts,
    /// events and messages.
    /// Without it the first are skipped and the rest come without their
    /// files, which a later run with it brings. A path that isn't a
    /// directory with UNA's storages in it is refused.
    pub files: Option<std::path::PathBuf>,
}

#[derive(Debug, Default, Serialize)]
pub struct Counts {
    /// Rows read from the source this run.
    pub read: u64,
    /// Rows written to una-rs this run.
    pub imported: u64,
    /// Rows left out this run, by reason.
    pub skipped: BTreeMap<&'static str, u64>,
    /// Rows imported with a change, by what changed: privacy una-rs can't
    /// express becomes private, for example.
    pub notes: BTreeMap<&'static str, u64>,
    /// Rows the source no longer has, removed on a full run.
    pub removed: u64,
    /// Rows the source has now: counted there, or, for what isn't a row of
    /// UNA's by itself (a role in a mask, a field's value, a label), as read
    /// by a step that reads all of it every time. 0 when neither is known.
    pub source_total: i64,
    /// Rows una-rs holds from the source now.
    pub imported_total: i64,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub full: bool,
    pub entities: BTreeMap<&'static str, Counts>,
    /// Timeline events of modules una-rs doesn't have, by type.
    pub skipped_events: BTreeMap<String, u64>,
    /// Activities queued for fan-out into home feeds.
    pub queued_fan_outs: u64,
    /// What the notification settings step found besides the rows it wrote
    /// (`notification_default` and `notification_pref` in `entities`).
    pub notification_settings: NotificationSettings,
    /// What UNA has that una-rs has no place for, by what it is: lists of
    /// favorites, pictures in comments, star ratings, marks and comments on
    /// profiles, relations between members.
    pub not_imported: BTreeMap<&'static str, u64>,
    /// UNA's default language (`lang_default`) when it isn't una-rs's
    /// (`site.default_locale`, or English while that isn't served). The
    /// importer doesn't change settings: an admin chooses the default.
    pub default_language_differs: Option<String>,
    /// What the site changed of UNA's own pages, menus and words, which
    /// isn't brought: for an admin to do again in una-rs (see `layout`).
    pub site_changes: SiteChanges,
}

/// What the site changed in UNA's Studio of what UNA and its modules
/// install, which the import doesn't bring, and what of its own pages
/// una-rs has no place for. Edited email templates are in
/// `NotificationSettings`.
#[derive(Debug, Default, Serialize)]
pub struct SiteChanges {
    /// Blocks the site put on UNA's and its modules' own pages (Studio
    /// files them as deletable, which no installed block is).
    pub stock_page_blocks_added: u64,
    /// Installed blocks of those pages that are switched off: by the site,
    /// or as installed (UNA keeps no record of which).
    pub stock_page_blocks_off: u64,
    /// Installed items of the menus una-rs has that are switched off, by
    /// the site or as installed.
    pub stock_menu_items_off: u64,
    /// Pages of modules una-rs doesn't have, by module.
    pub module_pages: BTreeMap<String, u64>,
    /// Service blocks of the site's pages una-rs has no block kind for, by
    /// `module:method`.
    pub unmapped_services: BTreeMap<String, u64>,
    /// Language keys of the site's own (UNA's `Custom` category, where
    /// Studio files what it saves) that nothing brought uses: words
    /// written in Studio or Polyglot, to word again in una-rs.
    pub custom_strings: u64,
}

/// What the notification settings step read of UNA's tables, and what of it
/// isn't in una-rs after the import.
#[derive(Debug, Default, Serialize)]
pub struct NotificationSettings {
    /// The source has no notifications module (no
    /// `bx_notifications_settings`): there was nothing to import, and what
    /// earlier runs brought is left as it is.
    pub not_installed: bool,
    /// Rows of `bx_notifications_settings` (one per handler, type and
    /// delivery).
    pub settings_read: u64,
    /// Those no kind's channel takes, by reason.
    pub settings_left_out: BTreeMap<&'static str, u64>,
    /// Rows of `bx_notifications_settings2users`: members' own answers.
    pub choices_read: u64,
    /// Those that went into no profile's choice, by reason.
    pub choices_left_out: BTreeMap<&'static str, u64>,
    /// Settings una-rs has no kind for, by `unit/action/type`.
    pub unmapped: BTreeMap<String, Unmapped>,
    /// Email templates edited in UNA's Studio (`sys_email_templates` whose
    /// subject or body is a custom string), to be worded again in una-rs.
    pub edited_email_templates: u64,
    /// The notifications module's own templates
    /// (`bx_notifications_etemplates`), to be worded again too.
    pub notification_templates: u64,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
pub struct Unmapped {
    /// Rows of `bx_notifications_settings`: one per delivery.
    pub settings: u64,
    /// Members' own choices about them.
    pub overrides: u64,
}

impl Report {
    pub(crate) fn counts(&mut self, entity: &'static str) -> &mut Counts {
        self.entities.entry(entity).or_default()
    }

    pub(crate) fn skip(&mut self, entity: &'static str, reason: &'static str) {
        *self.counts(entity).skipped.entry(reason).or_default() += 1;
    }

    pub(crate) fn note(&mut self, entity: &'static str, change: &'static str) {
        *self.counts(entity).notes.entry(change).or_default() += 1;
    }

    /// Sets what UNA has of a kind and what of it is here. A kind with
    /// neither, of a module the site lacks, isn't added to the report.
    pub(crate) fn hold(&mut self, entity: &'static str, source: i64, here: i64) {
        if source > 0 || here > 0 || self.entities.contains_key(entity) {
            let counts = self.counts(entity);
            counts.source_total = source;
            counts.imported_total = here;
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{:<22} {:>8} {:>8} {:>8} {:>8} {:>10}  skipped; changed",
            "entity", "read", "written", "removed", "source", "in una-rs"
        )?;
        for (name, c) in &self.entities {
            let skipped: Vec<String> = c
                .skipped
                .iter()
                .chain(&c.notes)
                .map(|(r, n)| format!("{r}: {n}"))
                .collect();
            writeln!(
                f,
                "{:<22} {:>8} {:>8} {:>8} {:>8} {:>10}  {}",
                name,
                c.read,
                c.imported,
                c.removed,
                c.source_total,
                c.imported_total,
                skipped.join(", ")
            )?;
        }
        // Files left out for a reason that may pass.
        let retried = ["file_missing", "too_large", "over_limit"];
        if self
            .entities
            .values()
            .any(|c| retried.iter().any(|r| c.skipped.contains_key(r)))
        {
            writeln!(
                f,
                "file_missing, too_large, over_limit: read again by a run with --full, or when UNA changes the item"
            )?;
        }
        if !self.not_imported.is_empty() {
            let kinds: Vec<String> = self
                .not_imported
                .iter()
                .map(|(what, n)| format!("{what}: {n}"))
                .collect();
            writeln!(
                f,
                "not imported, una-rs having no place for them: {}",
                kinds.join(", ")
            )?;
        }
        if !self.skipped_events.is_empty() {
            let events: Vec<String> = self
                .skipped_events
                .iter()
                .map(|(t, n)| format!("{t}: {n}"))
                .collect();
            writeln!(f, "timeline events of other modules: {}", events.join(", "))?;
        }
        self.write_notification_settings(f)?;
        self.write_site_changes(f)?;
        if let Some(default) = &self.default_language_differs {
            writeln!(
                f,
                "default_language_differs: {default} (UNA's default language; set site.default_locale to make it una-rs's)"
            )?;
        }
        write!(
            f,
            "activities queued for home feeds: {}",
            self.queued_fan_outs
        )
    }
}

impl Report {
    fn write_notification_settings(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let notify = &self.notification_settings;
        if notify.not_installed {
            writeln!(
                f,
                "notification settings: the source has no notifications module, none imported"
            )?;
        }
        if notify.settings_read > 0 {
            let reasons = |left_out: &BTreeMap<&'static str, u64>| {
                let reasons: Vec<String> =
                    left_out.iter().map(|(r, n)| format!("{r}: {n}")).collect();
                if reasons.is_empty() {
                    "none".to_owned()
                } else {
                    reasons.join(", ")
                }
            };
            writeln!(
                f,
                "UNA's notification settings: {} read, left out: {}; members' choices: {} read, left out: {}",
                notify.settings_read,
                reasons(&notify.settings_left_out),
                notify.choices_read,
                reasons(&notify.choices_left_out),
            )?;
        }
        if !notify.unmapped.is_empty() {
            let unmapped: Vec<String> = notify
                .unmapped
                .iter()
                .map(|(name, n)| format!("{name}: {} ({})", n.settings, n.overrides))
                .collect();
            writeln!(
                f,
                "notification settings without a una-rs kind, settings (members' choices): {}",
                unmapped.join(", ")
            )?;
        }
        if notify.edited_email_templates + notify.notification_templates > 0 {
            writeln!(
                f,
                "email templates to word again in una-rs: {} edited in Studio, {} of the notifications module",
                notify.edited_email_templates, notify.notification_templates
            )?;
        }
        Ok(())
    }

    fn write_site_changes(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let changes = &self.site_changes;
        if !changes.module_pages.is_empty() {
            let pages: Vec<String> = changes
                .module_pages
                .iter()
                .map(|(module, n)| format!("{module}: {n}"))
                .collect();
            writeln!(
                f,
                "pages of modules una-rs doesn't have, not imported: {}",
                pages.join(", ")
            )?;
        }
        if !changes.unmapped_services.is_empty() {
            let calls: Vec<String> = changes
                .unmapped_services
                .iter()
                .map(|(call, n)| format!("{call}: {n}"))
                .collect();
            writeln!(
                f,
                "service blocks without a una-rs block kind (no_block_kind): {}",
                calls.join(", ")
            )?;
        }
        if changes.stock_page_blocks_added
            + changes.stock_page_blocks_off
            + changes.stock_menu_items_off
            > 0
        {
            writeln!(
                f,
                "UNA's own pages and menus as the site changed them, to do again in una-rs: {} blocks added to its pages, {} of its blocks switched off, {} items of its menus switched off",
                changes.stock_page_blocks_added,
                changes.stock_page_blocks_off,
                changes.stock_menu_items_off
            )?;
        }
        if changes.custom_strings > 0 {
            writeln!(
                f,
                "language strings of the site's own (Custom) that nothing imported uses, to word again in una-rs: {}",
                changes.custom_strings
            )?;
        }
        Ok(())
    }
}

/// Rows per source query and per una-rs transaction.
pub(crate) const BATCH: i64 = 500;

/// State shared by the steps of one run.
pub(crate) struct Import<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) source: MySqlPool,
    pub(crate) full: bool,
    pub(crate) files: Option<std::path::PathBuf>,
    /// A larger file isn't read: no upload may be larger
    /// (`[media] max_upload_mb`).
    pub(crate) max_file_bytes: u64,
    pub(crate) now: i64,
    ids: HashMap<(Entity, i64), Id>,
    fresh: Vec<(Entity, i64, Id)>,
    pub(crate) report: Report,
    /// Imported groups by legacy profile id: their visibility.
    pub(crate) groups: HashMap<i64, &'static str>,
    /// Of those, the groups deleted here, whose row may be gone already.
    pub(crate) deleted_groups: HashSet<i64>,
    /// UNA's events as profiles (`sys_profiles` of type `bx_events`): the
    /// event's `bx_events_data` id by its profile id. An event is an item
    /// here, so what names it as a profile is told apart (see `events`).
    pub(crate) event_profiles: HashMap<i64, i64>,
    /// Legacy profile id to legacy account id.
    pub(crate) profile_accounts: HashMap<i64, i64>,
    /// Activities written this run, for fan-out.
    pub(crate) new_activities: Vec<Id>,
    /// The files of profiles and items brought so far, by the key each is
    /// remembered by, with what holds each (`attachments`).
    pub(crate) uploads: HashMap<i64, attachments::Brought>,
    /// On a full run: the files of profiles and items UNA still has, by
    /// key. What was brought and isn't among them is removed at the end.
    pub(crate) seen: HashSet<i64>,
    /// How UNA's `sys_storage_ghosts` orders an item's files, once it was
    /// looked up.
    pub(crate) ghost_order: Option<String>,
    /// UNA's storages that don't keep their files in its `storage/`
    /// directory (S3 and the like): their files aren't read.
    pub(crate) remote_storages: HashSet<&'static str>,
    /// When the run began, by the database's clock: what it remembered
    /// since is this run's (`marks`).
    pub(crate) began: chrono::DateTime<chrono::Utc>,
    /// UNA's comment systems, once they were read (`marks`).
    pub(crate) comment_systems: Option<marks::CommentSystems>,
    /// The language keys of the site's pages, blocks and menu items, which
    /// are counted with them and not as words of its own (`layout`).
    pub(crate) layout_keys: HashSet<String>,
    /// The paths here of the site's pages, by UNA's `uri` (`layout`).
    pub(crate) page_paths: HashMap<String, String>,
    /// UNA's `uri` of every page the site made, brought or not.
    pub(crate) custom_page_uris: HashSet<String>,
    /// UNA's membership levels, once they were read (`picks`).
    pub(crate) una_levels: Option<Vec<i64>>,
    /// Every profile's membership level in UNA now, by legacy profile id
    /// (`people::current_levels`, read with the profiles).
    pub(crate) profile_levels: HashMap<i64, people::ProfileLevel>,
}

impl Import<'_> {
    pub(crate) fn id(&self, entity: Entity, legacy: i64) -> Option<Id> {
        self.ids.get(&(entity, legacy)).copied()
    }

    /// Leaves a row out of the rest of the run: nothing finds where it
    /// went. What is remembered of it stays, for the next run.
    pub(crate) fn leave_out(&mut self, entity: Entity, legacy: i64) {
        self.ids.remove(&(entity, legacy));
    }

    /// Records where a legacy row went; written with the next `flush`.
    pub(crate) fn remember(&mut self, entity: Entity, legacy: i64, id: Id) {
        if self.ids.insert((entity, legacy), id) != Some(id) {
            self.fresh.push((entity, legacy, id));
        }
    }

    /// Records where a legacy row went in the transaction that writes
    /// the row, so the two never disagree.
    pub(crate) async fn remember_in(
        &mut self,
        conn: &mut sqlx::PgConnection,
        entity: Entity,
        legacy: i64,
        id: Id,
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id) VALUES ($1, $2, $3)
             ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, imported_at = now()
                 WHERE import_ids.id <> EXCLUDED.id",
            entity.name(),
            legacy,
            id.get(),
        )
        .execute(conn)
        .await?;
        self.ids.insert((entity, legacy), id);
        Ok(())
    }

    /// Notes where a legacy row went that the caller remembers itself, in
    /// the transaction that writes the row.
    pub(crate) fn known(&mut self, entity: Entity, legacy: i64, id: Id) {
        self.ids.insert((entity, legacy), id);
    }

    pub(crate) fn legacy_ids(&self, entity: Entity) -> Vec<(i64, Id)> {
        self.ids
            .iter()
            .filter(|((e, _), _)| *e == entity)
            .map(|((_, legacy), id)| (*legacy, *id))
            .collect()
    }

    pub(crate) async fn forget(&mut self, entity: Entity, legacy: &[i64]) -> anyhow::Result<()> {
        for l in legacy {
            self.ids.remove(&(entity, *l));
        }
        sqlx::query!(
            "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
            entity.name(),
            legacy,
        )
        .execute(self.state.db().rw())
        .await?;
        Ok(())
    }

    /// Forgets where legacy rows went, in the transaction that removes
    /// them.
    pub(crate) async fn forget_in(
        &mut self,
        conn: &mut sqlx::PgConnection,
        entity: Entity,
        legacy: &[i64],
    ) -> anyhow::Result<()> {
        sqlx::query!(
            "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
            entity.name(),
            legacy,
        )
        .execute(conn)
        .await?;
        for l in legacy {
            self.ids.remove(&(entity, *l));
        }
        Ok(())
    }

    pub(crate) async fn flush(&mut self) -> anyhow::Result<()> {
        if self.fresh.is_empty() {
            return Ok(());
        }
        let entities: Vec<String> = self.fresh.iter().map(|f| f.0.name().to_owned()).collect();
        let legacy: Vec<i64> = self.fresh.iter().map(|f| f.1).collect();
        let ids: Vec<i64> = self.fresh.iter().map(|f| f.2.get()).collect();
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id)
             SELECT * FROM UNNEST($1::text[], $2::bigint[], $3::bigint[])
             ON CONFLICT (entity, legacy_id) DO UPDATE SET id = EXCLUDED.id, imported_at = now()",
            &entities,
            &legacy,
            &ids,
        )
        .execute(self.state.db().rw())
        .await?;
        self.fresh.clear();
        Ok(())
    }

    /// Where the last run of `key` got to; 0 on a full run.
    pub(crate) async fn mark(&self, key: &str) -> anyhow::Result<i64> {
        if self.full {
            return Ok(0);
        }
        Ok(
            sqlx::query_scalar!("SELECT mark FROM import_marks WHERE entity = $1", key)
                .fetch_optional(self.state.db().rw())
                .await?
                .unwrap_or(0),
        )
    }

    /// Sets where the last run of `key` got to, lower than before too: for
    /// a mark found to be past rows UNA gave its ids to again.
    pub(crate) async fn set_mark_exact(&self, key: &str, mark: i64) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO import_marks (entity, mark) VALUES ($1, $2)
             ON CONFLICT (entity) DO UPDATE SET mark = EXCLUDED.mark, updated_at = now()
                 WHERE import_marks.mark IS DISTINCT FROM EXCLUDED.mark",
            key,
            mark,
        )
        .execute(self.state.db().rw())
        .await?;
        Ok(())
    }

    pub(crate) async fn set_mark(&self, key: &str, mark: i64) -> anyhow::Result<()> {
        sqlx::query!(
            "INSERT INTO import_marks (entity, mark) VALUES ($1, $2)
             ON CONFLICT (entity) DO UPDATE SET mark = GREATEST(import_marks.mark, EXCLUDED.mark), updated_at = now()",
            key,
            mark,
        )
        .execute(self.state.db().rw())
        .await?;
        Ok(())
    }
}

/// Runs an import and records its report.
pub async fn run(state: &AppState, options: &Options) -> anyhow::Result<Report> {
    let started = chrono::Utc::now();
    let mut import = open(state, options, started).await?;
    steps(&mut import).await?;

    let report = import.report;
    let mut tx = state.db().rw().begin().await?;
    sqlx::query!(
        "INSERT INTO import_runs (id, source, full_run, started_at, report) VALUES ($1, $2, $3, $4, $5)",
        state.new_id()?.get(),
        redact(&options.source),
        options.full,
        started,
        serde_json::to_value(&report)?,
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(report)
}

/// Connects to the source and reads what earlier runs remembered.
async fn open<'a>(
    state: &'a AppState,
    options: &Options,
    started: chrono::DateTime<chrono::Utc>,
) -> anyhow::Result<Import<'a>> {
    if let Some(files) = &options.files {
        storage_directory(files)?;
    }
    let source = MySqlPoolOptions::new()
        .max_connections(4)
        .connect(&options.source)
        .await?;
    let remote_storages = match &options.files {
        Some(files) => storages(&source, files).await?,
        None => HashSet::new(),
    };
    // The ids steps refer to by entity. Rows of other kinds (profile field
    // values' bookkeeping, a row per notification choice) are read by the
    // steps that keep them, a batch at a time.
    // The files of profiles and items are kept apart, with what holds each.
    // Messages are looked up a batch at a time.
    let ids = remembered_ids(state).await?;
    let uploads = remembered_uploads(state).await?;
    Ok(Import {
        state,
        source,
        full: options.full,
        files: options.files.clone(),
        max_file_bytes: state
            .config()
            .section::<una_media::MediaConfig>("media")?
            .max_upload_mb
            .saturating_mul(1024 * 1024),
        now: started.timestamp(),
        ids,
        fresh: Vec::new(),
        report: Report {
            full: options.full,
            ..Report::default()
        },
        groups: HashMap::new(),
        deleted_groups: HashSet::new(),
        event_profiles: HashMap::new(),
        profile_accounts: HashMap::new(),
        new_activities: Vec::new(),
        uploads,
        seen: HashSet::new(),
        ghost_order: None,
        remote_storages,
        began: sqlx::query_scalar!(r#"SELECT now() AS "now!""#)
            .fetch_one(state.db().rw())
            .await?,
        comment_systems: None,
        layout_keys: HashSet::new(),
        una_levels: None,
        profile_levels: HashMap::new(),
        page_paths: HashMap::new(),
        custom_page_uris: HashSet::new(),
    })
}

async fn remembered_ids(state: &AppState) -> anyhow::Result<HashMap<(Entity, i64), Id>> {
    let entities = || Entity::ALL.iter().filter(|e| e.held_in_memory());
    let by_name: HashMap<&str, Entity> = entities().map(|e| (e.name(), *e)).collect();
    let names: Vec<String> = entities().map(|e| e.name().to_owned()).collect();
    let rows = sqlx::query!(
        "SELECT entity, legacy_id, id FROM import_ids WHERE entity = ANY($1)",
        &names
    )
    .fetch_all(state.db().rw())
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let entity = *by_name.get(r.entity.as_str())?;
            Some(((entity, r.legacy_id), Id::from_raw(r.id)))
        })
        .collect())
}

async fn remembered_uploads(
    state: &AppState,
) -> anyhow::Result<HashMap<i64, attachments::Brought>> {
    Ok(sqlx::query!(
        "SELECT legacy_id, id, written->>'holder' AS holder FROM import_ids WHERE entity = $1",
        Entity::Upload.name(),
    )
    .fetch_all(state.db().rw())
    .await?
    .into_iter()
    // Every row says what holds its file. One that didn't would be no
    // record: its file is taken up again as one no run recorded.
    .filter_map(|r| {
        let holder = Id::from_raw(r.holder?.parse().ok()?);
        let brought = attachments::Brought {
            media: Id::from_raw(r.id),
            holder,
        };
        Some((r.legacy_id, brought))
    })
    .collect())
}

/// Every step, in the order what each brings depends on.
async fn steps(import: &mut Import<'_>) -> anyhow::Result<()> {
    languages::languages(import).await?;
    people::accounts(import).await?;
    people::profiles(import).await?;
    attachments::profile_pictures(import).await?;
    fields::fields(import).await?;
    notify::settings(import).await?;
    people::roles(import).await?;
    studio::studio_roles(import).await?;
    // Bans come before what they stand in the way of: a membership of
    // someone banned.
    marks::ties(import).await?;
    people::graph(import).await?;
    people::members(import).await?;
    content::categories(import).await?;
    content::posts(import).await?;
    content::discussions(import).await?;
    events::events(import).await?;
    attachments::item_files(import).await?;
    media::items(import).await?;
    media::albums(import).await?;
    timeline::activities(import).await?;
    // Private messages, with their files, which the files' sweep below
    // leaves to them.
    messages::talks(import).await?;
    messages::convos(import).await?;
    message_reactions::reactions(import).await?;
    saved_messages::saves(import).await?;
    attachments::remove_dropped(import).await?;
    // Comments and marks come after everything they can be on, timeline
    // posts too.
    content::comments(import).await?;
    marks::content(import).await?;
    marks::rsvps(import).await?;
    marks::reports(import).await?;
    content::recount(import).await?;
    extras::polls(import).await?;
    extras::links(import).await?;
    extras::invites(import).await?;
    // The site's own pages and menu items, and what it changed of UNA's.
    layout::pages(import).await?;
    layout::menus(import).await?;
    layout::site_changes(import).await?;
    timeline::fan_out(import).await?;
    totals(import).await?;
    Ok(())
}

/// Refuses a `--files` that isn't UNA's storage directory, before anything
/// is imported: a run that read no file from a wrong place would count
/// every one as missing and not look at them again until a full run.
fn storage_directory(files: &std::path::Path) -> anyhow::Result<()> {
    anyhow::ensure!(
        files.is_dir(),
        "--files {}: not a directory",
        files.display()
    );
    let known = media::STORAGES.iter().chain(&attachments::STORAGES);
    anyhow::ensure!(
        known.clone().any(|storage| files.join(storage).is_dir()),
        "--files {}: none of UNA's storage directories is in it ({}, …); give UNA's `storage/` directory",
        files.display(),
        known.take(3).copied().collect::<Vec<_>>().join(", "),
    );
    Ok(())
}

/// Goes through UNA's storages the importer reads files of, before
/// anything is imported. One that keeps its files locally and has any must
/// have its directory under `--files`: a tree that lacks it is not UNA's
/// whole `storage/`, and every file of it would be counted missing and not
/// looked at again until a full run. One with another engine (S3 and the
/// like) has no directory to look for; its files are counted
/// `not_local_storage`. Returns those.
async fn storages(
    source: &MySqlPool,
    files: &std::path::Path,
) -> anyhow::Result<HashSet<&'static str>> {
    let engines: HashMap<String, String> =
        match sqlx::query("SELECT object, engine FROM sys_objects_storage")
            .fetch_all(source)
            .await
        {
            Ok(rows) => rows
                .iter()
                .map(|r| (source::text(r, "object"), source::text(r, "engine")))
                .collect(),
            // Without the table every storage is taken for a local one.
            Err(e) if source::missing_table(&e) => HashMap::new(),
            Err(e) => return Err(e.into()),
        };
    let mut remote = HashSet::new();
    let mut missing: Vec<String> = Vec::new();
    for storage in media::STORAGES.into_iter().chain(attachments::STORAGES) {
        let local = engines
            .get(storage)
            .is_none_or(|engine| engine.eq_ignore_ascii_case("Local"));
        if !local {
            remote.insert(storage);
            continue;
        }
        if files.join(storage).is_dir() {
            continue;
        }
        // `storage` comes from this crate. A site without the module has
        // no such table, and no files of it.
        let sql = format!("SELECT 1 FROM {storage} LIMIT 1");
        let has_files = match sqlx::query(sqlx::AssertSqlSafe(sql))
            .fetch_optional(source)
            .await
        {
            Ok(row) => row.is_some(),
            Err(e) if source::missing_table(&e) => false,
            Err(e) => return Err(e.into()),
        };
        if has_files {
            missing.push(format!("{storage} ({})", files.join(storage).display()));
        }
    }
    anyhow::ensure!(
        missing.is_empty(),
        "--files {}: UNA has files in storages whose directories aren't there: {}; give UNA's whole `storage/` directory",
        files.display(),
        missing.join(", "),
    );
    Ok(remote)
}

/// The source address without its password, for the run log.
fn redact(url: &str) -> String {
    match (url.find("://"), url.rfind('@')) {
        (Some(scheme), Some(at)) if at > scheme => {
            let credentials = &url[scheme + 3..at];
            let user = credentials.split(':').next().unwrap_or("");
            format!("{}{user}:***{}", &url[..scheme + 3], &url[at..])
        }
        _ => url.to_owned(),
    }
}

/// UNA's count of each entity's rows, one for each table they are in: a
/// site may lack any of them, which must not hide the others' rows.
const SOURCE_COUNTS: &[(Entity, &str)] = &[
    (Entity::Account, "SELECT COUNT(*) FROM sys_accounts"),
    (
        Entity::Profile,
        "SELECT COUNT(*) FROM sys_profiles WHERE type IN ('bx_persons', 'bx_organizations', 'bx_groups')",
    ),
    (
        Entity::PostCategory,
        "SELECT COUNT(*) FROM sys_form_pre_values WHERE `Key` = 'bx_posts_cats' AND Value <> ''",
    ),
    (
        Entity::ForumCategory,
        "SELECT COUNT(*) FROM sys_form_pre_values WHERE `Key` = 'bx_forum_cats' AND Value <> ''",
    ),
    (Entity::Post, "SELECT COUNT(*) FROM bx_posts_posts"),
    (
        Entity::Discussion,
        "SELECT COUNT(*) FROM bx_forum_discussions",
    ),
    (Entity::PostComment, "SELECT COUNT(*) FROM bx_posts_cmts"),
    (Entity::ForumComment, "SELECT COUNT(*) FROM bx_forum_cmts"),
    (
        Entity::FeedPost,
        "SELECT COUNT(*) FROM bx_timeline_events WHERE type = 'timeline_common_post'",
    ),
    (
        Entity::Repost,
        "SELECT COUNT(*) FROM bx_timeline_events WHERE type = 'timeline_common_repost'",
    ),
    (Entity::Poll, "SELECT COUNT(*) FROM bx_posts_polls"),
    (Entity::Poll, "SELECT COUNT(*) FROM bx_timeline_polls"),
    (Entity::Poll, "SELECT COUNT(*) FROM bx_forum_polls"),
    (
        Entity::PollOption,
        "SELECT COUNT(*) FROM bx_posts_polls_answers",
    ),
    (
        Entity::PollOption,
        "SELECT COUNT(*) FROM bx_timeline_polls_answers",
    ),
    (
        Entity::PollOption,
        "SELECT COUNT(*) FROM bx_forum_polls_answers",
    ),
    (Entity::Photo, "SELECT COUNT(*) FROM bx_photos_entries"),
    (Entity::Video, "SELECT COUNT(*) FROM bx_videos_entries"),
    // Folders are counted and skipped.
    (Entity::File, "SELECT COUNT(*) FROM bx_files_main"),
    (Entity::Album, "SELECT COUNT(*) FROM bx_albums_albums"),
    (
        Entity::AlbumMedia,
        "SELECT COUNT(*) FROM bx_albums_files2albums",
    ),
    (Entity::PhotoComment, "SELECT COUNT(*) FROM bx_photos_cmts"),
    (Entity::VideoComment, "SELECT COUNT(*) FROM bx_videos_cmts"),
    (Entity::FileComment, "SELECT COUNT(*) FROM bx_files_cmts"),
    (Entity::AlbumComment, "SELECT COUNT(*) FROM bx_albums_cmts"),
    (
        Entity::AlbumMediaComment,
        "SELECT COUNT(*) FROM bx_albums_cmts_media",
    ),
    (
        Entity::FeedComment,
        "SELECT COUNT(*) FROM bx_timeline_comments",
    ),
    (Entity::Invite, "SELECT COUNT(*) FROM bx_inv_invites"),
    (
        Entity::InviteRequest,
        "SELECT COUNT(*) FROM bx_inv_requests",
    ),
    (Entity::Event, "SELECT COUNT(*) FROM bx_events_data"),
    (Entity::EventComment, "SELECT COUNT(*) FROM bx_events_cmts"),
    (Entity::Talk, "SELECT COUNT(*) FROM bx_messenger_lots"),
    (Entity::Jot, "SELECT COUNT(*) FROM bx_messenger_jots"),
    (
        Entity::Convo,
        "SELECT COUNT(*) FROM bx_convos_conversations",
    ),
    // A conversation's opening text and its replies.
    (
        Entity::ConvoMessage,
        "SELECT COUNT(*) FROM bx_convos_conversations",
    ),
    (Entity::ConvoMessage, "SELECT COUNT(*) FROM bx_convos_cmts"),
    (
        Entity::Page,
        "SELECT COUNT(*) FROM sys_objects_page WHERE module = 'custom'",
    ),
    (
        Entity::MenuItem,
        "SELECT COUNT(*) FROM sys_menu_items WHERE module = 'custom'",
    ),
];

/// Of a module a site may lack: absent from the report when there is
/// nothing of it on either side.
const OPTIONAL: &[Entity] = &[
    Entity::Event,
    Entity::EventComment,
    Entity::EventActivity,
    Entity::Talk,
    Entity::Jot,
    Entity::Convo,
    Entity::ConvoMessage,
    Entity::Page,
    Entity::MenuItem,
];

/// Fills in each entity's source and una-rs totals.
async fn totals(import: &mut Import<'_>) -> anyhow::Result<()> {
    // The files of profiles and items are one entity's rows, and each of
    // their kinds has its totals.
    for entity in Entity::ALL.into_iter().filter(|e| *e != Entity::Upload) {
        let mut source = 0;
        for (_, sql) in SOURCE_COUNTS.iter().filter(|(e, _)| *e == entity) {
            source += source::count_if_installed(&import.source, sql).await?;
        }
        let imported = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM import_ids WHERE entity = $1"#,
            entity.name()
        )
        .fetch_one(import.state.db().rw())
        .await?;
        if OPTIONAL.contains(&entity)
            && source == 0
            && imported == 0
            && !import.report.entities.contains_key(entity.name())
        {
            continue;
        }
        let counts = import.report.counts(entity.name());
        counts.source_total = source;
        counts.imported_total = imported;
    }
    marks::totals(import).await?;
    extras::totals(import).await?;
    attachments::totals(import).await
}

#[cfg(test)]
mod tests {
    #[test]
    fn redacts_passwords() {
        assert_eq!(
            super::redact("mysql://una:secret@localhost:3306/una"),
            "mysql://una:***@localhost:3306/una"
        );
        assert_eq!(
            super::redact("mysql://localhost/una"),
            "mysql://localhost/una"
        );
    }
}
