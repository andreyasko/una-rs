//! Imports a UNA site's MariaDB database into una-rs.
//!
//! - **Re-runnable.** Imported rows get ids derived from their legacy id and
//!   creation time, and every write is an upsert, so running again updates
//!   rather than duplicates. Later runs read only rows added or changed
//!   since the last one; `--full` reads everything and also removes what
//!   the source no longer has.
//! - **Faithful, or narrower.** Privacy settings una-rs can't express
//!   (selected friends, custom lists) import as private to the author, and
//!   the report counts them; nothing becomes more visible than it was.
//! - **Quiet.** Imported mentions, comments and follows announce nothing:
//!   no notifications or emails go out. Activities within the home feed
//!   window are queued for fan-out so home feeds fill.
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
//! invitations come after the items they belong to (see `extras`). Photos, videos, files and albums bring their files
//! from UNA's storage directory (see `media`). Notification settings come
//! after profiles too: the site's defaults and each member's choices per
//! kind and channel (see `notify`), and with the accounts their switches
//! for notification emails and news; each follows UNA on later runs only
//! until someone changes it in una-rs. Not imported yet: the files
//! of posts and profiles, the notifications themselves (the list starts
//! empty) and the wording of emails (edited templates are counted), pages
//! and menus (the starting site stays), votes and favorites. Sessions never are: people
//! sign in again, and their UNA password still works once; push devices
//! neither, which UNA doesn't keep.
//!
//! The source side uses runtime queries: the UNA schema isn't available to
//! check them at compile time. Writes to una-rs are checked as usual.

mod content;
mod extras;
mod fields;
mod languages;
pub mod map;
mod media;
pub mod notify;
mod people;
pub mod php;
mod source;
mod timeline;

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use serde::Serialize;
use sqlx::MySqlPool;
use sqlx::mysql::MySqlPoolOptions;
use una_core::Id;
use una_kernel::AppState;

use crate::map::Entity;

pub struct Options {
    /// `mysql://user:password@host:port/database`
    pub source: String,
    /// Read every row, and remove what the source no longer has.
    pub full: bool,
    /// UNA's `storage/` directory, for the files of photos, videos, files
    /// and albums. Without it those items are skipped.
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
    /// Rows the source has now.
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
    /// UNA's default language (`lang_default`) when it isn't una-rs's
    /// (`site.default_locale`, or English while that isn't served). The
    /// importer doesn't change settings: an admin chooses the default.
    pub default_language_differs: Option<String>,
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
        if !self.skipped_events.is_empty() {
            let events: Vec<String> = self
                .skipped_events
                .iter()
                .map(|(t, n)| format!("{t}: {n}"))
                .collect();
            writeln!(f, "timeline events of other modules: {}", events.join(", "))?;
        }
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

/// Rows per source query and per una-rs transaction.
pub(crate) const BATCH: i64 = 500;

/// State shared by the steps of one run.
pub(crate) struct Import<'a> {
    pub(crate) state: &'a AppState,
    pub(crate) source: MySqlPool,
    pub(crate) full: bool,
    pub(crate) files: Option<std::path::PathBuf>,
    pub(crate) now: i64,
    ids: HashMap<(Entity, i64), Id>,
    fresh: Vec<(Entity, i64, Id)>,
    pub(crate) report: Report,
    /// Imported groups by legacy profile id: their visibility.
    pub(crate) groups: HashMap<i64, &'static str>,
    /// Legacy profile id to legacy account id.
    pub(crate) profile_accounts: HashMap<i64, i64>,
    /// Activities written this run, for fan-out.
    pub(crate) new_activities: Vec<Id>,
}

impl Import<'_> {
    pub(crate) fn id(&self, entity: Entity, legacy: i64) -> Option<Id> {
        self.ids.get(&(entity, legacy)).copied()
    }

    /// Records where a legacy row went; written with the next `flush`.
    pub(crate) fn remember(&mut self, entity: Entity, legacy: i64, id: Id) {
        if self.ids.insert((entity, legacy), id) != Some(id) {
            self.fresh.push((entity, legacy, id));
        }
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
    let source = MySqlPoolOptions::new()
        .max_connections(4)
        .connect(&options.source)
        .await?;
    // The ids steps refer to by entity. Rows of other kinds (profile field
    // values' bookkeeping, a row per notification choice) are read by the
    // steps that keep them, a batch at a time.
    let by_name: HashMap<&str, Entity> = Entity::ALL.iter().map(|e| (e.name(), *e)).collect();
    let names: Vec<String> = Entity::ALL.iter().map(|e| e.name().to_owned()).collect();
    let rows = sqlx::query!(
        "SELECT entity, legacy_id, id FROM import_ids WHERE entity = ANY($1)",
        &names
    )
    .fetch_all(state.db().rw())
    .await?;
    let ids = rows
        .into_iter()
        .filter_map(|r| {
            let entity = *by_name.get(r.entity.as_str())?;
            Some(((entity, r.legacy_id), Id::from_raw(r.id)))
        })
        .collect();
    let mut import = Import {
        state,
        source,
        full: options.full,
        files: options.files.clone(),
        now: started.timestamp(),
        ids,
        fresh: Vec::new(),
        report: Report {
            full: options.full,
            ..Report::default()
        },
        groups: HashMap::new(),
        profile_accounts: HashMap::new(),
        new_activities: Vec::new(),
    };

    languages::languages(&mut import).await?;
    people::accounts(&mut import).await?;
    people::profiles(&mut import).await?;
    fields::fields(&mut import).await?;
    notify::settings(&mut import).await?;
    people::roles(&mut import).await?;
    people::graph(&mut import).await?;
    people::members(&mut import).await?;
    content::categories(&mut import).await?;
    content::posts(&mut import).await?;
    content::discussions(&mut import).await?;
    media::items(&mut import).await?;
    media::albums(&mut import).await?;
    content::comments(&mut import).await?;
    content::reactions(&mut import).await?;
    content::recount(&mut import).await?;
    timeline::activities(&mut import).await?;
    extras::polls(&mut import).await?;
    extras::links(&mut import).await?;
    extras::invites(&mut import).await?;
    timeline::fan_out(&mut import).await?;
    totals(&mut import).await?;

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

/// Fills in each entity's source and una-rs totals.
async fn totals(import: &mut Import<'_>) -> anyhow::Result<()> {
    let counts = [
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
        (
            Entity::Poll,
            "SELECT (SELECT COUNT(*) FROM bx_posts_polls) + (SELECT COUNT(*) FROM bx_timeline_polls)
                    + (SELECT COUNT(*) FROM bx_forum_polls)",
        ),
        (
            Entity::PollOption,
            "SELECT (SELECT COUNT(*) FROM bx_posts_polls_answers) + (SELECT COUNT(*) FROM bx_timeline_polls_answers)
                    + (SELECT COUNT(*) FROM bx_forum_polls_answers)",
        ),
        (
            Entity::Photo,
            "SELECT COUNT(*) FROM bx_photos_entries",
        ),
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
        (Entity::Invite, "SELECT COUNT(*) FROM bx_inv_invites"),
        (Entity::InviteRequest, "SELECT COUNT(*) FROM bx_inv_requests"),
    ];
    for entity in Entity::ALL {
        let sql = counts
            .iter()
            .find(|(e, _)| *e == entity)
            .map(|(_, sql)| *sql);
        let source: i64 = match sql {
            Some(sql) => sqlx::query_scalar(sql)
                .fetch_one(&import.source)
                .await
                .unwrap_or(0),
            None => 0,
        };
        let imported = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM import_ids WHERE entity = $1"#,
            entity.name()
        )
        .fetch_one(import.state.db().rw())
        .await?;
        let counts = import.report.counts(entity.name());
        counts.source_total = source;
        counts.imported_total = imported;
    }
    Ok(())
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
