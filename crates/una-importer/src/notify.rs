//! Notification settings: who gets which notification where, as UNA's
//! notifications module kept it, so that nobody gets from una-rs what they
//! or their site's admin switched off in UNA.
//!
//! - **What UNA has.** Every handler (`bx_notifications_handlers`, an alert's
//!   unit and action) has a setting per delivery (`site`, `email`, `push`)
//!   and type (`personal`: about the recipient's own things; `follow_member`
//!   and `follow_context`: by a profile, or in a space, they follow). A
//!   setting's `value` is the default for members and `active` the admin's
//!   switch for everyone; a member's own answer is a row of
//!   `bx_notifications_settings2users`. What went out was
//!   `active AND COALESCE(member's, value)`. A handler listed in the
//!   module's "events to hide" options (`bx_notifications_events_hide_*`)
//!   never went out on that delivery, which is `active = 0` here.
//! - **Kinds.** [`MAP`] says which settings mean a una-rs kind; several mean
//!   the same one (comments on posts, on discussions, on the timeline are
//!   all `social.comment`), and friendship means two. Settings una-rs has no
//!   kind for (other modules', "someone you follow posted", scores) are
//!   counted by unit, action and type and left out. `site` is the app,
//!   `email` and `push` themselves; a channel the kind doesn't offer is
//!   left out.
//! - **Merging.** Where several settings mean one kind's channel, email and
//!   push go out only if every one of them says so (nobody gets a message
//!   they turned off). The app shows a kind if any of its settings did,
//!   and a setting did only where it was `active`: the app's answer is
//!   `any(active AND answer)`, so one setting's `active` never stands in for
//!   another's answer. Merges of settings that differ are counted
//!   (`mixed`).
//! - **The site's defaults** (`notification_defaults`). Email and push:
//!   `enabled` is every `value`, `allowed` every `active`. The app:
//!   `allowed` is any `active`, `enabled` any `active AND value`. A row is
//!   written only where they differ from what the kind declares.
//! - **Members' choices** (`notification_prefs`), for imported profiles
//!   with a row about at least one of a kind's channel's settings: their
//!   answers (their own row, else the setting's `value`) are merged. An
//!   "off" is always written, also when it is the default: UNA's settings
//!   page writes a row per setting for whoever opens it, which pins them,
//!   and nobody who had a kind off should get it because an admin changes a
//!   default later. An "on" is written only where UNA's own merged default
//!   is off (they switched it on); an "on" that is UNA's default is that
//!   page's snapshot, not a choice. What una-rs's defaults are doesn't
//!   enter into it.
//! - **Re-runs.** The step reads every setting and every choice each run.
//!   What it wrote is kept in `import_ids.written`: a later run writes only
//!   where the source's answer changed since, and never to a row that no
//!   longer is what was written, so what an admin or a member changed in
//!   una-rs stays, and a row they removed isn't brought back. A row one of
//!   them made first is left alone. A row whose settings or choices the
//!   source no longer has is removed, on any run, if it still is what was
//!   written. A member deleted here gets none (`deleted_in_una_rs`). A source that has lost the whole module is taken for a
//!   mistake: the step leaves everything.
//! - **The report.** `notification_default` and `notification_pref` count
//!   rows of una-rs: `read` (and `source`) is the kinds' channels the source
//!   has an answer for, `in una-rs` those the importer wrote and remembers,
//!   and the rest are skipped with a reason: `as_declared` or
//!   `as_una_default` (no row is needed), `set_in_una_rs` or
//!   `already_in_una_rs` (una-rs had its own). The rows of UNA's tables
//!   read and left out are in the report's notification settings.
//! - **Not imported.** The wording: email templates edited in UNA's Studio
//!   (`sys_email_templates` whose subject or body is a custom string) and
//!   the notifications module's own (`bx_notifications_etemplates`) are
//!   counted, to be worded again in una-rs. Push devices: UNA keeps none
//!   (its push service does), so members register again by signing in.
//!   The account's switches (`receive_updates`, `receive_news`) come with
//!   the accounts.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::mysql::MySqlRow;
use una_kernel::Channel;

use crate::map::Entity;
use crate::source::{int, missing_table, text};
use crate::{BATCH, Import};

const DEFAULT: &str = "notification_default";
const PREF: &str = "notification_pref";

/// Imported profiles whose choices are read and written together, and the
/// widest stretch of UNA's profile ids one such read spans: what bounds the
/// rows held at a time.
const WINDOW_PROFILES: usize = BATCH as usize;
const WINDOW_SPAN: i64 = 2_000;

/// Remembered choices of profiles no longer imported, looked at per query.
const SWEEP_BATCH: i64 = 5_000;

/// UNA settings that mean a una-rs kind.
#[derive(Debug, Clone, Copy)]
pub struct Mapping {
    /// The handler's `alert_unit`.
    pub unit: &'static str,
    /// The handler's `alert_action`.
    pub action: &'static str,
    /// The setting's `type`.
    pub setting: &'static str,
    pub kinds: &'static [&'static str],
}

const fn personal(
    unit: &'static str,
    action: &'static str,
    kinds: &'static [&'static str],
) -> Mapping {
    Mapping {
        unit,
        action,
        setting: "personal",
        kinds,
    }
}

/// A setting about a space the recipient follows.
const fn in_context(
    unit: &'static str,
    action: &'static str,
    kinds: &'static [&'static str],
) -> Mapping {
    Mapping {
        unit,
        action,
        setting: "follow_context",
        kinds,
    }
}

const COMMENT: &[&str] = &["social.comment"];
const REPLY: &[&str] = &["social.reply"];
const REACTED: &[&str] = &["social.reacted"];

/// Which of UNA's settings mean which kinds. Only where the meaning is the
/// same: the content modules are the ones una-rs imports, and a vote is
/// UNA's like and a reaction its reaction (both reactions in una-rs). Two
/// reached their recipient as a follower of a group (`follow_context`): a
/// request to join, which went to the group's admins, and a new member,
/// which went to the member themselves, who followed the group on joining
/// (UNA's own API names it `groups.approved` for them).
pub const MAP: &[Mapping] = &[
    personal("meta_mention", "added", &["social.mentioned"]),
    // A request and its acceptance were one handler.
    personal(
        "sys_profiles_friends",
        "connection_added",
        &["graph.friend_requested", "graph.befriended"],
    ),
    personal(
        "sys_profiles_subscriptions",
        "connection_added",
        &["graph.followed"],
    ),
    // Likes of and reactions to the recipient's comment.
    personal("sys_cmts", "doVote", REACTED),
    personal("sys_cmts_reactions", "doVote", REACTED),
    personal("bx_posts", "commentPost", COMMENT),
    personal("bx_posts", "replyPost", REPLY),
    personal("bx_posts", "doVote", REACTED),
    personal("bx_posts_reactions", "doVote", REACTED),
    personal("bx_forum", "commentPost", COMMENT),
    personal("bx_forum", "replyPost", REPLY),
    personal("bx_forum", "doVote", REACTED),
    personal("bx_forum_reactions", "doVote", REACTED),
    personal("bx_photos", "commentPost", COMMENT),
    personal("bx_photos", "replyPost", REPLY),
    personal("bx_photos", "doVote", REACTED),
    personal("bx_photos_reactions", "doVote", REACTED),
    personal("bx_videos", "commentPost", COMMENT),
    personal("bx_videos", "replyPost", REPLY),
    personal("bx_videos", "doVote", REACTED),
    personal("bx_videos_reactions", "doVote", REACTED),
    personal("bx_files", "commentPost", COMMENT),
    personal("bx_files", "replyPost", REPLY),
    personal("bx_files", "doVote", REACTED),
    personal("bx_files_reactions", "doVote", REACTED),
    personal("bx_albums", "commentPost", COMMENT),
    personal("bx_albums", "replyPost", REPLY),
    personal("bx_albums", "doVote", REACTED),
    personal("bx_albums_reactions", "doVote", REACTED),
    personal("bx_albums_media", "commentPost", COMMENT),
    personal("bx_albums_media", "doVote", REACTED),
    personal("bx_timeline", "commentPost", COMMENT),
    personal("bx_timeline", "replyPost", REPLY),
    personal("bx_timeline", "doVote", REACTED),
    personal("bx_timeline_reactions", "doVote", REACTED),
    personal("bx_timeline", "repost", &["timeline.reposted"]),
    personal("bx_messenger", "got_jot_ntfs", &["messages.message"]),
    personal("bx_messenger", "got_mention_ntfs", &["messages.mention"]),
    personal("bx_groups", "join_invitation_notif", &["groups.invited"]),
    in_context("bx_groups", "join_request", &["groups.join_requested"]),
    in_context("bx_groups", "fan_added", &["groups.approved"]),
];

/// The channel of a UNA delivery.
fn channel(delivery: &str) -> Option<Channel> {
    match delivery {
        "site" => Some(Channel::InApp),
        "email" => Some(Channel::Email),
        "push" => Some(Channel::Push),
        _ => None,
    }
}

/// Several settings' answers as one: email and push go out only if every
/// one says so, the app if any does. Also whether they differed.
fn merge(channel: Channel, answers: impl Iterator<Item = bool>) -> (bool, bool) {
    let (mut any, mut all) = (false, true);
    for answer in answers {
        any |= answer;
        all &= answer;
    }
    let merged = match channel {
        Channel::InApp => any,
        Channel::Email | Channel::Push => all,
    };
    (merged, any != all)
}

/// What one setting's answer is worth to its kind's channel. The app shows
/// what any setting showed, and an inactive one showed nothing whatever its
/// answer; for email and push `active` is the kind's `allowed` instead.
fn term(channel: Channel, answer: bool, active: bool) -> bool {
    match channel {
        Channel::InApp => answer && active,
        Channel::Email | Channel::Push => answer,
    }
}

/// What to do with a row una-rs may hold of the source's answer.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// No row is needed to say it, and the importer has none.
    NotNeeded,
    /// The source's answer is what was last written: nothing, whatever
    /// became of the row since.
    Unchanged,
    Write,
    /// The answer needs no row any more: the importer's row goes.
    Remove,
    /// The row isn't what the importer wrote: an admin or member changed
    /// or removed it.
    Changed,
    /// The importer never wrote it, and una-rs has one of its own that says
    /// otherwise.
    Theirs,
    /// The importer never wrote it, and una-rs has one that says the same.
    Already,
}

/// `source` is the source's answer now, `needed` whether a row is needed
/// to say it, `written` what the importer last wrote and `current` the row
/// as it is.
fn decide<T: PartialEq>(
    source: &T,
    needed: bool,
    written: Option<&T>,
    current: Option<&T>,
) -> Step {
    match written {
        None if !needed => Step::NotNeeded,
        None => match current {
            None => Step::Write,
            Some(current) if current == source => Step::Already,
            Some(_) => Step::Theirs,
        },
        Some(written) if written == source => Step::Unchanged,
        Some(written) if current != Some(written) => Step::Changed,
        Some(_) if needed => Step::Write,
        Some(_) => Step::Remove,
    }
}

/// Where the window of imported profiles `(UNA's id, una-rs's)` that
/// starts at `start` ends: after [`WINDOW_PROFILES`] of them, or before the
/// first whose UNA id is more than [`WINDOW_SPAN`] past the window's first.
/// `profiles` is in the order of UNA's ids.
fn window_end(profiles: &[(i64, i64)], start: usize) -> usize {
    let first = profiles[start].0;
    let within = profiles[start..]
        .iter()
        .take(WINDOW_PROFILES)
        .take_while(|p| p.0 - first <= WINDOW_SPAN)
        .count();
    start + within.max(1)
}

/// The `import_ids` key of a row: its parts, hashed.
fn key_id(parts: &[&str]) -> i64 {
    let digest = Sha256::digest(parts.join("\0").as_bytes());
    let mut bytes = [0_u8; 8];
    bytes.copy_from_slice(&digest[..8]);
    i64::from_be_bytes(bytes) & i64::MAX
}

fn default_key(kind: &str, channel: Channel) -> i64 {
    key_id(&[kind, channel.as_str()])
}

fn pref_key(profile: i64, kind: &str, channel: Channel) -> i64 {
    key_id(&[&profile.to_string(), kind, channel.as_str()])
}

/// One row of `bx_notifications_settings` with its handler.
struct Setting {
    id: i64,
    /// `unit/action/type`, as the report names it.
    name: String,
    value: bool,
    active: bool,
    /// Whether [`MAP`] has it.
    mapped: bool,
    /// Why no kind's channel takes it, when none does.
    left_out: Option<&'static str>,
}

/// A kind's channel, and the settings that mean it.
struct Target {
    kind: &'static str,
    channel: Channel,
    /// What the kind declares for the channel.
    declared: bool,
    settings: Vec<usize>,
    /// UNA's default for members, the settings' `value`s merged.
    enabled: bool,
    /// The admin's switch, their `active`s merged.
    allowed: bool,
    /// Whether either was merged from settings that differ.
    mixed: bool,
}

/// What the importer last wrote of a default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct WrittenDefault {
    kind: String,
    channel: String,
    enabled: bool,
    allowed: bool,
}

/// What the importer last wrote of a profile's choice; the profile is the
/// `import_ids` row's `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct WrittenPref {
    kind: String,
    channel: String,
    enabled: bool,
}

pub(crate) async fn settings(import: &mut Import<'_>) -> anyhow::Result<()> {
    templates(import).await?;
    let rows = match sqlx::query(
        "SELECT s.id, s.handler_id, h.alert_unit, h.alert_action, s.delivery, s.type, s.value, s.active
         FROM bx_notifications_settings s JOIN bx_notifications_handlers h ON h.id = s.handler_id
         ORDER BY s.id",
    )
    .fetch_all(&import.source)
    .await
    {
        Ok(rows) => rows,
        Err(e) if missing_table(&e) => {
            import.report.notification_settings.not_installed = true;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };
    let hidden = hidden_handlers(import).await?;
    let (settings, mut targets) = gather(import, &rows, &hidden);
    for target in &mut targets {
        let of = |s: &usize| &settings[*s];
        let (allowed, mixed_active) =
            merge(target.channel, target.settings.iter().map(|s| of(s).active));
        // Where the admin switched every setting off, `allowed` says so, and
        // `enabled` keeps the answers for the day the channel is allowed.
        let (enabled, mixed_value) = merge(
            target.channel,
            target
                .settings
                .iter()
                .map(|s| term(target.channel, of(s).value, of(s).active || !allowed)),
        );
        target.enabled = enabled;
        target.allowed = allowed;
        target.mixed = mixed_value || mixed_active;
    }
    count_settings(import, &settings);
    defaults(import, &targets).await?;
    prefs(import, &settings, &targets).await?;
    // What the importer holds now, read back rather than tallied: a row
    // the source calls for and nothing accounts for shows in the report.
    for entity in [DEFAULT, PREF] {
        let held = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM import_ids WHERE entity = $1"#,
            entity
        )
        .fetch_one(import.state.db().rw())
        .await?;
        let counts = import.report.counts(entity);
        counts.source_total = counts.read as i64;
        counts.imported_total = held;
    }
    Ok(())
}

/// Each row as a setting, and the kinds' channels they mean.
fn gather(
    import: &Import<'_>,
    rows: &[MySqlRow],
    hidden: &HashSet<(Channel, i64)>,
) -> (Vec<Setting>, Vec<Target>) {
    let by_alert: HashMap<(&str, &str, &str), &Mapping> = MAP
        .iter()
        .map(|m| ((m.unit, m.action, m.setting), m))
        .collect();
    let state = import.state;
    let mut settings: Vec<Setting> = Vec::with_capacity(rows.len());
    let mut targets: Vec<Target> = Vec::new();
    let mut target_of: HashMap<(&'static str, Channel), usize> = HashMap::new();
    for row in rows {
        let (unit, action) = (text(row, "alert_unit"), text(row, "alert_action"));
        let (delivery, setting_type) = (text(row, "delivery"), text(row, "type"));
        let channel = channel(&delivery);
        let mapping = by_alert
            .get(&(unit.as_str(), action.as_str(), setting_type.as_str()))
            .filter(|_| channel.is_some());
        let index = settings.len();
        let mut left_out = None;
        if let (Some(mapping), Some(channel)) = (mapping, channel) {
            let mut taken = false;
            for kind in mapping.kinds {
                let Some(spec) = state.notifications().iter().find(|n| n.kind == *kind) else {
                    left_out.get_or_insert("module_not_running");
                    continue;
                };
                let Some(declared) = spec.default_for(channel) else {
                    left_out.get_or_insert("channel_not_offered");
                    continue;
                };
                let at = *target_of.entry((*kind, channel)).or_insert_with(|| {
                    targets.push(Target {
                        kind,
                        channel,
                        declared,
                        settings: Vec::new(),
                        enabled: declared,
                        allowed: true,
                        mixed: false,
                    });
                    targets.len() - 1
                });
                targets[at].settings.push(index);
                taken = true;
            }
            if taken {
                left_out = None;
            }
        }
        let hidden_here = channel.is_some_and(|c| hidden.contains(&(c, int(row, "handler_id"))));
        settings.push(Setting {
            id: int(row, "id"),
            name: format!("{unit}/{action}/{setting_type}"),
            value: int(row, "value") != 0,
            active: int(row, "active") != 0 && !hidden_here,
            mapped: mapping.is_some(),
            left_out,
        });
    }
    (settings, targets)
}

fn count_settings(import: &mut Import<'_>, settings: &[Setting]) {
    let report = &mut import.report.notification_settings;
    for setting in settings {
        report.settings_read += 1;
        if !setting.mapped {
            *report.settings_left_out.entry("unmapped").or_default() += 1;
            report
                .unmapped
                .entry(setting.name.clone())
                .or_default()
                .settings += 1;
        } else if let Some(reason) = setting.left_out {
            *report.settings_left_out.entry(reason).or_default() += 1;
        }
    }
}

/// The handlers the module's "events to hide" options name, by channel.
async fn hidden_handlers(import: &Import<'_>) -> anyhow::Result<HashSet<(Channel, i64)>> {
    let rows = match sqlx::query(
        "SELECT name, value FROM sys_options
         WHERE name IN ('bx_notifications_events_hide_site', 'bx_notifications_events_hide_email',
                        'bx_notifications_events_hide_push')",
    )
    .fetch_all(&import.source)
    .await
    {
        Ok(rows) => rows,
        Err(e) if missing_table(&e) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let mut hidden = HashSet::new();
    for row in &rows {
        let name = text(row, "name");
        let Some(channel) = name.rsplit('_').next().and_then(channel) else {
            continue;
        };
        for id in text(row, "value").split(',') {
            if let Ok(id) = id.trim().parse::<i64>() {
                hidden.insert((channel, id));
            }
        }
    }
    Ok(hidden)
}

/// Counts the wording an admin made in UNA, which isn't imported.
async fn templates(import: &mut Import<'_>) -> anyhow::Result<()> {
    let rows = match sqlx::query("SELECT Subject, Body FROM sys_email_templates")
        .fetch_all(&import.source)
        .await
    {
        Ok(rows) => rows,
        Err(e) if missing_table(&e) => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    let templates: Vec<(String, String)> = rows
        .iter()
        .map(|r| (text(r, "Subject"), text(r, "Body")))
        .collect();
    let keys: Vec<&String> = templates
        .iter()
        .flat_map(|(subject, body)| [subject, body])
        .filter(|k| !k.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // Studio's editor files the strings it saves under `Custom`.
    let mut custom: HashSet<String> = HashSet::new();
    for chunk in keys.chunks(BATCH as usize) {
        let sql = format!(
            "SELECT k.`Key` AS k FROM sys_localization_keys k
             JOIN sys_localization_categories c ON c.ID = k.IDCategory
             WHERE c.Name = 'Custom' AND k.`Key` IN ({})",
            vec!["?"; chunk.len()].join(", ")
        );
        // Only `?` placeholders are interpolated; the keys are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for key in chunk {
            query = query.bind(key.as_str());
        }
        match query.fetch_all(&import.source).await {
            Ok(rows) => custom.extend(rows.iter().map(|r| text(r, "k"))),
            Err(e) if missing_table(&e) => break,
            Err(e) => return Err(e.into()),
        }
    }
    let edited = templates
        .iter()
        .filter(|(subject, body)| custom.contains(subject) || custom.contains(body))
        .count();
    let own: i64 = match sqlx::query_scalar("SELECT COUNT(*) FROM bx_notifications_etemplates")
        .fetch_one(&import.source)
        .await
    {
        Ok(n) => n,
        Err(e) if missing_table(&e) => 0,
        Err(e) => return Err(e.into()),
    };
    let report = &mut import.report.notification_settings;
    report.edited_email_templates = edited as u64;
    report.notification_templates = u64::try_from(own).unwrap_or(0);
    Ok(())
}

/// The site's defaults, from `value` and `active`.
async fn defaults(import: &mut Import<'_>, targets: &[Target]) -> anyhow::Result<()> {
    let mut tx = import.state.db().rw().begin().await?;
    let written: HashMap<i64, WrittenDefault> = sqlx::query!(
        "SELECT legacy_id, written FROM import_ids WHERE entity = $1",
        DEFAULT
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .filter_map(|r| Some((r.legacy_id, serde_json::from_value(r.written?).ok()?)))
    .collect();
    let current: HashMap<(String, String), (bool, bool)> =
        sqlx::query!("SELECT kind, channel, enabled, allowed FROM notification_defaults")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .map(|r| ((r.kind, r.channel), (r.enabled, r.allowed)))
            .collect();
    let mut seen: HashSet<i64> = HashSet::new();
    let mut set: Vec<(i64, WrittenDefault)> = Vec::new();
    let mut gone: Vec<(String, String)> = Vec::new();
    let mut forgotten: Vec<i64> = Vec::new();
    for target in targets {
        import.report.counts(DEFAULT).read += 1;
        if target.mixed {
            import.report.note(DEFAULT, "mixed");
        }
        let key = default_key(target.kind, target.channel);
        seen.insert(key);
        let source = (target.enabled, target.allowed);
        let at = (target.kind.to_owned(), target.channel.as_str().to_owned());
        let step = decide(
            &source,
            source != (target.declared, true),
            written.get(&key).map(|w| (w.enabled, w.allowed)).as_ref(),
            current.get(&at),
        );
        match step {
            Step::NotNeeded => import.report.skip(DEFAULT, "as_declared"),
            Step::Unchanged => {}
            Step::Write => set.push((
                key,
                WrittenDefault {
                    kind: at.0,
                    channel: at.1,
                    enabled: target.enabled,
                    allowed: target.allowed,
                },
            )),
            Step::Remove => {
                gone.push(at);
                forgotten.push(key);
                import.report.skip(DEFAULT, "as_declared");
            }
            Step::Changed => import.report.note(DEFAULT, "changed_in_una_rs"),
            Step::Theirs => import.report.skip(DEFAULT, "set_in_una_rs"),
            Step::Already => import.report.skip(DEFAULT, "already_in_una_rs"),
        }
    }
    // Defaults whose settings the source no longer has (or whose kind this
    // server no longer has): gone if still as written, and forgotten.
    for (key, was) in &written {
        if seen.contains(key) {
            continue;
        }
        let at = (was.kind.clone(), was.channel.clone());
        if current.get(&at) == Some(&(was.enabled, was.allowed)) {
            gone.push(at);
        }
        forgotten.push(*key);
    }
    // The table's trigger tells every server for each statement, even one
    // that changes no row: none runs when there is nothing to change.
    write_defaults(&mut tx, &set, &gone).await?;
    forget(&mut tx, DEFAULT, &forgotten).await?;
    tx.commit().await?;
    let counts = import.report.counts(DEFAULT);
    counts.imported += set.len() as u64;
    counts.removed += gone.len() as u64;
    Ok(())
}

async fn write_defaults(
    tx: &mut sqlx::PgConnection,
    set: &[(i64, WrittenDefault)],
    gone: &[(String, String)],
) -> anyhow::Result<()> {
    if !set.is_empty() {
        let kinds: Vec<String> = set.iter().map(|d| d.1.kind.clone()).collect();
        let channels: Vec<String> = set.iter().map(|d| d.1.channel.clone()).collect();
        let enabled: Vec<bool> = set.iter().map(|d| d.1.enabled).collect();
        let allowed: Vec<bool> = set.iter().map(|d| d.1.allowed).collect();
        sqlx::query!(
            "INSERT INTO notification_defaults (kind, channel, enabled, allowed)
             SELECT * FROM UNNEST($1::text[], $2::text[], $3::bool[], $4::bool[])
             ON CONFLICT (kind, channel) DO UPDATE
             SET enabled = EXCLUDED.enabled, allowed = EXCLUDED.allowed, updated_at = now()",
            &kinds,
            &channels,
            &enabled,
            &allowed,
        )
        .execute(&mut *tx)
        .await?;
        let rows: Vec<(i64, i64, serde_json::Value)> = set
            .iter()
            .map(|(key, d)| Ok((*key, 0, serde_json::to_value(d)?)))
            .collect::<anyhow::Result<_>>()?;
        remember(&mut *tx, DEFAULT, &rows).await?;
    }
    if !gone.is_empty() {
        let kinds: Vec<String> = gone.iter().map(|g| g.0.clone()).collect();
        let channels: Vec<String> = gone.iter().map(|g| g.1.clone()).collect();
        sqlx::query!(
            "DELETE FROM notification_defaults
             WHERE (kind, channel) IN (SELECT * FROM UNNEST($1::text[], $2::text[]))",
            &kinds,
            &channels,
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(())
}

/// Records what was written of rows, by their `import_ids` key.
async fn remember(
    conn: &mut sqlx::PgConnection,
    entity: &str,
    rows: &[(i64, i64, serde_json::Value)],
) -> anyhow::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let keys: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let ids: Vec<i64> = rows.iter().map(|r| r.1).collect();
    let written: Vec<String> = rows.iter().map(|r| r.2.to_string()).collect();
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, imported_at, written)
         SELECT $1, u.key, u.id, now(), u.written::jsonb
         FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (key, id, written)
         ON CONFLICT (entity, legacy_id) DO UPDATE
         SET id = EXCLUDED.id, imported_at = now(), written = EXCLUDED.written",
        entity,
        &keys,
        &ids,
        &written,
    )
    .execute(conn)
    .await?;
    Ok(())
}

async fn forget(conn: &mut sqlx::PgConnection, entity: &str, keys: &[i64]) -> anyhow::Result<()> {
    if keys.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        entity,
        keys,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// Members' own choices: every "off", and an "on" over UNA's "off".
async fn prefs(
    import: &mut Import<'_>,
    settings: &[Setting],
    targets: &[Target],
) -> anyhow::Result<()> {
    let by_id: HashMap<i64, usize> = settings
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id, i))
        .collect();
    let mut targets_of: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, target) in targets.iter().enumerate() {
        for setting in &target.settings {
            targets_of.entry(*setting).or_default().push(at);
        }
    }
    let (taken, of_taken) = count_choices(import, settings, &by_id).await?;

    // Every imported profile in the order of UNA's ids, a window at a
    // time: its rows in UNA, its rows here and what the importer wrote of
    // them. A window's read is a range of the index for each setting.
    let mut profiles: Vec<(i64, i64)> = import
        .legacy_ids(Entity::Profile)
        .into_iter()
        .map(|(legacy, id)| (legacy, id.get()))
        .collect();
    profiles.sort_unstable();
    let rows_sql = format!(
        "SELECT user_id, setting_id, active FROM bx_notifications_settings2users
         WHERE setting_id IN ({}) AND user_id BETWEEN ? AND ?",
        vec!["?"; taken.len()].join(", ")
    );
    let choices = Choices {
        settings,
        targets,
        by_id,
        targets_of,
        taken,
        rows_sql,
    };
    let mut matched = 0_u64;
    let mut start = 0;
    while start < profiles.len() {
        let first = profiles[start].0;
        let end = window_end(&profiles, start);
        let window = &profiles[start..end];
        start = end;
        matched += prefs_window(import, &choices, window, first).await?;
    }
    // Rows of taken settings that no imported profile's window matched.
    let strangers = of_taken.saturating_sub(matched);
    if strangers > 0 {
        *import
            .report
            .notification_settings
            .choices_left_out
            .entry("profile_not_imported")
            .or_default() += strangers;
    }
    unimported_prefs(import).await
}

/// What each window of profiles is read against.
struct Choices<'a> {
    settings: &'a [Setting],
    targets: &'a [Target],
    by_id: HashMap<i64, usize>,
    /// The targets each setting is part of.
    targets_of: HashMap<usize, Vec<usize>>,
    /// The settings some kind takes, whose rows are read.
    taken: Vec<i64>,
    rows_sql: String,
}

/// What a window of profiles' choices comes to.
#[derive(Default)]
struct PrefChanges {
    seen: HashSet<i64>,
    set: Vec<(i64, i64, WrittenPref)>,
    gone: Vec<(i64, String, String)>,
    forgotten: Vec<i64>,
}

/// Counts every setting's rows; answers the settings some kind takes and
/// how many rows they have.
async fn count_choices(
    import: &mut Import<'_>,
    settings: &[Setting],
    by_id: &HashMap<i64, usize>,
) -> anyhow::Result<(Vec<i64>, u64)> {
    // How many rows each setting has, from the index that leads on it: what
    // was read and what is left out, without reading the rows. Only those
    // of settings some kind takes are read, below.
    let mut taken: Vec<i64> = Vec::new();
    let mut of_taken = 0_u64;
    for row in sqlx::query(
        "SELECT setting_id, COUNT(*) AS n FROM bx_notifications_settings2users GROUP BY setting_id",
    )
    .fetch_all(&import.source)
    .await?
    {
        let n = u64::try_from(int(&row, "n")).unwrap_or(0);
        let report = &mut import.report.notification_settings;
        report.choices_read += n;
        let reason = match by_id.get(&int(&row, "setting_id")) {
            None => "no_setting",
            Some(&index) if !settings[index].mapped => {
                report
                    .unmapped
                    .entry(settings[index].name.clone())
                    .or_default()
                    .overrides += n;
                "unmapped"
            }
            Some(&index) => match settings[index].left_out {
                Some(reason) => reason,
                None => {
                    taken.push(settings[index].id);
                    of_taken += n;
                    continue;
                }
            },
        };
        *report.choices_left_out.entry(reason).or_default() += n;
    }
    taken.sort_unstable();
    Ok((taken, of_taken))
}

/// Brings a window of profiles' choices; answers how many of UNA's rows
/// it matched.
async fn prefs_window(
    import: &mut Import<'_>,
    c: &Choices<'_>,
    window: &[(i64, i64)],
    first: i64,
) -> anyhow::Result<u64> {
    let (mut chosen, matched) = read_choices(import, c, window, first).await?;
    let ids: Vec<i64> = window.iter().map(|p| p.1).collect();
    let mut tx = import.state.db().rw().begin().await?;
    // Held before their status is read, as `una_notify` holds recipients:
    // what forgets a deleted one's choices waits for these, or these see it
    // deleted.
    sqlx::query!(
        "SELECT 1 AS one FROM profiles WHERE id = ANY($1) ORDER BY id FOR KEY SHARE",
        &ids,
    )
    .fetch_all(&mut *tx)
    .await?;
    // Someone deleted here has no choices: UNA's are left out, and what is
    // remembered of those brought before goes, below.
    for profile in crate::people::gone(&mut *tx, &ids).await? {
        if let Some(own) = chosen.remove(&profile.get()) {
            *import
                .report
                .notification_settings
                .choices_left_out
                .entry("deleted_in_una_rs")
                .or_default() += own.len() as u64;
        }
    }
    let written = written_prefs(&mut tx, &ids).await?;
    if chosen.is_empty() && written.is_empty() {
        return Ok(matched);
    }
    let current: HashMap<(i64, String, String), bool> = sqlx::query!(
            "SELECT profile_id, kind, channel, enabled FROM notification_prefs WHERE profile_id = ANY($1)",
            &ids,
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|r| ((r.profile_id, r.kind, r.channel), r.enabled))
        .collect();
    let mut changes = decide_prefs(import, c, &ids, &chosen, &written, &current);
    // Choices the source no longer has (the member's rows are gone, or
    // the kind's settings are): gone if still as written, and forgotten.
    for (key, (profile, was)) in &written {
        if changes.seen.contains(key) {
            continue;
        }
        let at = (*profile, was.kind.clone(), was.channel.clone());
        if current.get(&at) == Some(&was.enabled) {
            changes.gone.push(at);
        }
        changes.forgotten.push(*key);
    }
    write_prefs(&mut tx, &changes.set).await?;
    remove_prefs(&mut tx, &changes.gone).await?;
    forget(&mut tx, PREF, &changes.forgotten).await?;
    tx.commit().await?;
    let counts = import.report.counts(PREF);
    counts.imported += changes.set.len() as u64;
    counts.removed += changes.gone.len() as u64;
    Ok(matched)
}

/// A window's rows in UNA, by profile and setting; answers how many
/// matched an imported profile too.
async fn read_choices(
    import: &Import<'_>,
    c: &Choices<'_>,
    window: &[(i64, i64)],
    first: i64,
) -> anyhow::Result<(HashMap<i64, HashMap<usize, bool>>, u64)> {
    let una_ids: HashMap<i64, i64> = window.iter().copied().collect();
    let mut matched = 0_u64;
    let mut chosen: HashMap<i64, HashMap<usize, bool>> = HashMap::new();
    if !c.taken.is_empty() {
        // Only `?` placeholders are interpolated; the ids are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(c.rows_sql.clone()));
        for id in &c.taken {
            query = query.bind(id);
        }
        let last = window.last().map_or(first, |p| p.0);
        for row in query
            .bind(first)
            .bind(last)
            .fetch_all(&import.source)
            .await?
        {
            let (Some(profile), Some(&index)) = (
                una_ids.get(&int(&row, "user_id")),
                c.by_id.get(&int(&row, "setting_id")),
            ) else {
                continue;
            };
            matched += 1;
            chosen
                .entry(*profile)
                .or_default()
                .insert(index, int(&row, "active") != 0);
        }
    }
    Ok((chosen, matched))
}

fn decide_prefs(
    import: &mut Import<'_>,
    c: &Choices<'_>,
    ids: &[i64],
    chosen: &HashMap<i64, HashMap<usize, bool>>,
    written: &HashMap<i64, (i64, WrittenPref)>,
    current: &HashMap<(i64, String, String), bool>,
) -> PrefChanges {
    let mut changes = PrefChanges::default();
    for profile in ids {
        let Some(own) = chosen.get(profile) else {
            continue;
        };
        let about: BTreeSet<usize> = own
            .keys()
            .flat_map(|setting| c.targets_of.get(setting).into_iter().flatten().copied())
            .collect();
        for at in about {
            let target = &c.targets[at];
            import.report.counts(PREF).read += 1;
            let (enabled, mixed) = merge(
                target.channel,
                target.settings.iter().map(|s| {
                    let answer = own.get(s).copied().unwrap_or(c.settings[*s].value);
                    term(
                        target.channel,
                        answer,
                        c.settings[*s].active || !target.allowed,
                    )
                }),
            );
            if mixed {
                import.report.note(PREF, "mixed");
            }
            let key = pref_key(*profile, target.kind, target.channel);
            changes.seen.insert(key);
            let (kind, channel) = (target.kind.to_owned(), target.channel.as_str().to_owned());
            // An "off" is theirs whatever the default; an "on" only
            // over UNA's own "off".
            let step = decide(
                &enabled,
                !enabled || !target.enabled,
                written.get(&key).map(|w| &w.1.enabled),
                current.get(&(*profile, kind.clone(), channel.clone())),
            );
            match step {
                Step::NotNeeded => import.report.skip(PREF, "as_una_default"),
                Step::Unchanged => {}
                Step::Write => changes.set.push((
                    key,
                    *profile,
                    WrittenPref {
                        kind,
                        channel,
                        enabled,
                    },
                )),
                Step::Remove => {
                    changes.gone.push((*profile, kind, channel));
                    changes.forgotten.push(key);
                    import.report.skip(PREF, "as_una_default");
                }
                Step::Changed => import.report.note(PREF, "changed_in_una_rs"),
                Step::Theirs => import.report.skip(PREF, "set_in_una_rs"),
                Step::Already => import.report.skip(PREF, "already_in_una_rs"),
            }
        }
    }
    changes
}

/// Choices written for profiles that are no longer imported (a full run
/// found them gone from UNA): gone too if still as written.
async fn unimported_prefs(import: &mut Import<'_>) -> anyhow::Result<()> {
    let mut after = -1_i64;
    loop {
        let rows = sqlx::query!(
            "SELECT i.legacy_id, i.id, i.written FROM import_ids i
             WHERE i.entity = $1 AND i.legacy_id > $2
               AND NOT EXISTS (SELECT 1 FROM import_ids p WHERE p.entity = $3 AND p.id = i.id)
             ORDER BY i.legacy_id LIMIT $4",
            PREF,
            after,
            Entity::Profile.name(),
            SWEEP_BATCH,
        )
        .fetch_all(import.state.db().rw())
        .await?;
        let Some(last) = rows.last().map(|r| r.legacy_id) else {
            break;
        };
        after = last;
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let mut tx = import.state.db().rw().begin().await?;
        let current: HashMap<(i64, String, String), bool> = sqlx::query!(
            "SELECT profile_id, kind, channel, enabled FROM notification_prefs WHERE profile_id = ANY($1)",
            &ids,
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|r| ((r.profile_id, r.kind, r.channel), r.enabled))
        .collect();
        let mut gone: Vec<(i64, String, String)> = Vec::new();
        let mut forgotten: Vec<i64> = Vec::new();
        for row in rows {
            forgotten.push(row.legacy_id);
            let Some(was) = row
                .written
                .and_then(|w| serde_json::from_value::<WrittenPref>(w).ok())
            else {
                continue;
            };
            let at = (row.id, was.kind, was.channel);
            if current.get(&at) == Some(&was.enabled) {
                gone.push(at);
            }
        }
        remove_prefs(&mut tx, &gone).await?;
        forget(&mut tx, PREF, &forgotten).await?;
        tx.commit().await?;
        import.report.counts(PREF).removed += gone.len() as u64;
    }
    Ok(())
}

/// What the importer wrote of these profiles' choices, by `import_ids` key,
/// with the profile.
async fn written_prefs(
    conn: &mut sqlx::PgConnection,
    profiles: &[i64],
) -> anyhow::Result<HashMap<i64, (i64, WrittenPref)>> {
    Ok(sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1 AND id = ANY($2)",
        PREF,
        profiles,
    )
    .fetch_all(conn)
    .await?
    .into_iter()
    .filter_map(|r| {
        let was = serde_json::from_value(r.written?).ok()?;
        Some((r.legacy_id, (r.id, was)))
    })
    .collect())
}

/// Writes choices, and what was written of each by its `import_ids` key.
async fn write_prefs(
    conn: &mut sqlx::PgConnection,
    set: &[(i64, i64, WrittenPref)],
) -> anyhow::Result<()> {
    if set.is_empty() {
        return Ok(());
    }
    let profiles: Vec<i64> = set.iter().map(|s| s.1).collect();
    let kinds: Vec<String> = set.iter().map(|s| s.2.kind.clone()).collect();
    let channels: Vec<String> = set.iter().map(|s| s.2.channel.clone()).collect();
    let enabled: Vec<bool> = set.iter().map(|s| s.2.enabled).collect();
    sqlx::query!(
        "INSERT INTO notification_prefs (profile_id, kind, channel, enabled)
         SELECT * FROM UNNEST($1::bigint[], $2::text[], $3::text[], $4::bool[])
         ON CONFLICT (profile_id, kind, channel) DO UPDATE SET enabled = EXCLUDED.enabled
         WHERE notification_prefs.enabled <> EXCLUDED.enabled",
        &profiles,
        &kinds,
        &channels,
        &enabled,
    )
    .execute(&mut *conn)
    .await?;
    let rows: Vec<(i64, i64, serde_json::Value)> = set
        .iter()
        .map(|(key, profile, pref)| Ok((*key, *profile, serde_json::to_value(pref)?)))
        .collect::<anyhow::Result<_>>()?;
    remember(conn, PREF, &rows).await
}

async fn remove_prefs(
    conn: &mut sqlx::PgConnection,
    gone: &[(i64, String, String)],
) -> anyhow::Result<()> {
    if gone.is_empty() {
        return Ok(());
    }
    let profiles: Vec<i64> = gone.iter().map(|g| g.0).collect();
    let kinds: Vec<String> = gone.iter().map(|g| g.1.clone()).collect();
    let channels: Vec<String> = gone.iter().map(|g| g.2.clone()).collect();
    sqlx::query!(
        "DELETE FROM notification_prefs p
         USING UNNEST($1::bigint[], $2::text[], $3::text[]) AS u (profile, kind, channel)
         WHERE p.profile_id = u.profile AND p.kind = u.kind AND p.channel = u.channel",
        &profiles,
        &kinds,
        &channels,
    )
    .execute(conn)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn every_mapped_kind_is_declared_and_no_setting_is_mapped_twice() {
        let registry = una_kernel::Registry::build(&una_server::standard_modules()).unwrap();
        let declared: HashSet<&str> = registry.notifications().iter().map(|n| n.kind).collect();
        let mut alerts = HashSet::new();
        for mapping in MAP {
            assert!(
                alerts.insert((mapping.unit, mapping.action, mapping.setting)),
                "{mapping:?} is in the map twice"
            );
            assert!(!mapping.kinds.is_empty(), "{mapping:?}");
            assert!(
                matches!(
                    mapping.setting,
                    "personal" | "follow_member" | "follow_context"
                ),
                "{mapping:?}"
            );
            for kind in mapping.kinds {
                assert!(
                    declared.contains(kind),
                    "{kind} of {mapping:?} is not a kind any module declares"
                );
            }
        }
        // Kinds UNA has no setting for stay as una-rs declares them. A new
        // kind belongs in the map or here.
        let mapped: HashSet<&str> = MAP.iter().flat_map(|m| m.kinds.iter().copied()).collect();
        let mut unmapped: Vec<&str> = declared.difference(&mapped).copied().collect();
        unmapped.sort_unstable();
        assert_eq!(
            unmapped,
            [
                "discussions.reply",
                "invites.joined",
                "payments.charge_failed",
                "payments.renewal_ahead",
                "threads.reply",
                "threads.started"
            ]
        );
        // A member of a group followed it on joining, so "a new member" came
        // to them as the group's follower: una-rs's "you were approved".
        assert!(MAP.iter().any(|m| {
            (m.unit, m.action, m.setting) == ("bx_groups", "fan_added", "follow_context")
                && m.kinds == ["groups.approved"]
        }));
    }

    #[test]
    fn email_and_push_are_off_if_any_is_and_the_app_if_all_are() {
        for channel in [Channel::Email, Channel::Push] {
            assert_eq!(merge(channel, [true, true].into_iter()), (true, false));
            assert_eq!(merge(channel, [true, false].into_iter()), (false, true));
            assert_eq!(merge(channel, [false, false].into_iter()), (false, false));
        }
        assert_eq!(
            merge(Channel::InApp, [true, false].into_iter()),
            (true, true)
        );
        assert_eq!(
            merge(Channel::InApp, [false, false].into_iter()),
            (false, false)
        );
        assert_eq!(merge(Channel::InApp, [true].into_iter()), (true, false));
        assert_eq!(channel("site"), Some(Channel::InApp));
        assert_eq!(channel("sms"), None);
    }

    #[test]
    fn the_app_shows_what_an_active_setting_showed() {
        // (answer, active) of two settings of one kind.
        let app = |parts: [(bool, bool); 2]| {
            merge(
                Channel::InApp,
                parts
                    .into_iter()
                    .map(|(answer, active)| term(Channel::InApp, answer, active)),
            )
            .0
        };
        // One switched off for everyone and answered "on", the other
        // allowed and answered "off": UNA showed neither.
        assert!(!app([(true, false), (false, true)]));
        assert!(app([(true, false), (true, true)]));
        assert!(!app([(true, false), (true, false)]));
        // Email and push keep the answer; `active` is the kind's `allowed`.
        for channel in [Channel::Email, Channel::Push] {
            assert!(term(channel, true, false));
            assert!(!term(channel, false, true));
        }
    }

    #[test]
    fn a_row_is_written_once_and_left_to_whoever_changed_it() {
        // Never written.
        assert_eq!(decide(&false, true, None, None), Step::Write);
        assert_eq!(decide(&true, false, None, None), Step::NotNeeded);
        assert_eq!(decide(&false, true, None, Some(&true)), Step::Theirs);
        assert_eq!(decide(&false, true, None, Some(&false)), Step::Already);
        assert_eq!(decide(&true, false, None, Some(&false)), Step::NotNeeded);
        // Written, and the source says the same: nothing, whatever became
        // of the row.
        for current in [Some(&false), Some(&true), None] {
            assert_eq!(decide(&false, true, Some(&false), current), Step::Unchanged);
        }
        assert_eq!(
            decide(&false, false, Some(&false), Some(&false)),
            Step::Unchanged
        );
        // Written, and the source changed.
        assert_eq!(decide(&true, true, Some(&false), Some(&false)), Step::Write);
        assert_eq!(
            decide(&true, false, Some(&false), Some(&false)),
            Step::Remove
        );
        assert_eq!(
            decide(&true, true, Some(&false), Some(&true)),
            Step::Changed
        );
        assert_eq!(decide(&true, false, Some(&false), None), Step::Changed);
    }

    #[test]
    fn windows_cover_every_profile_and_stay_small() {
        // 1,200 profiles in a row, a gap, and two more far apart.
        let mut profiles: Vec<(i64, i64)> = (1..=1_200).map(|id| (id, id * 10)).collect();
        profiles.extend([(50_000, 1), (50_000 + WINDOW_SPAN, 2), (90_000, 3)]);
        let mut windows = Vec::new();
        let mut start = 0;
        while start < profiles.len() {
            let end = window_end(&profiles, start);
            assert!(end > start);
            windows.push((profiles[start].0, profiles[end - 1].0, end - start));
            start = end;
        }
        assert_eq!(
            windows,
            [
                (1, 500, 500),
                (501, 1_000, 500),
                (1_001, 1_200, 200),
                (50_000, 50_000 + WINDOW_SPAN, 2),
                (90_000, 90_000, 1),
            ]
        );
        assert_eq!(windows.iter().map(|w| w.2).sum::<usize>(), profiles.len());
    }

    #[test]
    fn keys_tell_rows_apart() {
        let a = pref_key(1, "social.comment", Channel::Email);
        assert_eq!(a, pref_key(1, "social.comment", Channel::Email));
        assert_ne!(a, pref_key(1, "social.comment", Channel::Push));
        assert_ne!(a, pref_key(2, "social.comment", Channel::Email));
        assert_ne!(a, pref_key(1, "social.reply", Channel::Email));
        assert!(a >= 0);
        assert_ne!(
            default_key("social.comment", Channel::Email),
            default_key("social.comment", Channel::Push)
        );
    }
}
