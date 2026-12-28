//! Private messages, from either of UNA's two modules, whichever a site has
//! (each is found by its tables; a site may have both or neither):
//!
//! - **Messenger** (`bx_messenger_*`): a talk (`bx_messenger_lots`) of type
//!   *private* is a conversation; its participants (a comma list, with the
//!   talk's author, who is always one) are its members; its jots are its
//!   messages. A talk of two, not a thread, is a direct conversation; any
//!   other is a group, its author the owner and its title the talk's. A
//!   thread (`parent_jot`) is a group of its own: UNA copies the talk's
//!   participants into it once, and the two lists part ways from then on.
//!   A talk of type *groups* or *events* (4 and 5) is the talk of the
//!   group or event whose page its `url` is (`i=<page>&id=<item>`): a group
//!   conversation tied to it, with no owner, whose members are the item's
//!   author and accepted fans (UNA's members of it), and who reads it is
//!   asked of the group or the event here as for any talk. One of a space or
//!   another page is counted (`context_talk`), as is one of a group or an
//!   event the importer didn't bring (`context_not_imported`), and one of a
//!   group or event that has a talk here already, made here or of another
//!   of UNA's lots (`context_talk_taken`), and one with more members than
//!   a talk may have here (`messages.max_talk_members`,
//!   `context_talk_too_large`); one brought before takes members only
//!   while it has room (`talk_full`). Talks of other types are seen by
//!   whoever a page lets in, which no list of members says, and are counted
//!   (`public_talk`, `broadcast`, `other_talk`), with their jots
//!   (`no_conversation`). A member's mute (`users_info.params`,
//!   `notification`) and star come with them.
//! - **Conversations** (`bx_convos_*`): a conversation is one with a
//!   member for each collaborator (`bx_convos_conv2folder`, any folder),
//!   direct when they are two. Its text is its first message, by its
//!   author, and its comments (`bx_convos_cmts`) the rest, in order. A
//!   draft (its author's alone, in *drafts*) isn't one. One a member has in
//!   *spam* or *trash* is hidden for them, as UNA's count of unread leaves
//!   them out; one they deleted from the trash has no row of theirs, and
//!   they aren't a member. A comment a moderator held back or hid isn't
//!   brought (`held_in_una`).
//!
//! # Exactly who UNA showed it to
//!
//! A conversation's members are UNA's list, less profiles that weren't
//! imported, read whole on every run. One who left or was removed in UNA
//! after a run brought them has `left_at` set on the next run of any kind,
//! which takes the conversation and its history from them, as leaving does
//! here; a member who left or was removed here stays out whatever UNA
//! says; one who comes back in UNA after the importer took them out comes
//! back. A direct conversation whose two UNA's list no longer is (someone
//! added, one of them gone) becomes a group, so that a direct message
//! between the two here starts one nobody else reads. A conversation or
//! message whose id UNA gave out again is told from the one before by its
//! date. Someone UNA never listed is never a member. Only members read a
//! conversation's messages (and staff with `messages.moderate`, as for any
//! conversation); its files are served with its messages and to their
//! uploader alone. Nothing is indexed for search: the messages module
//! keeps no index.
//!
//! # Quiet
//!
//! Rows are written as the module's own shapes, never through its
//! handlers: no `messages.sent` event (so no email, push or standing
//! notification), no realtime message. Member rows stamp their
//! transaction, so a member's change stream says a conversation changed,
//! as it would for any change, and the read markers are written with the
//! messages: a conversation reads as UNA showed it, read up to where the
//! member had read, at every point of a run.
//!
//! # Read state
//!
//! - Messenger: one with no `bx_messenger_unread_jots` row has read
//!   everything; one with a row hasn't read from its `first_jot_id` on.
//!   After a partial read UNA writes the jot just read there, so one more
//!   message may read as unread than UNA's count said.
//! - Conversations: `read_comments` is how many messages after the first
//!   were read (`-1` none). UNA counts only the shown comments; a comment
//!   held back that came before others makes the marker one early.
//!
//! A marker only moves forward, as una-rs's do, and only over imported
//! messages: one a member read here stays read. A messenger without
//! `bx_messenger_unread_jots` (no version in UNA's repository lacks it)
//! showed nothing unread: everything is read (`no_unread_state`).
//!
//! A conversation someone wrote in here (a message of a server's id, not
//! the import's) stops following UNA's list of members: whoever UNA adds
//! isn't let in, whoever it takes out keeps it (`written_in_una_rs`), and
//! a jot UNA gets later from someone who isn't a member here isn't brought
//! (`not_a_member_here`). Once who is in it here differs from UNA's
//! list, UNA's later messages, written for its list, aren't brought at
//! all (`diverged_in_una_rs`). Members read a conversation's whole history, so
//! following UNA would show what was written here to someone nobody here
//! let in, or take from someone what they wrote. That happens only while
//! both sites are in use; the runbook switches UNA off first.
//!
//! # Following UNA
//!
//! Every message is remembered in `import_ids` (`jot`, `convo_message`)
//! with the times of edit and deletion it was written with: a message is
//! the importer's while it still has them. Then a message UNA edited or
//! deleted (a jot in its trash, with its text kept there) is edited or
//! deleted here, its text gone and its files let go, as a deletion here
//! does; one edited or deleted here stays as its member left it. Runs read
//! the messages added since the last one; a full run reads them all, with
//! their edits and deletions, and removes the importer's messages UNA no
//! longer has. Every run removes the conversations it no longer has,
//! where nobody wrote in them here. Each member's mute, star and hidden
//! state, and a group's title, follow UNA while they are as the importer
//! wrote them, which the conversation's record keeps, with a digest of
//! UNA's read state: markers are moved again when it changes.
//!
//! # Not here
//!
//! Calls are counted (`Report::not_imported`); the messenger's reactions
//! and saved jots come after the messages (`message_reactions`,
//! `saved_messages`). A jot's mentions (UNA's editor writes each as `<a
//! class="bx-mention" data-id="<profile>" data-value="<name>">`) are its
//! message's (`message_mention`), as una-rs resolves its own: of the
//! conversation's current members, not its author, nobody either blocks;
//! one of someone else is counted (`author`, `not_a_member`, `blocked`,
//! `no_profile`), for the messages each run writes. They're written again
//! with each edit UNA made, and go with a deletion. Their links to UNA's
//! profile pages aren't brought: a mention is its words (`@Ada`), which
//! clients link to the profile here, as for one written here. A jot's GIF or repost has no place: a jot
//! that is nothing else is left out (`no_content`, `call` for a call). A
//! conversation's files are its first message's; pictures in comments
//! aren't brought.
//!
//! # Volume
//!
//! Messages are read a batch at a time, and each batch costs a fixed
//! number of statements on both sides, however many messages it holds: the
//! records, the messages as they are, the writes, the conversations' last
//! messages and members' copies of them, and the read markers. Their
//! records are never held in memory; conversations' ids are, as other
//! entities' are.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use sqlx::mysql::MySqlRow;
use una_core::Id;

use crate::attachments::{self, Kind as FileKind};
use crate::map::Entity;
use crate::php;
use crate::source::{clip, int, missing, text};
use crate::{BATCH, Import};

/// What mentions in messages are counted as.
const MENTION: &str = "message_mention";

/// Records gone through at once when looking for what UNA no longer has.
const SWEEP: i64 = 5_000;
/// A conversation's opening message's key, apart from its comments'.
const OPENING: i64 = 10_000_000_000;
const MICROS: i64 = 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Module {
    Messenger,
    Convos,
}

impl Module {
    fn conversation(self) -> Entity {
        match self {
            Self::Messenger => Entity::Talk,
            Self::Convos => Entity::Convo,
        }
    }

    fn message(self) -> Entity {
        match self {
            Self::Messenger => Entity::Jot,
            Self::Convos => Entity::ConvoMessage,
        }
    }

    fn files(self) -> (FileKind, &'static str) {
        match self {
            Self::Messenger => (FileKind::MessageFile, attachments::MESSENGER),
            Self::Convos => (FileKind::ConvoFile, attachments::CONVOS),
        }
    }

    /// A table the module has, to tell whether a site has it.
    fn probe(self) -> &'static str {
        match self {
            Self::Messenger => "SELECT 1 FROM bx_messenger_lots LIMIT 1",
            Self::Convos => "SELECT 1 FROM bx_convos_conversations LIMIT 1",
        }
    }
}

/// What a member of a conversation is as UNA has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    muted: bool,
    starred: bool,
    hidden: bool,
}

/// What the importer wrote of a member.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Member {
    #[serde(default)]
    muted: bool,
    #[serde(default)]
    starred: bool,
    #[serde(default)]
    hidden: bool,
    /// The importer took them out.
    #[serde(default)]
    left: bool,
}

/// What the importer remembers of a conversation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Record {
    #[serde(default)]
    title: Option<String>,
    /// By legacy profile id.
    #[serde(default)]
    members: BTreeMap<i64, Member>,
    /// A digest of UNA's read state when the read markers last followed
    /// it: they are moved again when it changes, or on a full run.
    #[serde(default)]
    read: Option<i64>,
    /// Someone wrote in it here: UNA's changes of who is in it stop
    /// applying, so that nobody UNA adds reads what was written here and
    /// nobody UNA takes out loses it.
    #[serde(default)]
    here: bool,
    /// Written in here, and who is in it here is no longer UNA's list:
    /// UNA's new messages, written for UNA's list, aren't brought.
    #[serde(default)]
    diverged: bool,
}

/// A conversation as UNA has it.
#[derive(Debug)]
struct Conv {
    legacy: i64,
    created: i64,
    title: Option<String>,
    /// The legacy profile that owns a group.
    owner: i64,
    /// Whether it may be direct: two members, no thread.
    direct: bool,
    members: Vec<(i64, State)>,
    /// The group or event whose talk it is.
    context: Option<Context>,
}

/// What a talk of UNA's of type *groups* or *events* is the talk of, here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Context {
    /// The group's profile.
    Group(Id),
    /// The event's item.
    Event(Id),
}

/// A talk of a group or an event, as UNA has it: who it's of, the profile
/// that made the group or the event, and its fans (UNA's members).
#[derive(Debug)]
struct ContextTalk {
    context: Context,
    owner: i64,
    members: Vec<i64>,
}

/// The module and item a lot of a group or an event stands for: its `url`
/// is the item's page, `i=<page>&id=<item>` (`BxMessengerModule::
/// actionUpdateGroups`). A page's module is read from UNA's pages, or is
/// its default one's.
fn lot_page(url: &str) -> Option<(String, i64)> {
    let mut page = None;
    let mut item = None;
    for part in url.trim_start_matches('?').split('&') {
        match part.split_once('=') {
            Some(("i", v)) => page = Some(v.to_owned()),
            Some(("id", v)) => item = v.parse::<i64>().ok(),
            _ => {}
        }
    }
    Some((page?, item.filter(|i| *i > 0)?))
}

/// The module of each page of UNA's default ones a lot of a group or an
/// event may be on, when the site's pages don't say.
fn default_page_module(page: &str) -> Option<&'static str> {
    match page {
        "view-group-profile" => Some("bx_groups"),
        "view-event-profile" => Some("bx_events"),
        "view-space-profile" => Some("bx_spaces"),
        _ => None,
    }
}

/// Binds `ids` to a statement of placeholders.
async fn rows_in(import: &Import<'_>, sql: &str, ids: &[i64]) -> anyhow::Result<Vec<MySqlRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = sql.replace("{}", &vec!["?"; ids.len()].join(", "));
    // Only placeholders are interpolated; the ids are bound.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in ids {
        query = query.bind(id);
    }
    match query.fetch_all(&import.source).await {
        Ok(rows) => Ok(rows),
        Err(e) if missing(&e) => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// The talks of groups and events of a batch of lots: of a group or an
/// event the importer brought, or why not (`context_talk` for one of
/// another kind of page, as a space's; `context_not_imported`).
async fn context_talks(
    import: &Import<'_>,
    rows: &[MySqlRow],
) -> anyhow::Result<HashMap<i64, Result<ContextTalk, &'static str>>> {
    let pages: Vec<(i64, Option<(String, i64)>)> = rows
        .iter()
        .filter(|r| matches!(int(r, "type"), 4 | 5))
        .map(|r| (int(r, "id"), lot_page(&text(r, "url"))))
        .collect();
    let mut out = HashMap::new();
    if pages.is_empty() {
        return Ok(out);
    }
    let modules = page_modules(import, &pages).await?;
    let found = context_items(import, &pages, &modules).await?;
    let mut events = Vec::new();
    for (lot, page) in pages {
        let talk = match page {
            None => Err("context_talk"),
            Some((page, item)) => talk_of(import, &found, &modules, &page, item),
        };
        if let Ok(ContextTalk {
            context: Context::Event(event),
            ..
        }) = &talk
        {
            events.push(event.get());
        }
        out.insert(lot, talk);
    }
    // An event deleted here takes its talk with it, and gets none.
    let gone = crate::content::gone(import, &events).await?;
    for talk in out.values_mut() {
        if matches!(talk, Ok(t) if matches!(t.context, Context::Event(e) if gone.contains(&e))) {
            *talk = Err("deleted_in_una_rs");
        }
    }
    Ok(out)
}

/// The modules of the lots' pages, as UNA's pages name them.
async fn page_modules(
    import: &Import<'_>,
    pages: &[(i64, Option<(String, i64)>)],
) -> anyhow::Result<HashMap<String, String>> {
    let mut uris: Vec<String> = pages
        .iter()
        .filter_map(|(_, p)| p.as_ref().map(|p| p.0.clone()))
        .collect();
    uris.sort();
    uris.dedup();
    let mut modules: HashMap<String, String> = HashMap::new();
    if !uris.is_empty() {
        let sql = format!(
            "SELECT uri, module FROM sys_objects_page WHERE uri IN ({})",
            vec!["?"; uris.len()].join(", ")
        );
        // Only placeholders are interpolated; the uris are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for uri in &uris {
            query = query.bind(uri);
        }
        match query.fetch_all(&import.source).await {
            Ok(found) => {
                for r in &found {
                    modules.insert(text(r, "uri"), text(r, "module"));
                }
            }
            Err(e) if missing(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(modules)
}

/// The module of a page: as UNA's pages name it, or UNA's default.
fn module_of(modules: &HashMap<String, String>, page: &str) -> Option<String> {
    modules
        .get(page)
        .cloned()
        .or_else(|| default_page_module(page).map(str::to_owned))
}

/// A group's or an event's profile in UNA, its author and its fans.
type ContextItem = (i64, i64, Vec<i64>);

/// Each item's profile in UNA (groups and events act as profiles), its
/// author, and its accepted fans: a row each way, the member's being the
/// one whose `content` is the item's profile.
async fn context_items(
    import: &Import<'_>,
    pages: &[(i64, Option<(String, i64)>)],
    modules: &HashMap<String, String>,
) -> anyhow::Result<HashMap<(&'static str, i64), ContextItem>> {
    let items = |module: &str| -> Vec<i64> {
        pages
            .iter()
            .filter_map(|(_, p)| p.as_ref())
            .filter(|(page, _)| module_of(modules, page).as_deref() == Some(module))
            .map(|(_, item)| *item)
            .collect()
    };
    let mut found: HashMap<(&'static str, i64), ContextItem> = HashMap::new();
    for (module, data, fans) in [
        ("bx_groups", "bx_groups_data", "bx_groups_fans"),
        ("bx_events", "bx_events_data", "bx_events_fans"),
    ] {
        let wanted = items(module);
        let profiles = rows_in(
            import,
            &format!(
                "SELECT p.id AS profile, d.id AS item, d.author FROM sys_profiles p
                 JOIN {data} d ON d.id = p.content_id WHERE p.type = '{module}' AND d.id IN ({{}})"
            ),
            &wanted,
        )
        .await?;
        let mut by_profile: HashMap<i64, i64> = HashMap::new();
        for r in &profiles {
            by_profile.insert(int(r, "profile"), int(r, "item"));
            found.insert(
                (module, int(r, "item")),
                (int(r, "profile"), int(r, "author"), Vec::new()),
            );
        }
        let ids: Vec<i64> = by_profile.keys().copied().collect();
        for r in rows_in(
            import,
            &format!(
                "SELECT initiator, content FROM {fans} WHERE mutual <> 0 AND content IN ({{}})"
            ),
            &ids,
        )
        .await?
        {
            if let Some(item) = by_profile.get(&int(&r, "content"))
                && let Some(entry) = found.get_mut(&(module, *item))
            {
                entry.2.push(int(&r, "initiator"));
            }
        }
    }
    Ok(found)
}

/// The talk of the group or event whose page a lot stands for.
fn talk_of(
    import: &Import<'_>,
    found: &HashMap<(&'static str, i64), ContextItem>,
    modules: &HashMap<String, String>,
    page: &str,
    item: i64,
) -> Result<ContextTalk, &'static str> {
    match module_of(modules, page).as_deref() {
        Some("bx_groups") => match found.get(&("bx_groups", item)) {
            // One deleted here, whether its row is gone yet or not.
            Some((profile, ..)) if import.deleted_groups.contains(profile) => {
                Err("deleted_in_una_rs")
            }
            Some((profile, author, fans)) => import
                .id(Entity::Profile, *profile)
                .map(|group| ContextTalk {
                    context: Context::Group(group),
                    owner: *author,
                    members: fans.clone(),
                })
                .ok_or("context_not_imported"),
            None => Err("context_not_imported"),
        },
        Some("bx_events") => match found.get(&("bx_events", item)) {
            Some((_, author, fans)) => import
                .id(Entity::Event, item)
                .map(|event| ContextTalk {
                    context: Context::Event(event),
                    owner: *author,
                    members: fans.clone(),
                })
                .ok_or("context_not_imported"),
            None => Err("context_not_imported"),
        },
        // A space's, or a page's: nothing here is its context.
        _ => Err("context_talk"),
    }
}

/// Private messages of UNA's messenger, when the site has it.
pub(crate) async fn talks(import: &mut Import<'_>) -> anyhow::Result<()> {
    run(import, Module::Messenger).await
}

/// UNA's conversations, when the site has the module.
pub(crate) async fn convos(import: &mut Import<'_>) -> anyhow::Result<()> {
    run(import, Module::Convos).await
}

async fn run(import: &mut Import<'_>, module: Module) -> anyhow::Result<()> {
    match sqlx::query(module.probe())
        .fetch_optional(&import.source)
        .await
    {
        Ok(_) => {}
        Err(e) if missing(&e) => return Ok(()),
        Err(e) => return Err(e.into()),
    }
    let seen = conversations(import, module).await?;
    match module {
        Module::Messenger => {
            jots(import).await?;
            // The mentions the importer's messages have here now.
            let held = sqlx::query_scalar!(
                r#"SELECT count(*) AS "n!" FROM message_mentions mm
                   JOIN import_ids i ON i.id = mm.message_id AND i.entity = $1"#,
                Entity::Jot.name(),
            )
            .fetch_one(import.state.db().rw())
            .await?;
            if held > 0 || import.report.entities.contains_key(MENTION) {
                import.report.counts(MENTION).imported_total = held;
            }
        }
        Module::Convos => {
            openings(import).await?;
            replies(import).await?;
        }
    }
    if import.full {
        sweep_messages(import, module).await?;
    }
    // Every conversation UNA has is read on every run, so one it no longer
    // has (deleted, or no longer one to bring) is known on every run.
    sweep_conversations(import, module, &seen).await?;
    read_pass(import, module).await
}

// ---------------------------------------------------------------------
// Conversations

/// Talks of a batch as conversations, or why each isn't one.
async fn lots(
    import: &Import<'_>,
    rows: &[MySqlRow],
) -> anyhow::Result<Vec<(i64, Result<Conv, &'static str>)>> {
    let ids: Vec<i64> = rows.iter().map(|r| int(r, "id")).collect();
    let states = lot_states(import, &ids).await?;
    let mut contexts = context_talks(import, rows).await?;
    Ok(rows
        .iter()
        .map(|r| {
            let legacy = int(r, "id");
            let conv = match int(r, "type") {
                4 | 5 => match contexts.remove(&legacy) {
                    Some(Ok(talk)) => Ok(context_conv(r, &states, talk)),
                    Some(Err(reason)) => Err(reason),
                    None => Err("context_talk"),
                },
                2 => Ok(private_conv(r, &states)),
                1 => Err("public_talk"),
                6 => Err("broadcast"),
                _ => Err("other_talk"),
            };
            (legacy, conv)
        })
        .collect())
}

/// What each member of the lots is in them.
async fn lot_states(
    import: &Import<'_>,
    ids: &[i64],
) -> anyhow::Result<HashMap<(i64, i64), State>> {
    let mut states: HashMap<(i64, i64), State> = HashMap::new();
    if !ids.is_empty() {
        let sql = format!(
            // Whole rows: an older UNA may lack `star`.
            "SELECT * FROM bx_messenger_users_info WHERE lot_id IN ({})",
            vec!["?"; ids.len()].join(", ")
        );
        // Only placeholders are interpolated; the ids are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in ids {
            query = query.bind(id);
        }
        match query.fetch_all(&import.source).await {
            Ok(found) => {
                for r in &found {
                    // `notification` 1 is a talk muted: UNA's toggle.
                    let muted = php::unserialize(text(r, "params").as_bytes())
                        .ok()
                        .and_then(|p| p.get("notification").and_then(php::Value::as_i64))
                        == Some(1);
                    let state = State {
                        muted,
                        starred: int(r, "star") != 0,
                        hidden: false,
                    };
                    states.insert((int(r, "lot_id"), int(r, "user_id")), state);
                }
            }
            Err(e) if missing(&e) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(states)
}

/// A talk of a group or an event: its fans and its owner are its members.
fn context_conv(r: &MySqlRow, states: &HashMap<(i64, i64), State>, talk: ContextTalk) -> Conv {
    let legacy = int(r, "id");
    let mut members = talk.members;
    if talk.owner > 0 {
        members.push(talk.owner);
    }
    members.retain(|m| *m > 0);
    members.sort_unstable();
    members.dedup();
    let title = text(r, "title");
    let title = title.trim();
    let title = (!title.is_empty() && !title.starts_with('_')).then(|| clip(title, 100));
    Conv {
        legacy,
        created: int(r, "created"),
        title,
        owner: talk.owner,
        direct: false,
        members: members
            .into_iter()
            .map(|m| (m, states.get(&(legacy, m)).copied().unwrap_or_default()))
            .collect(),
        context: Some(talk.context),
    }
}

/// A private talk: its participants and its author are its members.
fn private_conv(r: &MySqlRow, states: &HashMap<(i64, i64), State>) -> Conv {
    let legacy = int(r, "id");
    let author = int(r, "author");
    let mut members: Vec<i64> = text(r, "participants")
        .split(',')
        .filter_map(|p| p.trim().parse::<i64>().ok())
        .filter(|p| *p > 0)
        .collect();
    // The author is always one, listed or not.
    if author > 0 {
        members.push(author);
    }
    members.sort_unstable();
    members.dedup();
    let thread = int(r, "parent_jot") != 0;
    let class = text(r, "class");
    let title = text(r, "title");
    let title = title.trim();
    // A title of UNA's own is a language key.
    let title = (!title.is_empty() && !title.starts_with('_')).then(|| clip(title, 100));
    Conv {
        legacy,
        created: int(r, "created"),
        title,
        owner: author,
        direct: !thread && (class.is_empty() || class == "custom") && members.len() == 2,
        members: members
            .into_iter()
            .map(|m| (m, states.get(&(legacy, m)).copied().unwrap_or_default()))
            .collect(),
        context: None,
    }
}

/// Conversations of a batch, from their collaborators.
async fn collaborations(
    import: &Import<'_>,
    rows: &[MySqlRow],
) -> anyhow::Result<Vec<(i64, Result<Conv, &'static str>)>> {
    let ids: Vec<i64> = rows.iter().map(|r| int(r, "id")).collect();
    // Each collaborator's folders.
    let mut folders: HashMap<i64, BTreeMap<i64, Vec<i64>>> = HashMap::new();
    if !ids.is_empty() {
        let sql = format!(
            "SELECT conv_id, collaborator, folder_id FROM bx_convos_conv2folder WHERE conv_id IN ({})",
            vec!["?"; ids.len()].join(", ")
        );
        // Only placeholders are interpolated; the ids are bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for id in &ids {
            query = query.bind(id);
        }
        for r in query.fetch_all(&import.source).await? {
            folders
                .entry(int(&r, "conv_id"))
                .or_default()
                .entry(int(&r, "collaborator"))
                .or_default()
                .push(int(&r, "folder_id"));
        }
    }
    Ok(rows
        .iter()
        .map(|r| {
            let legacy = int(r, "id");
            let author = int(r, "author");
            let conv = match folders.get(&legacy) {
                None => Err("no_members"),
                // Unsent: its author's row is in *drafts*. Editing a draft
                // gives its recipients rows in the author's folder too
                // (`BxCnvFormEntry::update`), which they never see; sending
                // it moves the author's row to the inbox.
                Some(who) if who.get(&author).is_some_and(|f| f.contains(&2)) => Err("draft"),
                Some(who) => Ok(Conv {
                    legacy,
                    created: int(r, "added"),
                    title: None,
                    owner: author,
                    direct: who.len() == 2,
                    members: who
                        .iter()
                        .filter(|(p, _)| **p > 0)
                        .map(|(p, f)| {
                            // In spam or trash, and nowhere else.
                            let hidden = f.iter().all(|f| *f == 3 || *f == 4);
                            let state = State {
                                hidden,
                                ..State::default()
                            };
                            (*p, state)
                        })
                        .collect(),
                    context: None,
                }),
            };
            (legacy, conv)
        })
        .collect())
}

/// A member row as una-rs holds it.
#[derive(Debug, Clone, Copy)]
struct HeldMember {
    state: Member,
}

/// Reads every conversation of the module, a batch at a time, and makes
/// una-rs's what UNA has, as far as the importer wrote it. Returns the
/// legacy ids UNA has.
async fn conversations(import: &mut Import<'_>, module: Module) -> anyhow::Result<HashSet<i64>> {
    let entity = module.conversation();
    let name = entity.name();
    let sql = match module {
        Module::Messenger => "SELECT * FROM bx_messenger_lots WHERE id > ? ORDER BY id LIMIT ?",
        Module::Convos => {
            "SELECT id, author, added FROM bx_convos_conversations WHERE id > ? ORDER BY id LIMIT ?"
        }
    };
    let mut seen = HashSet::new();
    let mut after = 0_i64;
    loop {
        let rows = sqlx::query(sql)
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        after = last;
        let convs = match module {
            Module::Messenger => lots(import, &rows).await?,
            Module::Convos => collaborations(import, &rows).await?,
        };
        let mut wanted = Vec::new();
        for (legacy, conv) in convs {
            import.report.counts(name).read += 1;
            match conv {
                // One that is no conversation now (a draft again, a talk of
                // another type) is gone, as one UNA deleted.
                Ok(conv) => {
                    seen.insert(legacy);
                    wanted.push(conv);
                }
                Err(reason) => import.report.skip(name, reason),
            }
        }
        batch(import, module, wanted).await?;
    }
    Ok(seen)
}

/// A batch of conversations: theirs and their members' rows, and what the
/// importer remembers of them, in one transaction.
async fn batch(import: &mut Import<'_>, module: Module, convs: Vec<Conv>) -> anyhow::Result<()> {
    if convs.is_empty() {
        return Ok(());
    }
    let entity = module.conversation();
    let name = entity.name();
    let max_talk = import
        .state
        .settings()
        .get::<una_messages::MessagesSettings>()
        .max_talk_members as usize;
    let records = read_records(import, module, &convs).await?;
    let known = read_known(import, entity, max_talk, records, &convs).await?;
    let mut claimed = read_claimed(import, &convs).await?;
    let mut changes = Changes::default();
    for conv in &convs {
        plan_conv(import, &known, &mut claimed, conv, &mut changes);
    }
    let mut tx = import.state.db().rw().begin().await?;
    write_changes(&mut tx, name, &changes).await?;
    tx.commit().await?;
    for outcome in changes.counted {
        match outcome {
            Ok(note) => {
                import.report.counts(name).imported += 1;
                if let Some(note) = note {
                    import.report.note(name, note);
                }
            }
            Err(reason) => import.report.skip(name, reason),
        }
    }
    Ok(())
}

/// What the importer remembers of a batch's conversations. A record of
/// another id is of another conversation: UNA gave its id to this one
/// after it was deleted (an older MySQL does after a restart). That one is
/// gone in UNA, and dropped.
async fn read_records(
    import: &mut Import<'_>,
    module: Module,
    convs: &[Conv],
) -> anyhow::Result<HashMap<i64, Record>> {
    let entity = module.conversation();
    let name = entity.name();
    let legacy: Vec<i64> = convs.iter().map(|c| c.legacy).collect();
    let computed: HashMap<i64, Id> = convs
        .iter()
        .map(|c| (c.legacy, entity.id(c.legacy, c.created)))
        .collect();
    let mut records: HashMap<i64, Record> = HashMap::new();
    let mut replaced: Vec<(i64, Id)> = Vec::new();
    for r in sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        name,
        &legacy,
    )
    .fetch_all(import.state.db().rw())
    .await?
    {
        let id = Id::from_raw(r.id);
        if computed.get(&r.legacy_id) != Some(&id) {
            replaced.push((r.legacy_id, id));
            continue;
        }
        let record = r
            .written
            .and_then(|w| serde_json::from_value(w).ok())
            .unwrap_or_default();
        records.insert(r.legacy_id, record);
    }
    if !replaced.is_empty() {
        drop_conversations(import, module, &replaced).await?;
    }
    Ok(records)
}

/// What una-rs has of a batch's conversations.
struct Known {
    entity: Entity,
    max_talk: usize,
    records: HashMap<i64, Record>,
    /// Kind, title and last message by id.
    existing: HashMap<Id, (String, Option<String>, Option<Id>)>,
    /// Their members' rows.
    held: HashMap<Id, HashMap<Id, HeldMember>>,
}

async fn read_known(
    import: &Import<'_>,
    entity: Entity,
    max_talk: usize,
    records: HashMap<i64, Record>,
    convs: &[Conv],
) -> anyhow::Result<Known> {
    let pool = import.state.db().rw();
    let ids: Vec<i64> = convs
        .iter()
        .map(|c| entity.id(c.legacy, c.created).get())
        .collect();
    let existing: HashMap<Id, (String, Option<String>, Option<Id>)> = sqlx::query!(
        r#"SELECT id AS "id: Id", kind::text AS "kind!", title, last_message_id AS "last: Id"
           FROM conversations WHERE id = ANY($1)"#,
        &ids,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| (r.id, (r.kind, r.title, r.last)))
    .collect();
    let mut held: HashMap<Id, HashMap<Id, HeldMember>> = HashMap::new();
    for r in sqlx::query!(
        r#"SELECT conversation_id AS "c: Id", profile_id AS "p: Id", muted, starred, hidden_at IS NOT NULL AS "hidden!", left_at IS NOT NULL AS "left!"
           FROM conversation_members WHERE conversation_id = ANY($1)"#,
        &ids,
    )
    .fetch_all(pool)
    .await?
    {
        let state = Member {
            muted: r.muted,
            starred: r.starred,
            hidden: r.hidden,
            left: r.left,
        };
        held.entry(r.c).or_default().insert(r.p, HeldMember { state });
    }
    Ok(Known {
        entity,
        max_talk,
        records,
        existing,
        held,
    })
}

/// The conversations una-rs has that a batch's may not take: direct ones
/// of their pairs, and talks of their groups and events. The batch claims
/// more as it goes.
struct Claimed {
    taken: HashMap<(i64, i64), Id>,
    talks_of: HashMap<Context, Id>,
}

async fn read_claimed(import: &Import<'_>, convs: &[Conv]) -> anyhow::Result<Claimed> {
    let pool = import.state.db().rw();
    // Direct conversations of the batch's pairs that una-rs has already,
    // made here or brought from another of UNA's.
    let pairs: Vec<(i64, i64)> = convs
        .iter()
        .filter(|c| c.direct)
        .filter_map(|c| {
            let mut ids = c
                .members
                .iter()
                .filter_map(|(m, _)| import.id(Entity::Profile, *m));
            let (a, b) = (ids.next()?, ids.next()?);
            Some((a.get().min(b.get()), a.get().max(b.get())))
        })
        .collect();
    let (low, high): (Vec<i64>, Vec<i64>) = pairs.iter().copied().unzip();
    let taken: HashMap<(i64, i64), Id> = sqlx::query!(
        r#"SELECT c.id AS "id: Id", c.direct_low AS "low!", c.direct_high AS "high!"
           FROM conversations c JOIN UNNEST($1::bigint[], $2::bigint[]) AS u (low, high)
             ON c.direct_low = u.low AND c.direct_high = u.high
           WHERE c.kind = 'direct'"#,
        &low,
        &high,
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|r| ((r.low, r.high), r.id))
    .collect();

    // The talks of groups and events una-rs has already: one each, so one
    // made here (`openGroupConversation`), or another of UNA's lots of the
    // same group or event, keeps it.
    let groups: Vec<i64> = convs
        .iter()
        .filter_map(|c| match c.context {
            Some(Context::Group(g)) => Some(g.get()),
            _ => None,
        })
        .collect();
    let events: Vec<i64> = convs
        .iter()
        .filter_map(|c| match c.context {
            Some(Context::Event(e)) => Some(e.get()),
            _ => None,
        })
        .collect();
    let mut talks_of: HashMap<Context, Id> = HashMap::new();
    if !groups.is_empty() || !events.is_empty() {
        for r in sqlx::query!(
            r#"SELECT id AS "id: Id", group_id AS "group_id: Id", event_id AS "event_id: Id"
               FROM conversations WHERE group_id = ANY($1) OR event_id = ANY($2)"#,
            &groups,
            &events,
        )
        .fetch_all(pool)
        .await?
        {
            match (r.group_id, r.event_id) {
                (Some(g), _) => talks_of.insert(Context::Group(g), r.id),
                (None, Some(e)) => talks_of.insert(Context::Event(e), r.id),
                (None, None) => None,
            };
        }
    }
    Ok(Claimed { taken, talks_of })
}

/// New conversations, a column each.
#[derive(Default)]
struct NewConvs {
    ids: Vec<i64>,
    groups: Vec<Option<i64>>,
    events: Vec<Option<i64>>,
    kinds: Vec<String>,
    titles: Vec<Option<String>>,
    owners: Vec<Option<i64>>,
    low: Vec<Option<i64>>,
    high: Vec<Option<i64>>,
    at: Vec<i64>,
}

/// What a batch writes, planned conversation by conversation.
#[derive(Default)]
struct Changes {
    new: NewConvs,
    /// Renamed groups.
    renamed: Vec<(i64, Option<String>, Option<String>)>,
    /// Members to add: conversation, profile, owner, state, joined.
    joining: Vec<(Id, Id, bool, State, i64)>,
    /// Members to change: conversation, profile, as they become, as read.
    changing: Vec<(Id, Id, Member, Member)>,
    remember: Vec<(i64, Id, Record)>,
    /// Direct conversations that become groups, with their owners.
    regrouped: Vec<(i64, i64)>,
    counted: Vec<Result<Option<&'static str>, &'static str>>,
}

/// One conversation as the batch plans it.
struct Plan<'c> {
    name: &'static str,
    id: Id,
    conv: &'c Conv,
    record: Option<&'c Record>,
    exists: Option<&'c (String, Option<String>, Option<Id>)>,
    rows: Option<&'c HashMap<Id, HeldMember>>,
    direct: bool,
    owner: Option<Id>,
    /// A talk of a group or an event has no owner: the group's roles or
    /// the event's organizer stand for one.
    owns: bool,
    /// Written in here.
    frozen: bool,
}

/// A conversation's member here: profile, UNA's profile id and state.
type Joined = (Id, i64, State);

fn plan_conv(
    import: &mut Import<'_>,
    known: &Known,
    claimed: &mut Claimed,
    conv: &Conv,
    changes: &mut Changes,
) {
    let id = known.entity.id(conv.legacy, conv.created);
    let record = known.records.get(&conv.legacy);
    let exists = known.existing.get(&id);
    let Some((members, mut room)) = admit(import, known, claimed, conv, changes) else {
        return;
    };
    let (direct, mut note) = direct_of(claimed, &mut changes.new, conv, id, exists, &members);
    let owner = members
        .iter()
        .find(|m| m.1 == conv.owner)
        .or(members.first())
        .map(|m| m.0);
    let title = if direct { None } else { conv.title.clone() };
    let mut now = Record {
        title: record.map_or(title.clone(), |r| r.title.clone()),
        members: BTreeMap::new(),
        read: record.and_then(|r| r.read),
        // A message no run imported is one written here: its id is a
        // server's, not one of the import's nodes. Remembered, as later
        // imports may come after it.
        here: record.is_some_and(|r| r.here)
            || exists.is_some_and(|e| {
                e.2.is_some_and(|last| last.node() < una_core::id::IMPORT_NODES)
            }),
        diverged: record.is_some_and(|r| r.diverged),
    };
    let plan = Plan {
        name: known.entity.name(),
        id,
        conv,
        record,
        exists,
        rows: known.held.get(&id),
        direct,
        owner,
        owns: conv.context.is_none(),
        frozen: now.here,
    };
    plan_row(changes, &plan, &mut now);
    let (una, mut regathered) = plan_members(import, &plan, &members, &mut room, changes, &mut now);
    plan_departed(import, &plan, &una, changes, &mut now);
    if plan_regroup(&plan, &una, changes, &mut now) {
        note = Some("direct_became_group");
        regathered = true;
    }
    // Someone new reads it: their marker follows UNA on this run.
    if regathered {
        now.read = None;
    }
    if record != Some(&now) {
        changes.remember.push((conv.legacy, id, now));
    }
    import.known(known.entity, conv.legacy, id);
    changes.counted.push(Ok(note));
}

/// The conversation's members here, and the room its talk has; `None`
/// when it isn't brought.
fn admit(
    import: &mut Import<'_>,
    known: &Known,
    claimed: &mut Claimed,
    conv: &Conv,
    changes: &mut Changes,
) -> Option<(Vec<Joined>, Option<usize>)> {
    let name = known.entity.name();
    let id = known.entity.id(conv.legacy, conv.created);
    let record = known.records.get(&conv.legacy);
    let exists = known.existing.get(&id);
    if record.is_some() && exists.is_none() {
        changes.counted.push(Err("deleted_in_una_rs"));
        return None;
    }
    let members: Vec<Joined> = conv
        .members
        .iter()
        .filter_map(|(m, s)| Some((import.id(Entity::Profile, *m)?, *m, *s)))
        .collect();
    for _ in members.len()..conv.members.len() {
        import.report.note(name, "member_not_imported");
    }
    if members.is_empty() && exists.is_none() {
        changes.counted.push(Err("no_members"));
        return None;
    }
    // A talk has at most `max_talk_members` members here, as each
    // message writes every member's row: a group or event with more
    // has none, as `openGroupConversation` answers, and one brought
    // before takes members only while there's room.
    let mut room = None;
    if conv.context.is_some() {
        let current = known
            .held
            .get(&id)
            .map_or(0, |rows| rows.values().filter(|r| !r.state.left).count());
        if exists.is_none() && members.len() > known.max_talk {
            changes.counted.push(Err("context_talk_too_large"));
            return None;
        }
        room = Some(known.max_talk.saturating_sub(current));
    }
    if let Some(context) = conv.context {
        match claimed.talks_of.get(&context) {
            Some(talk) if *talk != id => {
                changes.counted.push(Err("context_talk_taken"));
                return None;
            }
            Some(_) => {}
            None => {
                claimed.talks_of.insert(context, id);
            }
        }
    }
    Some((members, room))
}

/// Whether the conversation is direct here, and what to note of it.
fn direct_of(
    claimed: &mut Claimed,
    new: &mut NewConvs,
    conv: &Conv,
    id: Id,
    exists: Option<&(String, Option<String>, Option<Id>)>,
    members: &[Joined],
) -> (bool, Option<&'static str>) {
    let mut note = None;
    let direct = match exists {
        Some((kind, _, _)) => kind == "direct",
        None if conv.direct && members.len() == 2 => {
            let (a, b) = (members[0].0.get(), members[1].0.get());
            let pair = (a.min(b), a.max(b));
            match claimed.taken.entry(pair) {
                std::collections::hash_map::Entry::Occupied(_) => {
                    note = Some("direct_taken_made_group");
                    false
                }
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(id);
                    new.low.push(Some(pair.0));
                    new.high.push(Some(pair.1));
                    true
                }
            }
        }
        None => {
            if conv.direct {
                note = Some("direct_made_group");
            }
            false
        }
    };
    (direct, note)
}

/// A new conversation's row, or a group's title, which follows UNA while
/// it is the one written.
fn plan_row(changes: &mut Changes, plan: &Plan<'_>, now: &mut Record) {
    let Plan {
        id,
        conv,
        record,
        direct,
        owner,
        ..
    } = *plan;
    let title = if direct { None } else { conv.title.clone() };
    match plan.exists {
        None => {
            let new = &mut changes.new;
            new.ids.push(id.get());
            new.groups.push(match conv.context {
                Some(Context::Group(g)) => Some(g.get()),
                _ => None,
            });
            new.events.push(match conv.context {
                Some(Context::Event(e)) => Some(e.get()),
                _ => None,
            });
            new.kinds
                .push(if direct { "direct" } else { "group" }.to_owned());
            new.titles.push(title.clone());
            new.owners.push(owner.map(Id::get));
            if !direct {
                new.low.push(None);
                new.high.push(None);
            }
            new.at.push(conv.created);
            now.title = title.clone();
        }
        Some((_, current, _)) if !direct => {
            if record.is_some_and(|r| r.title == *current) && *current != title {
                changes
                    .renamed
                    .push((id.get(), title.clone(), current.clone()));
                now.title = title.clone();
            }
        }
        Some(_) => {}
    }
}

/// UNA's members: added, or their rows followed. Answers who they are
/// here, and whether someone comes into it.
fn plan_members(
    import: &mut Import<'_>,
    plan: &Plan<'_>,
    members: &[Joined],
    room: &mut Option<usize>,
    changes: &mut Changes,
    now: &mut Record,
) -> (HashSet<Id>, bool) {
    let Plan {
        name,
        id,
        conv,
        record,
        exists,
        rows,
        direct,
        owner,
        owns,
        frozen,
    } = *plan;
    let mut regathered = false;
    let mut una: HashSet<Id> = HashSet::new();
    for (profile, legacy, state) in members {
        una.insert(*profile);
        let remembered = record.and_then(|r| r.members.get(legacy)).copied();
        match rows.and_then(|rows| rows.get(profile)) {
            // Its row is gone here, with the profile.
            None if remembered.is_some() && exists.is_some() => {
                now.members.insert(*legacy, remembered.unwrap_or_default());
            }
            // Someone UNA added to a conversation written in here.
            None if frozen => {
                import.report.note(name, "written_in_una_rs");
            }
            None => {
                if let Some(room) = room.as_mut() {
                    if *room == 0 {
                        import.report.note(name, "talk_full");
                        continue;
                    }
                    *room -= 1;
                }
                let is_owner = owns && !direct && Some(*profile) == owner;
                changes
                    .joining
                    .push((id, *profile, is_owner, *state, conv.created));
                regathered = exists.is_some();
                now.members.insert(
                    *legacy,
                    Member {
                        muted: state.muted,
                        starred: state.starred,
                        hidden: state.hidden,
                        left: false,
                    },
                );
            }
            // Not the importer's: there as una-rs has it, which it
            // follows from here, unless they left.
            Some(row) if remembered.is_none() => {
                if !row.state.left {
                    now.members.insert(*legacy, row.state);
                }
            }
            Some(row) => {
                let was = row.state;
                let rec = remembered.unwrap_or_default();
                let mut target = followed(was, rec, *state, frozen);
                // Nor into a full talk, until a later run finds room.
                if was.left
                    && !target.left
                    && let Some(room) = room.as_mut()
                {
                    if *room == 0 {
                        import.report.note(name, "talk_full");
                        target.left = true;
                    } else {
                        *room -= 1;
                    }
                }
                if frozen && was.left && rec.left {
                    import.report.note(name, "written_in_una_rs");
                }
                if was.left && !target.left {
                    regathered = true;
                }
                now.members.insert(*legacy, kept(was, rec, *state, target));
                if was.left && !rec.left {
                    import.report.note(name, "left_in_una_rs");
                }
                if target != was {
                    changes.changing.push((id, *profile, target, was));
                }
            }
        }
    }
    (una, regathered)
}

/// What a member's row becomes: each of its flags follows UNA while it is
/// what the importer wrote.
fn followed(was: Member, rec: Member, state: State, frozen: bool) -> Member {
    let follow = |held: bool, wrote: bool, una: bool| if held == wrote { una } else { held };
    Member {
        muted: follow(was.muted, rec.muted, state.muted),
        starred: follow(was.starred, rec.starred, state.starred),
        hidden: follow(was.hidden, rec.hidden, state.hidden),
        // Back in UNA after the importer took them out;
        // one who left here stays out, and nobody comes
        // back into one written in here.
        left: was.left && (!rec.left || frozen),
    }
}

/// What the importer remembers of a member's row it follows.
fn kept(was: Member, rec: Member, state: State, target: Member) -> Member {
    let keep = |held: bool, wrote: bool, una: bool| {
        if held == wrote { una } else { wrote }
    };
    Member {
        muted: keep(was.muted, rec.muted, state.muted),
        starred: keep(was.starred, rec.starred, state.starred),
        hidden: keep(was.hidden, rec.hidden, state.hidden),
        left: rec.left && target.left,
    }
}

/// Members UNA no longer lists: out, where the importer put them in.
fn plan_departed(
    import: &mut Import<'_>,
    plan: &Plan<'_>,
    una: &HashSet<Id>,
    changes: &mut Changes,
    now: &mut Record,
) {
    let Plan {
        name,
        id,
        record,
        rows,
        frozen,
        ..
    } = *plan;
    let (Some(rows), Some(record)) = (rows, record) else {
        return;
    };
    for (legacy, rec) in &record.members {
        let Some(profile) = import.id(Entity::Profile, *legacy) else {
            continue;
        };
        if una.contains(&profile) {
            continue;
        }
        let Some(row) = rows.get(&profile) else {
            continue;
        };
        if row.state.left {
            if rec.left {
                now.members.insert(*legacy, *rec);
            }
            continue;
        }
        // One written in here keeps them, and what they wrote.
        if frozen {
            import.report.note(name, "written_in_una_rs");
            now.members.insert(*legacy, *rec);
            continue;
        }
        let target = Member {
            left: true,
            ..row.state
        };
        changes.changing.push((id, profile, target, row.state));
        now.members.insert(*legacy, Member { left: true, ..*rec });
    }
}

/// Whether the conversation diverged from UNA's list, and whether a direct
/// one becomes a group; answers the latter.
fn plan_regroup(
    plan: &Plan<'_>,
    una: &HashSet<Id>,
    changes: &mut Changes,
    now: &mut Record,
) -> bool {
    let Plan {
        id,
        rows,
        direct,
        exists,
        owner,
        frozen,
        ..
    } = *plan;
    // Written in here, with members who are no longer UNA's list (some
    // UNA added or took out, or one who left here): UNA's later
    // messages were for its list, and stay out.
    if frozen && !now.diverged {
        let here: HashSet<Id> = rows
            .into_iter()
            .flatten()
            .filter(|(_, row)| !row.state.left)
            .map(|(p, _)| *p)
            .collect();
        if here != *una {
            now.diverged = true;
        }
    }
    // A direct conversation is between its two: one UNA adds someone
    // to, or takes one of them out of, is a group from now on, so that
    // neither of the two writing to the other directly here reaches
    // anyone else, nor is kept from it. Who is in it follows UNA's
    // list, whatever was written in it here.
    if direct && exists.is_some() {
        let current: HashSet<Id> = rows
            .into_iter()
            .flatten()
            .filter(|(_, row)| !row.state.left)
            .map(|(p, _)| *p)
            .chain(changes.joining.iter().filter(|j| j.0 == id).map(|j| j.1))
            .filter(|p| {
                !changes
                    .changing
                    .iter()
                    .any(|c| c.0 == id && c.1 == *p && c.2.left)
            })
            .collect();
        let rejoined = changes
            .changing
            .iter()
            .filter(|c| c.0 == id && !c.2.left && c.3.left)
            .count();
        if current.len() + rejoined != 2 {
            changes.regrouped.push((id.get(), owner.map_or(0, Id::get)));
            return true;
        }
    }
    false
}

async fn write_changes(
    tx: &mut PgConnection,
    name: &'static str,
    changes: &Changes,
) -> anyhow::Result<()> {
    let Changes {
        new,
        renamed,
        joining,
        changing,
        remember,
        regrouped,
        ..
    } = changes;
    sqlx::query!(
        "INSERT INTO conversations (id, kind, title, created_by, direct_low, direct_high, last_message_at,
                                    created_at, updated_at, group_id, event_id)
         SELECT u.id, u.kind::conversation_kind, u.title, u.owner, u.low, u.high,
                COALESCE(to_timestamp(NULLIF(u.at, 0)), now()), COALESCE(to_timestamp(NULLIF(u.at, 0)), now()),
                COALESCE(to_timestamp(NULLIF(u.at, 0)), now()), u.group_id, u.event_id
         FROM UNNEST($1::bigint[], $2::text[], $3::text[], $4::bigint[], $5::bigint[], $6::bigint[], $7::bigint[],
                     $8::bigint[], $9::bigint[])
             AS u (id, kind, title, owner, low, high, at, group_id, event_id)
         ON CONFLICT (id) DO NOTHING",
        &new.ids,
        &new.kinds,
        &new.titles as &[Option<String>],
        &new.owners as &[Option<i64>],
        &new.low as &[Option<i64>],
        &new.high as &[Option<i64>],
        &new.at,
        &new.groups as &[Option<i64>],
        &new.events as &[Option<i64>],
    )
    .execute(&mut *tx)
    .await?;
    if !renamed.is_empty() {
        rename(tx, renamed).await?;
    }
    if !joining.is_empty() {
        join(tx, joining).await?;
    }
    if !changing.is_empty() {
        change_members(tx, changing).await?;
    }
    // Who joins or comes back has the conversation's last message and the
    // last one of someone else's, as a member added here does, before the
    // read pass sets their marker.
    if !joining.is_empty() || changing.iter().any(|c| c.3.left && !c.2.left) {
        let mut joined: Vec<i64> = joining
            .iter()
            .map(|j| j.0.get())
            .chain(
                changing
                    .iter()
                    .filter(|c| c.3.left && !c.2.left)
                    .map(|c| c.0.get()),
            )
            .collect();
        joined.sort_unstable();
        joined.dedup();
        recount(tx, &joined).await?;
    }
    if !regrouped.is_empty() {
        regroup(tx, regrouped).await?;
    }
    if !remember.is_empty() {
        remember_conversations(tx, name, remember).await?;
    }
    Ok(())
}

async fn rename(
    tx: &mut PgConnection,
    renamed: &[(i64, Option<String>, Option<String>)],
) -> anyhow::Result<()> {
    let ids: Vec<i64> = renamed.iter().map(|r| r.0).collect();
    let titles: Vec<Option<String>> = renamed.iter().map(|r| r.1.clone()).collect();
    let was: Vec<Option<String>> = renamed.iter().map(|r| r.2.clone()).collect();
    let done = sqlx::query_scalar!(
            "UPDATE conversations c SET title = u.title, updated_at = now()
             FROM UNNEST($1::bigint[], $2::text[], $3::text[]) AS u (id, title, was)
             WHERE c.id = u.id AND c.title IS NOT DISTINCT FROM u.was AND c.title IS DISTINCT FROM u.title
             RETURNING c.id",
            &ids,
            &titles as &[Option<String>],
            &was as &[Option<String>],
        )
        .fetch_all(&mut *tx)
        .await?;
    // Its members' streams say so, as a rename here does.
    sqlx::query!(
        "UPDATE conversation_members SET xact = pg_current_xact_id()
             WHERE conversation_id = ANY($1) AND left_at IS NULL",
        &done,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn join(tx: &mut PgConnection, joining: &[(Id, Id, bool, State, i64)]) -> anyhow::Result<()> {
    let c: Vec<i64> = joining.iter().map(|j| j.0.get()).collect();
    let p: Vec<i64> = joining.iter().map(|j| j.1.get()).collect();
    let role: Vec<String> = joining
        .iter()
        .map(|j| if j.2 { "owner" } else { "member" }.to_owned())
        .collect();
    let muted: Vec<bool> = joining.iter().map(|j| j.3.muted).collect();
    let starred: Vec<bool> = joining.iter().map(|j| j.3.starred).collect();
    let hidden: Vec<bool> = joining.iter().map(|j| j.3.hidden).collect();
    let at: Vec<i64> = joining.iter().map(|j| j.4).collect();
    sqlx::query!(
            "INSERT INTO conversation_members (conversation_id, profile_id, role, joined_at, last_message_at,
                                               muted, starred, hidden_at)
             SELECT u.c, u.p, u.role::conversation_role, COALESCE(to_timestamp(NULLIF(u.at, 0)), now()),
                    c.last_message_at, u.muted, u.starred,
                    CASE WHEN u.hidden THEN COALESCE(to_timestamp(NULLIF(u.at, 0)), now()) END
             FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::bool[], $5::bool[], $6::bool[], $7::bigint[])
                 AS u (c, p, role, muted, starred, hidden, at)
             JOIN conversations c ON c.id = u.c JOIN profiles p ON p.id = u.p
             ON CONFLICT DO NOTHING",
            &c,
            &p,
            &role,
            &muted,
            &starred,
            &hidden,
            &at,
        )
        .execute(&mut *tx)
        .await?;
    Ok(())
}

async fn change_members(
    tx: &mut PgConnection,
    changing: &[(Id, Id, Member, Member)],
) -> anyhow::Result<()> {
    let c: Vec<i64> = changing.iter().map(|j| j.0.get()).collect();
    let p: Vec<i64> = changing.iter().map(|j| j.1.get()).collect();
    let field = |f: fn(&Member) -> bool, now: bool| -> Vec<bool> {
        changing
            .iter()
            .map(|j| f(if now { &j.2 } else { &j.3 }))
            .collect()
    };
    // Written only where the row is as it was read: a change made
    // meanwhile is the member's.
    sqlx::query!(
            "UPDATE conversation_members m SET
                 muted = u.muted, starred = u.starred,
                 hidden_at = CASE WHEN u.hidden THEN COALESCE(m.hidden_at, now()) END,
                 left_at = CASE WHEN u.gone THEN COALESCE(m.left_at, now()) END,
                 role = CASE WHEN u.gone THEN 'member' ELSE m.role END
             FROM UNNEST($1::bigint[], $2::bigint[], $3::bool[], $4::bool[], $5::bool[], $6::bool[],
                         $7::bool[], $8::bool[], $9::bool[], $10::bool[])
                 AS u (c, p, muted, starred, hidden, gone, was_muted, was_starred, was_hidden, was_gone)
             WHERE m.conversation_id = u.c AND m.profile_id = u.p
               AND (m.muted, m.starred, m.hidden_at IS NOT NULL, m.left_at IS NOT NULL)
                   = (u.was_muted, u.was_starred, u.was_hidden, u.was_gone)",
            &c,
            &p,
            &field(|m| m.muted, true),
            &field(|m| m.starred, true),
            &field(|m| m.hidden, true),
            &field(|m| m.left, true),
            &field(|m| m.muted, false),
            &field(|m| m.starred, false),
            &field(|m| m.hidden, false),
            &field(|m| m.left, false),
        )
        .execute(&mut *tx)
        .await?;
    hand_over(tx, &c).await?;
    // Those who are out see it go from their list.
    sqlx::query!(
        "UPDATE conversations SET updated_at = now() WHERE id = ANY($1)",
        &c
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn regroup(tx: &mut PgConnection, regrouped: &[(i64, i64)]) -> anyhow::Result<()> {
    let ids: Vec<i64> = regrouped.iter().map(|r| r.0).collect();
    let owners: Vec<i64> = regrouped.iter().map(|r| r.1).collect();
    sqlx::query!(
            "UPDATE conversations SET kind = 'group', direct_low = NULL, direct_high = NULL, updated_at = now()
             WHERE id = ANY($1) AND kind = 'direct'",
            &ids,
        )
        .execute(&mut *tx)
        .await?;
    // Its owner is the talk's, where they are in it.
    sqlx::query!(
            "UPDATE conversation_members m SET role = 'owner'
             FROM UNNEST($1::bigint[], $2::bigint[]) AS u (c, o)
             WHERE m.conversation_id = u.c AND m.profile_id = u.o AND m.left_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM conversation_members x
                               WHERE x.conversation_id = u.c AND x.role = 'owner' AND x.left_at IS NULL)",
            &ids,
            &owners,
        )
        .execute(&mut *tx)
        .await?;
    hand_over(tx, &ids).await?;
    sqlx::query!(
        "UPDATE conversation_members SET xact = pg_current_xact_id()
             WHERE conversation_id = ANY($1) AND left_at IS NULL",
        &ids,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn remember_conversations(
    tx: &mut PgConnection,
    name: &'static str,
    remember: &[(i64, Id, Record)],
) -> anyhow::Result<()> {
    let legacy: Vec<i64> = remember.iter().map(|r| r.0).collect();
    let ids: Vec<i64> = remember.iter().map(|r| r.1.get()).collect();
    let written: Vec<String> = remember
        .iter()
        .map(|r| serde_json::to_string(&r.2))
        .collect::<Result<_, _>>()?;
    sqlx::query!(
        "INSERT INTO import_ids (entity, legacy_id, id, written)
             SELECT $1, u.legacy, u.id, u.written::jsonb
             FROM UNNEST($2::bigint[], $3::bigint[], $4::text[]) AS u (legacy, id, written)
             ON CONFLICT (entity, legacy_id) DO UPDATE
                 SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
        name,
        &legacy,
        &ids,
        &written,
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

/// Hands each group among `conversations` that has no owner now to its
/// longest-standing member, as when an owner leaves here. A talk of a
/// group or an event has none.
async fn hand_over(conn: &mut PgConnection, conversations: &[i64]) -> anyhow::Result<()> {
    sqlx::query!(
        "UPDATE conversation_members m SET role = 'owner'
         FROM (SELECT DISTINCT ON (k.conversation_id) k.conversation_id, k.profile_id
               FROM conversation_members k JOIN conversations c ON c.id = k.conversation_id
               WHERE k.conversation_id = ANY($1) AND k.left_at IS NULL AND c.kind = 'group'
                 AND c.group_id IS NULL AND c.event_id IS NULL
                 AND NOT EXISTS (SELECT 1 FROM conversation_members o
                                 WHERE o.conversation_id = k.conversation_id AND o.role = 'owner'
                                   AND o.left_at IS NULL)
               ORDER BY k.conversation_id, k.joined_at, k.profile_id) f
         WHERE m.conversation_id = f.conversation_id AND m.profile_id = f.profile_id",
        conversations,
    )
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------
// Messages

/// A message as UNA has it, ready to be written.
#[derive(Debug)]
struct Msg {
    key: i64,
    id: Id,
    conversation: Id,
    conv_legacy: i64,
    author: Id,
    author_legacy: i64,
    html: String,
    text: String,
    created: i64,
    /// UNA's time of edit, 0 for none.
    edited: i64,
    /// UNA's time of deletion, 0 for none.
    deleted: i64,
    reply: Option<Id>,
    files: Vec<i64>,
    /// Profiles its text mentions, with what it calls them.
    mentions: Vec<(Id, String)>,
    /// Mentions of profiles the importer didn't bring.
    unknown_mentions: u64,
}

/// The mentions UNA's messenger editor wrote into a jot: each `<a>` of
/// class `bx-mention`, its `data-id` the profile and its `data-value` what
/// the jot calls it, without the `@`. In the order written, each profile
/// once.
pub(crate) fn mentions_of(html: &str) -> Vec<(i64, String)> {
    let mut found: Vec<(i64, String)> = Vec::new();
    let mut rest = html;
    while let Some(at) = rest.find("<a") {
        rest = &rest[at + 2..];
        let Some(end) = rest.find('>') else {
            break;
        };
        let tag = &rest[..end];
        rest = &rest[end..];
        if !tag.contains("bx-mention") {
            continue;
        }
        let attribute = |name: &str| -> Option<String> {
            let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
            let len = tag[start..].find('"')?;
            Some(unescape(&tag[start..start + len]))
        };
        let Some(id) = attribute("data-id").and_then(|v| v.trim().parse::<i64>().ok()) else {
            continue;
        };
        let text = attribute("data-value").unwrap_or_default();
        let text: String = text
            .trim()
            .trim_start_matches('@')
            .trim()
            .chars()
            .take(100)
            .collect();
        if id > 0 && !text.is_empty() && !found.iter().any(|(p, _)| *p == id) {
            found.push((id, text));
        }
    }
    found
}

/// What HTML's few entities in an attribute stand for.
fn unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// What a message's record says it was written with: its edit and
/// deletion, in seconds, 0 for none.
fn read_record(written: Option<&serde_json::Value>) -> Option<(i64, i64)> {
    let parts = written?.as_array()?;
    Some((parts.first()?.as_i64()?, parts.get(1)?.as_i64()?))
}

/// A time of the importer's, as una-rs holds it.
fn stamp(secs: i64) -> Option<i64> {
    (secs > 0).then_some(secs * MICROS)
}

/// What to do with a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Insert,
    /// UNA edited or deleted it, and it is as the importer wrote it.
    Update {
        edited: Option<i64>,
        deleted: Option<i64>,
    },
    /// There as UNA has it, unremembered: a run that stopped wrote it.
    Adopt,
    Same,
    /// Edited or deleted here.
    Theirs,
    Skip(&'static str),
}

/// What a message does, from what the importer remembers of it (`record`),
/// what una-rs holds (its edit and deletion, in microseconds) and UNA's.
fn decide(
    record: Option<(i64, i64)>,
    held: Option<(Option<i64>, Option<i64>)>,
    una: (i64, i64),
) -> Step {
    let una_held = (stamp(una.0), stamp(una.1));
    match (record, held) {
        (None, None) => Step::Insert,
        (None, Some(h)) if h == una_held => Step::Adopt,
        (None, Some(_)) => Step::Skip("changed_in_una_rs"),
        (Some(_), None) => Step::Skip("deleted_in_una_rs"),
        (Some(r), Some(h)) => {
            if h != (stamp(r.0), stamp(r.1)) {
                Step::Theirs
            } else if r == una {
                Step::Same
            } else {
                Step::Update {
                    edited: h.0,
                    deleted: h.1,
                }
            }
        }
    }
}

/// Talks' messages after the last one read, or all of them on a full run.
async fn jots(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::Jot.name();
    let mark = "jot:id";
    let mut after = resume(
        import,
        mark,
        Entity::Jot,
        "SELECT id, created AS at FROM bx_messenger_jots WHERE id <= ? ORDER BY id DESC LIMIT ?",
        |id| id,
        |id, at| Entity::Jot.id(id, at),
    )
    .await?;
    loop {
        // The row whole: older versions lack `reply` and `vc`. With its
        // talk's date, which its conversation's id is made of.
        let rows = sqlx::query(
            "SELECT j.*, l.created AS una_lot_created
             FROM bx_messenger_jots j LEFT JOIN bx_messenger_lots l ON l.id = j.lot_id
             WHERE j.id > ? ORDER BY j.id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        let last_at = rows.last().map_or(0, |r| int(r, "created"));
        // Replies to jots of other batches: their dates make their ids.
        let replies: Vec<i64> = rows.iter().map(reply_of).filter(|r| *r > 0).collect();
        let replied = dates(
            import,
            "SELECT id, created AS at FROM bx_messenger_jots",
            &replies,
        )
        .await?;
        let ids: Vec<i64> = rows.iter().map(|r| int(r, "id")).collect();
        let files = message_files(
            import,
            "SELECT id, jot_id AS holder FROM bx_messenger_files WHERE",
            "jot_id",
            &ids,
        )
        .await?;
        let mut msgs = Vec::new();
        for row in &rows {
            import.report.counts(name).read += 1;
            if let Some(msg) = jot(import, row, &files, &replied) {
                msgs.push(msg);
            }
        }
        messages(import, Module::Messenger, msgs).await?;
        after = last;
        // The largest table there is: a run that stops goes on from the
        // last batch it finished.
        import.set_mark_exact(mark, after).await?;
        import
            .set_mark_exact(&format!("{mark}:at"), last_at)
            .await?;
    }
    Ok(())
}

/// A jot as a message to write, or `None` when it isn't brought.
fn jot(
    import: &mut Import<'_>,
    row: &MySqlRow,
    files: &HashMap<i64, Vec<i64>>,
    replied: &HashMap<i64, i64>,
) -> Option<Msg> {
    let name = Entity::Jot.name();
    let legacy = int(row, "id");
    // The conversation of this talk: one UNA gave its id to after
    // deleting another is another.
    let lot = int(row, "lot_id");
    let talk = Entity::Talk.id(lot, int(row, "una_lot_created"));
    let Some(conversation) = import.id(Entity::Talk, lot).filter(|id| *id == talk) else {
        import.report.skip(name, "no_conversation");
        return None;
    };
    let author_legacy = int(row, "user_id");
    let Some(author) = import.id(Entity::Profile, author_legacy) else {
        import.report.skip(name, "no_author");
        return None;
    };
    let raw = text(row, "message");
    // A mention is its words (`@Ada`), which clients link to the
    // profile here; UNA's link to its own page would go nowhere.
    let (html, words) = una_messages::imported_body(&unlink_mentions(&raw));
    let mut mentions = Vec::new();
    let mut unknown_mentions = 0;
    for (legacy, called) in mentions_of(&raw) {
        match import.id(Entity::Profile, legacy) {
            Some(profile) => mentions.push((profile, called)),
            None => unknown_mentions += 1,
        }
    }
    let attachment = attachment(row);
    for what in &attachment {
        import.report.note(name, what);
    }
    let deleted = int(row, "trash") != 0;
    let edit = int(row, "last_edit");
    let created = int(row, "created");
    let files = files.get(&legacy).cloned().unwrap_or_default();
    if !deleted && words.is_empty() && files.is_empty() {
        let reason = if int(row, "vc") != 0 {
            "call"
        } else {
            "no_content"
        };
        import.report.skip(name, reason);
        return None;
    }
    let reply = reply_of(row);
    let reply = replied.get(&reply).map(|at| Entity::Jot.id(reply, *at));
    Some(Msg {
        key: legacy,
        id: Entity::Jot.id(legacy, created),
        conversation,
        conv_legacy: int(row, "lot_id"),
        author,
        author_legacy,
        html: if deleted { String::new() } else { html },
        text: if deleted { String::new() } else { words },
        created,
        edited: if deleted { 0 } else { edit.max(0) },
        // A jot in UNA's trash: deleted when it was last changed.
        deleted: if deleted {
            if edit > 0 { edit } else { created.max(1) }
        } else {
            0
        },
        reply,
        files: if deleted { Vec::new() } else { files },
        mentions: if deleted { Vec::new() } else { mentions },
        unknown_mentions: if deleted { 0 } else { unknown_mentions },
    })
}

/// Where reading new rows of a table resumes: after the last one a run
/// read (`mark`, with its date at `mark:at`), while UNA still has that row
/// with that date. Otherwise UNA gave ids up to it to new rows since (an
/// older MySQL gives the highest ids out again after a restart), or
/// deleted it: then after the last row below it that is older than it, or
/// that is still the one the importer remembers, its id and date making
/// the id the importer gave it. `sql` reads rows (`id`, `at`) from an id
/// down; `key` is what a row is remembered by and `id` the id it would
/// get. One source query when the last row read is still there.
async fn resume(
    import: &Import<'_>,
    mark: &str,
    entity: Entity,
    sql: &'static str,
    key: fn(i64) -> i64,
    id: fn(i64, i64) -> Id,
) -> anyhow::Result<i64> {
    let mut from = import.mark(mark).await?;
    let last_at = import.mark(&format!("{mark}:at")).await?;
    let mut first = true;
    while from > 0 {
        let rows = sqlx::query(sql)
            .bind(from)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await?;
        if rows.is_empty() {
            return Ok(0);
        }
        // The row read last time, still there: go on after it.
        if first
            && let Some(top) = rows.first()
            && int(top, "id") == from
            && last_at > 0
            && int(top, "at") == last_at
        {
            return Ok(from);
        }
        first = false;
        let keys: Vec<i64> = rows.iter().map(|r| key(int(r, "id"))).collect();
        let remembered: HashMap<i64, i64> = sqlx::query!(
            "SELECT legacy_id, id FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
            entity.name(),
            &keys,
        )
        .fetch_all(import.state.db().rw())
        .await?
        .into_iter()
        .map(|r| (r.legacy_id, r.id))
        .collect();
        for row in &rows {
            let legacy = int(row, "id");
            let at = int(row, "at");
            // Older than the last row read: read then, and no row of
            // later.
            if last_at > 0 && at < last_at {
                return Ok(legacy);
            }
            if remembered.get(&key(legacy)) == Some(&id(legacy, at).get()) {
                return Ok(legacy);
            }
        }
        from = rows.last().map_or(0, |r| int(r, "id") - 1);
    }
    Ok(0)
}

/// The jot a jot replies to: its column, or an older version's attachment.
fn reply_of(row: &MySqlRow) -> i64 {
    let reply = int(row, "reply");
    if reply > 0 {
        return reply;
    }
    if text(row, "attachment_type") == "reply" {
        return text(row, "attachment").trim().parse().unwrap_or(0);
    }
    0
}

/// What a jot's attachment holds that una-rs has no place for.
fn attachment(row: &MySqlRow) -> Vec<&'static str> {
    let kind = text(row, "attachment_type");
    let raw = text(row, "attachment");
    let mut found = Vec::new();
    let mut note = |key: &str| match key {
        "giphy" => found.push("giphy_not_imported"),
        "repost" | "bx_messenger" => found.push("repost_not_imported"),
        _ => {}
    };
    if !kind.is_empty() {
        note(&kind);
    } else if let Ok(value) = php::unserialize(raw.as_bytes()) {
        for key in ["giphy", "repost", "bx_messenger"] {
            if value
                .get(key)
                .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()))
            {
                note(key);
            }
        }
    }
    found
}

/// The dates of rows of a table (`sql` selects `id` and `at`) by id.
async fn dates(import: &Import<'_>, sql: &str, ids: &[i64]) -> anyhow::Result<HashMap<i64, i64>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!("{sql} WHERE id IN ({})", vec!["?"; ids.len()].join(", "));
    // `sql` is this file's; only placeholders are interpolated.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in ids {
        query = query.bind(id);
    }
    Ok(query
        .fetch_all(&import.source)
        .await?
        .iter()
        .map(|r| (int(r, "id"), int(r, "at")))
        .collect())
}

/// The files a table names for each of `holders` (`sql` selects `id` and
/// `holder` and ends in an open `WHERE`, `column` is the holder's), in id
/// order.
async fn message_files(
    import: &Import<'_>,
    sql: &str,
    column: &str,
    holders: &[i64],
) -> anyhow::Result<HashMap<i64, Vec<i64>>> {
    if holders.is_empty() {
        return Ok(HashMap::new());
    }
    let sql = format!(
        "{sql} {column} IN ({}) ORDER BY {column}, id",
        vec!["?"; holders.len()].join(", ")
    );
    // `sql` and `column` are this file's; only placeholders are interpolated.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in holders {
        query = query.bind(id);
    }
    let rows = match query.fetch_all(&import.source).await {
        Ok(rows) => rows,
        Err(e) if missing(&e) => return Ok(HashMap::new()),
        Err(e) => return Err(e.into()),
    };
    let mut found: HashMap<i64, Vec<i64>> = HashMap::new();
    for r in &rows {
        found
            .entry(int(r, "holder"))
            .or_default()
            .push(int(r, "id"));
    }
    Ok(found)
}

/// Conversations' opening messages: their text, by their author.
async fn openings(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::ConvoMessage.name();
    let mark = "convo_message:openings";
    let mut after = resume(
        import,
        mark,
        Entity::ConvoMessage,
        "SELECT id, added AS at FROM bx_convos_conversations WHERE id <= ? ORDER BY id DESC LIMIT ?",
        |id| OPENING + id,
        |id, at| Entity::ConvoMessage.id_of(1, 2, id, at),
    )
    .await?;
    loop {
        let rows = sqlx::query(
            "SELECT id, author, added, text FROM bx_convos_conversations WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(after)
        .bind(BATCH)
        .fetch_all(&import.source)
        .await?;
        let Some(last) = rows.last().map(|r| int(r, "id")) else {
            break;
        };
        let last_at = rows.last().map_or(0, |r| int(r, "added"));
        let ids: Vec<i64> = rows.iter().map(|r| int(r, "id")).collect();
        // The files UNA lists under a conversation: its author's ghosts.
        let ghosts = message_files(
            import,
            "SELECT id, content_id AS holder, profile_id FROM sys_storage_ghosts
             WHERE object = 'bx_convos_files' AND",
            "content_id",
            &ids,
        )
        .await?;
        let mut msgs = Vec::new();
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "id");
            let expected = Entity::Convo.id(legacy, int(row, "added"));
            let Some(conversation) = import
                .id(Entity::Convo, legacy)
                .filter(|id| *id == expected)
            else {
                import.report.skip(name, "no_conversation");
                continue;
            };
            let author_legacy = int(row, "author");
            let Some(author) = import.id(Entity::Profile, author_legacy) else {
                import.report.skip(name, "no_author");
                continue;
            };
            let (html, words) = una_messages::imported_body(&text(row, "text"));
            let files = ghosts.get(&legacy).cloned().unwrap_or_default();
            if words.is_empty() && files.is_empty() {
                import.report.skip(name, "no_content");
                continue;
            }
            let created = int(row, "added");
            msgs.push(Msg {
                key: OPENING + legacy,
                id: Entity::ConvoMessage.id_of(1, 2, legacy, created),
                conversation,
                conv_legacy: legacy,
                author,
                author_legacy,
                html,
                text: words,
                created,
                edited: 0,
                deleted: 0,
                reply: None,
                files,
                mentions: Vec::new(),
                unknown_mentions: 0,
            });
        }
        messages(import, Module::Convos, msgs).await?;
        after = last;
        import.set_mark_exact(mark, after).await?;
        import
            .set_mark_exact(&format!("{mark}:at"), last_at)
            .await?;
    }
    Ok(())
}

/// The system id of conversations' comments, where UNA's comment ids say
/// how a moderator left each.
async fn convos_system(import: &mut Import<'_>) -> anyhow::Result<Option<i64>> {
    crate::marks::comment_systems(import).await?;
    if !import.comment_systems.as_ref().is_some_and(|s| s.moderated) {
        return Ok(None);
    }
    match sqlx::query_scalar::<_, i64>(
        "SELECT CAST(ID AS SIGNED) FROM sys_objects_cmts WHERE `Table` = 'bx_convos_cmts'",
    )
    .fetch_optional(&import.source)
    .await
    {
        Ok(id) => Ok(id),
        Err(e) if missing(&e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Conversations' replies, UNA's comments on them.
async fn replies(import: &mut Import<'_>) -> anyhow::Result<()> {
    let name = Entity::ConvoMessage.name();
    let mark = "convo_message:replies";
    let mut after = resume(
        import,
        mark,
        Entity::ConvoMessage,
        "SELECT cmt_id AS id, cmt_time AS at FROM bx_convos_cmts WHERE cmt_id <= ? ORDER BY cmt_id DESC LIMIT ?",
        |id| id,
        |id, at| Entity::ConvoMessage.id_of(0, 2, id, at),
    )
    .await?;
    let system = convos_system(import).await?;
    let (state, join) = match system {
        Some(system) => (
            "i.status_admin",
            format!("LEFT JOIN sys_cmts_ids i ON i.system_id = {system} AND i.cmt_id = c.cmt_id"),
        ),
        None => ("'active'", String::new()),
    };
    // The system's id is a number of UNA's own; the values are bound.
    let sql = format!(
        "SELECT c.cmt_id, c.cmt_object_id, c.cmt_author_id, c.cmt_text, c.cmt_time, {state} AS status_admin,
                v.added AS una_conv_added
         FROM bx_convos_cmts c LEFT JOIN bx_convos_conversations v ON v.id = c.cmt_object_id {join}
         WHERE c.cmt_id > ? ORDER BY c.cmt_id LIMIT ?"
    );
    loop {
        let rows = match sqlx::query(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(after)
            .bind(BATCH)
            .fetch_all(&import.source)
            .await
        {
            Ok(rows) => rows,
            Err(e) if missing(&e) => break,
            Err(e) => return Err(e.into()),
        };
        let Some(last) = rows.last().map(|r| int(r, "cmt_id")) else {
            break;
        };
        let last_at = rows.last().map_or(0, |r| int(r, "cmt_time"));
        let mut msgs = Vec::new();
        for row in &rows {
            import.report.counts(name).read += 1;
            let legacy = int(row, "cmt_id");
            let conv_legacy = int(row, "cmt_object_id");
            let expected = Entity::Convo.id(conv_legacy, int(row, "una_conv_added"));
            let Some(conversation) = import
                .id(Entity::Convo, conv_legacy)
                .filter(|id| *id == expected)
            else {
                import.report.skip(name, "no_conversation");
                continue;
            };
            // Members saw none that a moderator held back or hid.
            if matches!(text(row, "status_admin").as_str(), "pending" | "hidden") {
                import.report.skip(name, "held_in_una");
                continue;
            }
            let author_legacy = int(row, "cmt_author_id");
            let Some(author) = import.id(Entity::Profile, author_legacy) else {
                import.report.skip(name, "no_author");
                continue;
            };
            let (html, words) = una_messages::imported_body(&text(row, "cmt_text"));
            if words.is_empty() {
                import.report.skip(name, "no_content");
                continue;
            }
            let created = int(row, "cmt_time");
            msgs.push(Msg {
                key: legacy,
                id: Entity::ConvoMessage.id_of(0, 2, legacy, created),
                conversation,
                conv_legacy,
                author,
                author_legacy,
                html,
                text: words,
                created,
                edited: 0,
                deleted: 0,
                reply: None,
                files: Vec::new(),
                mentions: Vec::new(),
                unknown_mentions: 0,
            });
        }
        messages(import, Module::Convos, msgs).await?;
        after = last;
        import.set_mark_exact(mark, after).await?;
        import
            .set_mark_exact(&format!("{mark}:at"), last_at)
            .await?;
    }
    Ok(())
}

/// A batch of messages: what is remembered of them and what una-rs holds
/// is read, their files are read and stored, and then one transaction
/// writes the messages, their files, what is remembered, their
/// conversations' last messages and the members' copies and read markers.
async fn messages(import: &mut Import<'_>, module: Module, msgs: Vec<Msg>) -> anyhow::Result<()> {
    if msgs.is_empty() {
        return Ok(());
    }
    let entity = module.message();
    let name = entity.name();
    let (records, stale) = message_records(import, name, &msgs).await?;
    let held = held_messages(import, &msgs).await?;
    let steps = steps_of(import, module, &msgs, &records, &held).await?;
    let (file_kind, storage) = module.files();
    let wanted = wanted_files(import, module, &msgs, &steps);
    let files = attachments::message_files(import, file_kind, storage, &wanted).await?;
    let state = read_state(import, module, &msgs).await?;

    let insert: Vec<&Msg> = msgs
        .iter()
        .zip(&steps)
        .filter(|(_, s)| **s == Step::Insert)
        .map(|(m, _)| m)
        .collect();
    let mut tx = import.state.db().rw().begin().await?;
    let mut conversations: Vec<i64> = msgs.iter().map(|m| m.conversation.get()).collect();
    let replaced: Vec<i64> = stale.iter().map(|s| s.1.get()).collect();
    hold_conversations(&mut tx, &conversations, &replaced).await?;
    if !stale.is_empty() {
        conversations.extend(drop_stale(import, &mut tx, name, &stale).await?);
    }
    let inserted = insert_messages(&mut tx, &insert).await?;
    let updated = update_messages(import, &mut tx, &msgs, &steps).await?;
    // The mentions of what was written now, as they are in UNA.
    let written: Vec<&Msg> = msgs
        .iter()
        .filter(|m| inserted.contains(&m.id) || updated.contains(&m.id))
        .collect();
    count_mentions(import, &mut tx, &written).await?;
    let holding: HashSet<Id> = msgs
        .iter()
        .zip(&steps)
        .filter(|(m, s)| takes_files(m, s) && (**s != Step::Insert || inserted.contains(&m.id)))
        .map(|(m, _)| m.id)
        .collect();
    let holding: Vec<&attachments::MessageFile> = files
        .iter()
        .filter(|f| holding.contains(&f.message))
        .collect();
    attachments::record_message_files(import, &mut tx, &holding).await?;
    let outcomes = remember_messages(&mut tx, name, &msgs, &steps, &inserted, &updated).await?;
    conversations.sort_unstable();
    conversations.dedup();
    recount(&mut tx, &conversations).await?;
    markers(&mut tx, module, &state).await?;
    tx.commit().await?;
    for outcome in outcomes {
        match outcome {
            Ok(note) => {
                import.report.counts(name).imported += 1;
                if let Some(note) = note {
                    import.report.note(name, note);
                }
            }
            Err(reason) => import.report.skip(name, reason),
        }
    }
    Ok(())
}

/// A remembered message that isn't the batch's: UNA deleted it and gave its
/// id to another. Its key, its id here and what was written of it.
type Stale = (i64, Id, (i64, i64));

/// What is remembered of a batch's messages, and the records of other
/// messages under their keys.
async fn message_records(
    import: &Import<'_>,
    name: &'static str,
    msgs: &[Msg],
) -> anyhow::Result<(HashMap<i64, (i64, i64)>, Vec<Stale>)> {
    let keys: Vec<i64> = msgs.iter().map(|m| m.key).collect();
    let computed: HashMap<i64, Id> = msgs.iter().map(|m| (m.key, m.id)).collect();
    let mut records: HashMap<i64, (i64, i64)> = HashMap::new();
    // A record of another id is another message's, one UNA deleted and
    // gave the id of to this one: it is taken back where it is still as
    // the importer wrote it, and this one is new.
    let mut stale: Vec<Stale> = Vec::new();
    for r in sqlx::query!(
        "SELECT legacy_id, id, written FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        name,
        &keys,
    )
    .fetch_all(import.state.db().rw())
    .await?
    {
        let Some(written) = read_record(r.written.as_ref()) else {
            continue;
        };
        if computed.get(&r.legacy_id) == Some(&Id::from_raw(r.id)) {
            records.insert(r.legacy_id, written);
        } else {
            stale.push((r.legacy_id, Id::from_raw(r.id), written));
        }
    }
    Ok((records, stale))
}

/// When the batch's messages una-rs holds were edited and deleted.
async fn held_messages(
    import: &Import<'_>,
    msgs: &[Msg],
) -> anyhow::Result<HashMap<Id, (Option<i64>, Option<i64>)>> {
    let ids: Vec<i64> = msgs.iter().map(|m| m.id.get()).collect();
    Ok(sqlx::query!(
        r#"SELECT id AS "id: Id", (EXTRACT(EPOCH FROM edited_at) * 1000000)::bigint AS edited,
                  (EXTRACT(EPOCH FROM deleted_at) * 1000000)::bigint AS deleted
           FROM messages WHERE id = ANY($1)"#,
        &ids,
    )
    .fetch_all(import.state.db().rw())
    .await?
    .into_iter()
    .map(|r| (r.id, (r.edited, r.deleted)))
    .collect())
}

/// What to do with each message. Conversations written in here take no new
/// message from someone who isn't a member of them here: UNA's additions
/// don't apply to them. Nor is a new one brought of someone deleted here.
async fn steps_of(
    import: &Import<'_>,
    module: Module,
    msgs: &[Msg],
    records: &HashMap<i64, (i64, i64)>,
    held: &HashMap<Id, (Option<i64>, Option<i64>)>,
) -> anyhow::Result<Vec<Step>> {
    let pool = import.state.db().rw();
    let mut in_batch: Vec<i64> = msgs.iter().map(|m| m.conversation.get()).collect();
    in_batch.sort_unstable();
    in_batch.dedup();
    let mut diverged: HashSet<Id> = HashSet::new();
    let mut frozen: Vec<i64> = Vec::new();
    for r in sqlx::query!(
        r#"SELECT id AS "id!", COALESCE((written->>'diverged')::boolean, false) AS "diverged!"
           FROM import_ids
           WHERE entity = $1 AND id = ANY($2) AND (written->>'here')::boolean"#,
        module.conversation().name(),
        &in_batch,
    )
    .fetch_all(pool)
    .await?
    {
        frozen.push(r.id);
        if r.diverged {
            diverged.insert(Id::from_raw(r.id));
        }
    }
    let members_here: HashSet<(Id, Id)> = if frozen.is_empty() {
        HashSet::new()
    } else {
        sqlx::query!(
            r#"SELECT conversation_id AS "c: Id", profile_id AS "p: Id" FROM conversation_members
               WHERE conversation_id = ANY($1) AND left_at IS NULL"#,
            &frozen,
        )
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|r| (r.c, r.p))
        .collect()
    };
    let authors: Vec<i64> = msgs.iter().map(|m| m.author.get()).collect();
    let gone = crate::people::gone(pool, &authors).await?;
    Ok(msgs
        .iter()
        .map(|m| {
            let step = decide(
                records.get(&m.key).copied(),
                held.get(&m.id).copied(),
                (m.edited, m.deleted),
            );
            if step == Step::Insert && gone.contains(&m.author) {
                Step::Skip("deleted_in_una_rs")
            } else if step == Step::Insert && diverged.contains(&m.conversation) {
                Step::Skip("diverged_in_una_rs")
            } else if step == Step::Insert
                && frozen.contains(&m.conversation.get())
                && !members_here.contains(&(m.conversation, m.author))
            {
                Step::Skip("not_a_member_here")
            } else {
                step
            }
        })
        .collect())
}

fn takes_files(m: &Msg, step: &Step) -> bool {
    matches!(step, Step::Insert | Step::Adopt | Step::Same) && m.deleted == 0
}

/// The files of messages as the importer wrote them, up to what a message
/// may hold: a new one's, and those a run without the files directory, or
/// one that stopped, didn't bring. One edited or deleted anywhere takes
/// none.
fn wanted_files(
    import: &mut Import<'_>,
    module: Module,
    msgs: &[Msg],
    steps: &[Step],
) -> Vec<(Id, i64, i64)> {
    let (file_kind, _) = module.files();
    let mut wanted: Vec<(Id, i64, i64)> = Vec::new();
    for (m, step) in msgs.iter().zip(steps) {
        if !takes_files(m, step) {
            continue;
        }
        for (n, file) in m.files.iter().enumerate() {
            if n < una_messages::MAX_MEDIA {
                wanted.push((m.id, m.author_legacy, *file));
            } else {
                let counts = import.report.counts(file_kind.name());
                counts.read += 1;
                *counts.skipped.entry("over_limit").or_default() += 1;
            }
        }
    }
    wanted
}

/// Takes back the stale messages and forgets their keys; answers the
/// conversations they were in.
async fn drop_stale(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    name: &'static str,
    stale: &[Stale],
) -> anyhow::Result<Vec<i64>> {
    let gone: Vec<(Id, (i64, i64))> = stale.iter().map(|s| (s.1, s.2)).collect();
    let (removed, of) = take_back(import, tx, &gone).await?;
    import.report.counts(name).removed += removed;
    let keys: Vec<i64> = stale.iter().map(|s| s.0).collect();
    sqlx::query!(
        "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
        name,
        &keys,
    )
    .execute(&mut *tx)
    .await?;
    Ok(of)
}

/// Inserts the new messages and what they reply to; answers those
/// inserted.
async fn insert_messages(tx: &mut PgConnection, insert: &[&Msg]) -> anyhow::Result<HashSet<Id>> {
    let inserted: HashSet<Id> = sqlx::query_scalar!(
        r#"INSERT INTO messages (id, conversation_id, author_id, body_html, body_text, created_at, edited_at, deleted_at)
           SELECT u.id, u.c, u.a, u.html, u.text, COALESCE(to_timestamp(NULLIF(u.at, 0)), now()),
                  to_timestamp(NULLIF(u.e, 0)), to_timestamp(NULLIF(u.d, 0))
           FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[], $4::text[], $5::text[], $6::bigint[],
                       $7::bigint[], $8::bigint[]) AS u (id, c, a, html, text, at, e, d)
           JOIN conversations c ON c.id = u.c JOIN profiles p ON p.id = u.a
           ON CONFLICT (id) DO NOTHING
           RETURNING id AS "id: Id""#,
        &insert.iter().map(|m| m.id.get()).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.conversation.get()).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.author.get()).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.html.clone()).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.text.clone()).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.created).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.edited).collect::<Vec<_>>(),
        &insert.iter().map(|m| m.deleted).collect::<Vec<_>>(),
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    // What new messages reply to, where it is in their conversation.
    let replying: Vec<&&Msg> = insert
        .iter()
        .filter(|m| m.reply.is_some() && inserted.contains(&m.id))
        .collect();
    if !replying.is_empty() {
        sqlx::query!(
            "UPDATE messages m SET reply_to_id = u.reply
             FROM UNNEST($1::bigint[], $2::bigint[]) AS u (id, reply)
             WHERE m.id = u.id AND m.reply_to_id IS NULL
               AND EXISTS (SELECT 1 FROM messages r WHERE r.id = u.reply AND r.conversation_id = m.conversation_id)",
            &replying.iter().map(|m| m.id.get()).collect::<Vec<_>>(),
            &replying
                .iter()
                .filter_map(|m| m.reply.map(Id::get))
                .collect::<Vec<_>>(),
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(inserted)
}

/// Edits and deletions UNA made, where the message is as written; answers
/// the messages updated.
async fn update_messages(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    msgs: &[Msg],
    steps: &[Step],
) -> anyhow::Result<HashSet<Id>> {
    let updates: Vec<(&Msg, Option<i64>, Option<i64>)> = msgs
        .iter()
        .zip(steps)
        .filter_map(|(m, s)| match s {
            Step::Update { edited, deleted } => Some((m, *edited, *deleted)),
            _ => None,
        })
        .collect();
    let mut updated: HashSet<Id> = HashSet::new();
    if !updates.is_empty() {
        updated = sqlx::query_scalar!(
            r#"UPDATE messages m SET body_html = u.html, body_text = u.text,
                   edited_at = to_timestamp(NULLIF(u.e, 0)), deleted_at = to_timestamp(NULLIF(u.d, 0))
               FROM UNNEST($1::bigint[], $2::text[], $3::text[], $4::bigint[], $5::bigint[], $6::bigint[], $7::bigint[])
                   AS u (id, html, text, e, d, was_e, was_d)
               WHERE m.id = u.id
                 AND (EXTRACT(EPOCH FROM m.edited_at) * 1000000)::bigint IS NOT DISTINCT FROM u.was_e
                 AND (EXTRACT(EPOCH FROM m.deleted_at) * 1000000)::bigint IS NOT DISTINCT FROM u.was_d
               RETURNING m.id AS "id: Id""#,
            &updates.iter().map(|u| u.0.id.get()).collect::<Vec<_>>(),
            &updates.iter().map(|u| u.0.html.clone()).collect::<Vec<_>>(),
            &updates.iter().map(|u| u.0.text.clone()).collect::<Vec<_>>(),
            &updates.iter().map(|u| u.0.edited).collect::<Vec<_>>(),
            &updates.iter().map(|u| u.0.deleted).collect::<Vec<_>>(),
            &updates.iter().map(|u| u.1).collect::<Vec<_>>() as &[Option<i64>],
            &updates.iter().map(|u| u.2).collect::<Vec<_>>() as &[Option<i64>],
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        // A deleted message lets its files go, as a deletion here does.
        let deleted: HashSet<Id> = updates
            .iter()
            .filter(|u| u.0.deleted > 0 && updated.contains(&u.0.id))
            .map(|u| u.0.id)
            .collect();
        release(import, tx, &deleted).await?;
    }
    Ok(updated)
}

/// Writes the mentions of the messages written now. Counted for those
/// only: the others' are as a run before counted them.
async fn count_mentions(
    import: &mut Import<'_>,
    tx: &mut PgConnection,
    written: &[&Msg],
) -> anyhow::Result<()> {
    let judged = mention(tx, written).await?;
    let unknown: u64 = written.iter().map(|m| m.unknown_mentions).sum();
    let offered: u64 = written.iter().map(|m| m.mentions.len() as u64).sum::<u64>() + unknown;
    if offered > 0 {
        let counts = import.report.counts(MENTION);
        counts.read += offered;
        counts.imported += judged.get(&None).copied().unwrap_or(0);
        for _ in 0..unknown {
            import.report.skip(MENTION, "no_profile");
        }
        for (reason, n) in &judged {
            if let Some(reason) = reason {
                for _ in 0..*n {
                    import.report.skip(MENTION, reason);
                }
            }
        }
    }
    Ok(())
}

/// Remembers the messages written, with the rows; answers what each came
/// to.
async fn remember_messages(
    tx: &mut PgConnection,
    name: &'static str,
    msgs: &[Msg],
    steps: &[Step],
    inserted: &HashSet<Id>,
    updated: &HashSet<Id>,
) -> anyhow::Result<Vec<Result<Option<&'static str>, &'static str>>> {
    let mut remember: Vec<(i64, Id, i64, i64)> = Vec::new();
    let mut outcomes: Vec<Result<Option<&'static str>, &'static str>> = Vec::new();
    for (m, step) in msgs.iter().zip(steps) {
        let outcome = match step {
            Step::Insert if inserted.contains(&m.id) => {
                remember.push((m.key, m.id, m.edited, m.deleted));
                Ok(None)
            }
            Step::Insert => Err("no_conversation"),
            Step::Update { .. } if updated.contains(&m.id) => {
                remember.push((m.key, m.id, m.edited, m.deleted));
                Ok(None)
            }
            // Changed here meanwhile.
            Step::Update { .. } => Ok(Some("changed_in_una_rs")),
            Step::Adopt => {
                remember.push((m.key, m.id, m.edited, m.deleted));
                Ok(None)
            }
            Step::Same => Ok(None),
            Step::Theirs => Ok(Some("changed_in_una_rs")),
            Step::Skip(reason) => Err(*reason),
        };
        outcomes.push(outcome);
    }
    if !remember.is_empty() {
        sqlx::query!(
            "INSERT INTO import_ids (entity, legacy_id, id, written)
             SELECT $1, u.key, u.id, jsonb_build_array(u.e, u.d)
             FROM UNNEST($2::bigint[], $3::bigint[], $4::bigint[], $5::bigint[]) AS u (key, id, e, d)
             ON CONFLICT (entity, legacy_id) DO UPDATE
                 SET id = EXCLUDED.id, written = EXCLUDED.written, imported_at = now()",
            name,
            &remember.iter().map(|r| r.0).collect::<Vec<_>>(),
            &remember.iter().map(|r| r.1.get()).collect::<Vec<_>>(),
            &remember.iter().map(|r| r.2).collect::<Vec<_>>(),
            &remember.iter().map(|r| r.3).collect::<Vec<_>>(),
        )
        .execute(&mut *tx)
        .await?;
    }
    Ok(outcomes)
}

/// Writes the mentions of `written` in place of those they had: each of a
/// current member of the message's conversation, not its author, whom
/// nobody blocks either way, as una-rs resolves a mention. Answers how many
/// it wrote (under `None`) and how many it didn't, by why: `author`,
/// `not_a_member`, `blocked`. Two statements however many.
async fn mention(
    conn: &mut PgConnection,
    written: &[&Msg],
) -> anyhow::Result<HashMap<Option<&'static str>, u64>> {
    let mut judged = HashMap::new();
    if written.is_empty() {
        return Ok(judged);
    }
    let ids: Vec<i64> = written.iter().map(|m| m.id.get()).collect();
    sqlx::query!(
        "DELETE FROM message_mentions WHERE message_id = ANY($1)",
        &ids
    )
    .execute(&mut *conn)
    .await?;
    let pairs: Vec<(i64, i64, String)> = written
        .iter()
        .flat_map(|m| {
            m.mentions
                .iter()
                .map(|(p, t)| (m.id.get(), p.get(), t.clone()))
        })
        .collect();
    if pairs.is_empty() {
        return Ok(judged);
    }
    let rows = sqlx::query!(
        r#"WITH judged AS (
               SELECT u.m, u.p, u.t, x.conversation_id,
                      CASE WHEN x.id IS NULL THEN 'not_a_member'
                           WHEN u.p = x.author_id THEN 'author'
                           WHEN NOT EXISTS (SELECT 1 FROM conversation_members cm
                                            WHERE cm.conversation_id = x.conversation_id
                                              AND cm.profile_id = u.p AND cm.left_at IS NULL)
                           THEN 'not_a_member'
                           WHEN EXISTS (SELECT 1 FROM blocks b
                                        WHERE (b.blocker_id = x.author_id AND b.blocked_id = u.p)
                                           OR (b.blocker_id = u.p AND b.blocked_id = x.author_id))
                           THEN 'blocked'
                      END AS refused
               FROM UNNEST($1::bigint[], $2::bigint[], $3::text[]) AS u (m, p, t)
               LEFT JOIN messages x ON x.id = u.m AND x.deleted_at IS NULL
           ), written AS (
               INSERT INTO message_mentions (message_id, profile_id, conversation_id, text)
               SELECT m, p, conversation_id, t FROM judged WHERE refused IS NULL
               ON CONFLICT (message_id, profile_id) DO NOTHING
           )
           SELECT refused, count(*) AS "n!" FROM judged GROUP BY refused"#,
        &pairs.iter().map(|p| p.0).collect::<Vec<_>>(),
        &pairs.iter().map(|p| p.1).collect::<Vec<_>>(),
        &pairs.iter().map(|p| p.2.clone()).collect::<Vec<_>>(),
    )
    .fetch_all(&mut *conn)
    .await?;
    for r in rows {
        let reason = match r.refused.as_deref() {
            None => None,
            Some("author") => Some("author"),
            Some("blocked") => Some("blocked"),
            Some(_) => Some("not_a_member"),
        };
        *judged.entry(reason).or_default() += r.n as u64;
    }
    Ok(judged)
}

/// `html` with each of UNA's mentions (`<a class="bx-mention" ...>@Ada</a>`)
/// as its words, `@` and what it calls the profile (`data-value`), so the
/// message says `@Ada` as one written here does, which clients link to the
/// profile here. UNA's link is to its own page. Anything else is as it was.
pub(crate) fn unlink_mentions(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<a") {
        let (before, from) = rest.split_at(at);
        out.push_str(before);
        let Some(end) = from.find('>') else {
            out.push_str(from);
            return out;
        };
        let tag = &from[..end];
        let close = from[end..].find("</a>").map(|c| end + c + 4);
        match close {
            Some(close) if tag.contains("bx-mention") => {
                let inner = &from[end + 1..close - 4];
                let start = tag.find("data-value=\"").map(|s| s + 12);
                let value = start
                    .and_then(|s| tag[s..].find('"').map(|len| unescape(&tag[s..s + len])))
                    .map(|v| v.trim().trim_start_matches('@').trim().to_owned())
                    .filter(|v| !v.is_empty());
                match value {
                    Some(value) => {
                        out.push('@');
                        out.push_str(
                            &value
                                .replace('&', "&amp;")
                                .replace('<', "&lt;")
                                .replace('>', "&gt;"),
                        );
                    }
                    // No name: its words as they were, without the link.
                    None => out.push_str(inner),
                }
                rest = &from[close..];
            }
            _ => {
                out.push_str(&from[..end + 1]);
                rest = &from[end + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Locks these conversations, and those of these messages, until `conn`'s
/// transaction ends, in one order: what a message sent, edited or deleted
/// here locks before anything of the conversation. So what is read of them
/// next stays so while it is changed, and neither waits for the other. It
/// comes first of all such a transaction locks.
async fn hold_conversations(
    conn: &mut PgConnection,
    conversations: &[i64],
    of: &[i64],
) -> anyhow::Result<()> {
    sqlx::query!(
        "SELECT 1 AS one FROM conversations
         WHERE id IN (SELECT unnest($1::bigint[]) UNION SELECT conversation_id FROM messages WHERE id = ANY($2))
         ORDER BY id FOR UPDATE",
        conversations,
        of,
    )
    .fetch_all(conn)
    .await?;
    Ok(())
}

/// Removes the importer's messages among `gone` (each with the edit and
/// deletion it was written with) that are still as it wrote them, with
/// their files let go. Returns how many went, and their conversations,
/// which the caller holds ([`hold_conversations`]).
async fn take_back(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    gone: &[(Id, (i64, i64))],
) -> anyhow::Result<(u64, Vec<i64>)> {
    let ids: Vec<i64> = gone.iter().map(|g| g.0.get()).collect();
    let e: Vec<i64> = gone.iter().map(|g| g.1.0).collect();
    let d: Vec<i64> = gone.iter().map(|g| g.1.1).collect();
    let ours: HashSet<Id> = sqlx::query_scalar!(
        r#"SELECT m.id AS "id: Id" FROM messages m JOIN UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (id, e, d)
             ON m.id = u.id
           WHERE m.edited_at IS NOT DISTINCT FROM to_timestamp(NULLIF(u.e, 0))
             AND m.deleted_at IS NOT DISTINCT FROM to_timestamp(NULLIF(u.d, 0))
           FOR UPDATE OF m"#,
        &ids,
        &e,
        &d,
    )
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .collect();
    release(import, &mut *conn, &ours).await?;
    let mine: Vec<i64> = ours.iter().map(|id| id.get()).collect();
    let mut conversations = sqlx::query_scalar!(
        "DELETE FROM messages WHERE id = ANY($1) RETURNING conversation_id",
        &mine,
    )
    .fetch_all(&mut *conn)
    .await?;
    conversations.sort_unstable();
    conversations.dedup();
    Ok((mine.len() as u64, conversations))
}

/// Lets go of the files of messages that are deleted or removed.
async fn release(
    import: &mut Import<'_>,
    conn: &mut PgConnection,
    messages: &HashSet<Id>,
) -> anyhow::Result<()> {
    if messages.is_empty() {
        return Ok(());
    }
    let ids: Vec<i64> = messages.iter().map(|id| id.get()).collect();
    let media = sqlx::query_scalar!(
        r#"DELETE FROM message_media WHERE message_id = ANY($1) RETURNING media_id AS "id: Id""#,
        &ids,
    )
    .fetch_all(&mut *conn)
    .await?;
    una_media::release_pictures(&mut *conn, &media).await?;
    // And its reactions, saves and mentions, as a deletion here takes them.
    sqlx::query!(
        "DELETE FROM message_reactions WHERE message_id = ANY($1)",
        &ids
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!("DELETE FROM message_saves WHERE message_id = ANY($1)", &ids)
        .execute(&mut *conn)
        .await?;
    sqlx::query!(
        "DELETE FROM message_mentions WHERE message_id = ANY($1)",
        &ids
    )
    .execute(&mut *conn)
    .await?;
    attachments::release_message_files(import, conn, messages).await
}

/// Conversations' last messages and their members' copies made equal to
/// the messages, where they aren't already: as a message sent here leaves
/// them, but for whoever left, whose rows a message doesn't touch.
async fn recount(conn: &mut PgConnection, conversations: &[i64]) -> anyhow::Result<()> {
    if conversations.is_empty() {
        return Ok(());
    }
    sqlx::query!(
        "UPDATE conversations c SET last_message_id = l.id, last_message_at = l.at
         FROM (SELECT x.id AS conv, lm.id, COALESCE(lm.created_at, cc.created_at) AS at
               FROM UNNEST($1::bigint[]) AS x (id) JOIN conversations cc ON cc.id = x.id
               LEFT JOIN LATERAL (SELECT id, created_at FROM messages
                                  WHERE conversation_id = x.id ORDER BY id DESC LIMIT 1) lm ON true) l
         WHERE c.id = l.conv AND (c.last_message_id, c.last_message_at) IS DISTINCT FROM (l.id, l.at)",
        conversations,
    )
    .execute(&mut *conn)
    .await?;
    sqlx::query!(
        "UPDATE conversation_members m SET last_message_at = n.at, last_other_message_id = n.other
         FROM (SELECT k.conversation_id, k.profile_id, c.last_message_at AS at,
                      (SELECT x.id FROM messages x
                       WHERE x.conversation_id = k.conversation_id AND x.author_id IS DISTINCT FROM k.profile_id
                       ORDER BY x.id DESC LIMIT 1) AS other
               FROM conversation_members k JOIN conversations c ON c.id = k.conversation_id
               WHERE k.conversation_id = ANY($1) AND k.left_at IS NULL) n
         WHERE m.conversation_id = n.conversation_id AND m.profile_id = n.profile_id
           AND (m.last_message_at, m.last_other_message_id) IS DISTINCT FROM (n.at, n.other)",
        conversations,
    )
    .execute(conn)
    .await?;
    Ok(())
}

/// How far each member of some conversations had read in UNA.
#[derive(Default)]
struct ReadState {
    conversations: Vec<i64>,
    /// Messenger: a member's first unread message here (by its id); a
    /// member without one has read them all.
    unread: Vec<(i64, i64, i64)>,
    /// Conversations: how many messages after the first a member read.
    read: Vec<(i64, i64, i64)>,
    /// UNA keeps no read state this version reads (a messenger without
    /// `bx_messenger_unread_jots`): it showed nothing unread, so everything
    /// is read.
    unknown: bool,
    /// A digest of UNA's rows of each conversation, by legacy id.
    digests: HashMap<i64, i64>,
}

/// A digest of a conversation's read state, the same on every run: FNV-1a
/// over its rows' numbers, in order.
fn digest(rows: &[[i64; 4]]) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for row in rows {
        for n in row {
            for byte in n.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    hash as i64
}

/// UNA's read state of the conversations the messages are in.
async fn read_state(
    import: &Import<'_>,
    module: Module,
    msgs: &[Msg],
) -> anyhow::Result<ReadState> {
    let mut legacy: Vec<i64> = msgs.iter().map(|m| m.conv_legacy).collect();
    legacy.sort_unstable();
    legacy.dedup();
    read_state_of(import, module, &legacy).await
}

async fn read_state_of(
    import: &Import<'_>,
    module: Module,
    legacy: &[i64],
) -> anyhow::Result<ReadState> {
    let entity = module.conversation();
    let mut state = ReadState {
        conversations: legacy
            .iter()
            .filter_map(|l| import.id(entity, *l))
            .map(Id::get)
            .collect(),
        ..ReadState::default()
    };
    if legacy.is_empty() {
        return Ok(state);
    }
    let placeholders = vec!["?"; legacy.len()].join(", ");
    let sql = match module {
        Module::Messenger => format!(
            "SELECT u.lot_id AS conv, u.user_id AS member, u.first_jot_id AS first, u.unread_count AS n,
                    j.created AS at
             FROM bx_messenger_unread_jots u LEFT JOIN bx_messenger_jots j ON j.id = u.first_jot_id
             WHERE u.lot_id IN ({placeholders})"
        ),
        Module::Convos => format!(
            "SELECT conv_id AS conv, collaborator AS member, MAX(read_comments) AS n
             FROM bx_convos_conv2folder WHERE conv_id IN ({placeholders}) GROUP BY conv_id, collaborator"
        ),
    };
    // Only placeholders are interpolated; the ids are bound.
    let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
    for id in legacy {
        query = query.bind(id);
    }
    let rows = match query.fetch_all(&import.source).await {
        Ok(rows) => rows,
        // No read state (an older messenger, if any, kept it elsewhere):
        // UNA showed nothing unread, and nothing is.
        Err(e) if missing(&e) => {
            state.unknown = true;
            for l in legacy {
                state.digests.insert(*l, digest(&[]));
            }
            return Ok(state);
        }
        Err(e) => return Err(e.into()),
    };
    let mut by_conv: BTreeMap<i64, Vec<[i64; 4]>> =
        legacy.iter().map(|l| (*l, Vec::new())).collect();
    for r in &rows {
        by_conv.entry(int(r, "conv")).or_default().push([
            int(r, "member"),
            int(r, "n"),
            int(r, "first"),
            int(r, "at"),
        ]);
    }
    for (conv, mut rows) in by_conv {
        rows.sort_unstable();
        state.digests.insert(conv, digest(&rows));
    }
    for r in &rows {
        let (Some(conv), Some(member)) = (
            import.id(entity, int(r, "conv")),
            import.id(Entity::Profile, int(r, "member")),
        ) else {
            continue;
        };
        match module {
            Module::Messenger => {
                // A row with nothing unread says everything was read; one
                // naming a jot that is gone, nothing that can be told.
                if int(r, "n") > 0 {
                    let first = if int(r, "at") > 0 {
                        Entity::Jot.id(int(r, "first"), int(r, "at")).get()
                    } else {
                        1
                    };
                    state.unread.push((conv.get(), member.get(), first));
                }
            }
            Module::Convos => {
                let n = int(r, "n");
                if n >= 0 {
                    state.read.push((conv.get(), member.get(), n));
                }
            }
        }
    }
    Ok(state)
}

/// Moves current members' read markers forward to where UNA had them, over
/// the importer's messages alone: never back, and never over a message
/// written here, so what a member read here stays read and what they
/// haven't stays unread.
async fn markers(conn: &mut PgConnection, module: Module, state: &ReadState) -> anyhow::Result<()> {
    if state.conversations.is_empty() {
        return Ok(());
    }
    let entity = module.message().name();
    match module {
        Module::Messenger => {
            let c: Vec<i64> = state.unread.iter().map(|u| u.0).collect();
            let p: Vec<i64> = state.unread.iter().map(|u| u.1).collect();
            let first: Vec<i64> = state.unread.iter().map(|u| u.2).collect();
            sqlx::query!(
                "UPDATE conversation_members m SET last_read_message_id = r.read
                 FROM (SELECT k.conversation_id, k.profile_id,
                              (SELECT x.id FROM messages x
                               WHERE x.conversation_id = k.conversation_id AND (u.first IS NULL OR x.id < u.first)
                                 AND EXISTS (SELECT 1 FROM import_ids i WHERE i.id = x.id AND i.entity = $5)
                               ORDER BY x.id DESC LIMIT 1) AS read
                       FROM conversation_members k
                       LEFT JOIN UNNEST($2::bigint[], $3::bigint[], $4::bigint[]) AS u (c, p, first)
                         ON u.c = k.conversation_id AND u.p = k.profile_id
                       WHERE k.conversation_id = ANY($1) AND k.left_at IS NULL) r
                 WHERE m.conversation_id = r.conversation_id AND m.profile_id = r.profile_id
                   AND r.read > coalesce(m.last_read_message_id, 0)",
                &state.conversations,
                &c,
                &p,
                &first,
                entity,
            )
            .execute(conn)
            .await?;
        }
        Module::Convos => {
            let c: Vec<i64> = state.read.iter().map(|u| u.0).collect();
            let p: Vec<i64> = state.read.iter().map(|u| u.1).collect();
            let n: Vec<i64> = state.read.iter().map(|u| u.2).collect();
            sqlx::query!(
                "UPDATE conversation_members m SET last_read_message_id = r.read
                 FROM (SELECT u.c, u.p, COALESCE(
                              (SELECT x.id FROM messages x
                               WHERE x.conversation_id = u.c
                                 AND EXISTS (SELECT 1 FROM import_ids i WHERE i.id = x.id AND i.entity = $4)
                               ORDER BY x.id OFFSET u.n LIMIT 1),
                              (SELECT x.id FROM messages x
                               WHERE x.conversation_id = u.c
                                 AND EXISTS (SELECT 1 FROM import_ids i WHERE i.id = x.id AND i.entity = $4)
                               ORDER BY x.id DESC LIMIT 1)) AS read
                       FROM UNNEST($1::bigint[], $2::bigint[], $3::bigint[]) AS u (c, p, n)) r
                 WHERE m.conversation_id = r.c AND m.profile_id = r.p AND m.left_at IS NULL
                   AND r.read > coalesce(m.last_read_message_id, 0)",
                &c,
                &p,
                &n,
                entity,
            )
            .execute(conn)
            .await?;
        }
    }
    Ok(())
}

/// Every run: read markers moved to where UNA has them now, for every
/// conversation, a batch at a time.
async fn read_pass(import: &mut Import<'_>, module: Module) -> anyhow::Result<()> {
    let mut legacy: Vec<i64> = import
        .legacy_ids(module.conversation())
        .into_iter()
        .map(|(l, _)| l)
        .collect();
    legacy.sort_unstable();
    let entity = module.conversation();
    for chunk in legacy.chunks(BATCH as usize) {
        let mut state = read_state_of(import, module, chunk).await?;
        // Only conversations whose read state in UNA changed since the
        // markers last followed it, or all of them on a full run.
        let followed: HashMap<i64, i64> = sqlx::query!(
            r#"SELECT legacy_id, (written->>'read')::bigint AS "read?" FROM import_ids
               WHERE entity = $1 AND legacy_id = ANY($2)"#,
            entity.name(),
            chunk,
        )
        .fetch_all(import.state.db().rw())
        .await?
        .into_iter()
        .filter_map(|r| Some((r.legacy_id, r.read?)))
        .collect();
        let changed: Vec<(i64, i64)> = state
            .digests
            .iter()
            .filter(|(legacy, digest)| import.full || followed.get(legacy) != Some(digest))
            .map(|(legacy, digest)| (*legacy, *digest))
            .collect();
        if changed.is_empty() {
            continue;
        }
        if state.unknown {
            for _ in &changed {
                import.report.note(entity.name(), "no_unread_state");
            }
        }
        let ids: HashSet<i64> = changed
            .iter()
            .filter_map(|(legacy, _)| import.id(entity, *legacy))
            .map(Id::get)
            .collect();
        state.conversations.retain(|c| ids.contains(c));
        state.unread.retain(|u| ids.contains(&u.0));
        state.read.retain(|u| ids.contains(&u.0));
        let mut tx = import.state.db().rw().begin().await?;
        markers(&mut tx, module, &state).await?;
        let (legacy, digests): (Vec<i64>, Vec<i64>) = changed.into_iter().unzip();
        sqlx::query!(
            "UPDATE import_ids i SET written = jsonb_set(COALESCE(i.written, '{}'::jsonb), '{read}', to_jsonb(u.read))
             FROM UNNEST($2::bigint[], $3::bigint[]) AS u (legacy, read)
             WHERE i.entity = $1 AND i.legacy_id = u.legacy
               AND (i.written->>'read')::bigint IS DISTINCT FROM u.read",
            entity.name(),
            &legacy,
            &digests,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    Ok(())
}

// ---------------------------------------------------------------------
// What UNA no longer has

/// On a full run: the importer's messages UNA no longer has are removed,
/// where they are as it wrote them; one edited or deleted here stays.
async fn sweep_messages(import: &mut Import<'_>, module: Module) -> anyhow::Result<()> {
    let pool = import.state.db().rw();
    let entity = module.message();
    let name = entity.name();
    let mut after = i64::MIN;
    loop {
        let rows = sqlx::query!(
            "SELECT legacy_id, id, written FROM import_ids
             WHERE entity = $1 AND legacy_id > $2 ORDER BY legacy_id LIMIT $3",
            name,
            after,
            SWEEP,
        )
        .fetch_all(pool)
        .await?;
        let Some(last) = rows.last().map(|r| r.legacy_id) else {
            break;
        };
        after = last;
        let records: Vec<(i64, Id, (i64, i64))> = rows
            .iter()
            .filter_map(|r| {
                Some((
                    r.legacy_id,
                    Id::from_raw(r.id),
                    read_record(r.written.as_ref())?,
                ))
            })
            .collect();
        let there = una_has(import, module, &records).await?;
        let gone: Vec<&(i64, Id, (i64, i64))> =
            records.iter().filter(|r| !there.contains(&r.1)).collect();
        if gone.is_empty() {
            continue;
        }
        let mut tx = pool.begin().await?;
        let ids: Vec<i64> = gone.iter().map(|g| g.1.get()).collect();
        let taking: Vec<(Id, (i64, i64))> = gone.iter().map(|g| (g.1, g.2)).collect();
        hold_conversations(&mut tx, &[], &ids).await?;
        let (removed, conversations) = take_back(import, &mut tx, &taking).await?;
        // Forgotten, those removed and those gone here before.
        let present: HashSet<i64> =
            sqlx::query_scalar!("SELECT id FROM messages WHERE id = ANY($1)", &ids)
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .collect();
        let forgotten: Vec<i64> = gone
            .iter()
            .filter(|g| !present.contains(&g.1.get()))
            .map(|g| g.0)
            .collect();
        sqlx::query!(
            "DELETE FROM import_ids WHERE entity = $1 AND legacy_id = ANY($2)",
            name,
            &forgotten,
        )
        .execute(&mut *tx)
        .await?;
        recount(&mut tx, &conversations).await?;
        // The members' copies follow, as a deletion here leaves them.
        sqlx::query!(
            "UPDATE conversation_members SET xact = pg_current_xact_id()
             WHERE conversation_id = ANY($1) AND left_at IS NULL",
            &conversations,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        import.report.counts(name).removed += removed;
    }
    Ok(())
}

/// The messages among `records` UNA has: a row with the id and the date
/// the message's id was made of (an id alone may be a later row's).
async fn una_has(
    import: &Import<'_>,
    module: Module,
    records: &[(i64, Id, (i64, i64))],
) -> anyhow::Result<HashSet<Id>> {
    let mut there: HashSet<Id> = HashSet::new();
    let (openings, replies): (Vec<i64>, Vec<i64>) = match module {
        Module::Messenger => (Vec::new(), records.iter().map(|r| r.0).collect()),
        Module::Convos => (
            records
                .iter()
                .filter(|r| r.0 >= OPENING)
                .map(|r| r.0 - OPENING)
                .collect(),
            records
                .iter()
                .filter(|r| r.0 < OPENING)
                .map(|r| r.0)
                .collect(),
        ),
    };
    for chunk in replies.chunks(500) {
        let found = match module {
            Module::Messenger => {
                dates(
                    import,
                    "SELECT id, created AS at FROM bx_messenger_jots",
                    chunk,
                )
                .await?
            }
            Module::Convos => {
                dates(
                    import,
                    "SELECT * FROM (SELECT cmt_id AS id, cmt_time AS at FROM bx_convos_cmts) c",
                    chunk,
                )
                .await?
            }
        };
        there.extend(found.into_iter().map(|(id, at)| match module {
            Module::Messenger => Entity::Jot.id(id, at),
            Module::Convos => Entity::ConvoMessage.id_of(0, 2, id, at),
        }));
    }
    for chunk in openings.chunks(500) {
        let found = dates(
            import,
            "SELECT id, added AS at FROM bx_convos_conversations",
            chunk,
        )
        .await?;
        there.extend(
            found
                .into_iter()
                .map(|(id, at)| Entity::ConvoMessage.id_of(1, 2, id, at)),
        );
    }
    Ok(there)
}

/// Every run: the conversations UNA no longer has (see
/// [`drop_conversations`]).
async fn sweep_conversations(
    import: &mut Import<'_>,
    module: Module,
    seen: &HashSet<i64>,
) -> anyhow::Result<()> {
    let gone: Vec<(i64, Id)> = import
        .legacy_ids(module.conversation())
        .into_iter()
        .filter(|(legacy, _)| !seen.contains(legacy))
        .collect();
    drop_conversations(import, module, &gone).await
}

/// Conversations UNA no longer has (`gone`: their legacy ids and the
/// conversations the importer made of them) are removed with their
/// messages, unless someone wrote in one here: that one keeps what was
/// written here and loses the importer's messages that are as it wrote
/// them, and is forgotten, its members' from now on.
async fn drop_conversations(
    import: &mut Import<'_>,
    module: Module,
    gone: &[(i64, Id)],
) -> anyhow::Result<()> {
    let entity = module.conversation();
    let name = entity.name();
    let messages = module.message().name();
    for chunk in gone.chunks(BATCH as usize) {
        let ids: Vec<i64> = chunk.iter().map(|g| g.1.get()).collect();
        let mut tx = import.state.db().rw().begin().await?;
        // Nobody writes in one between the look and its removal.
        hold_conversations(&mut tx, &ids, &[]).await?;
        let kept: Vec<i64> = sqlx::query_scalar!(
            r#"SELECT DISTINCT m.conversation_id AS "id!" FROM messages m
               WHERE m.conversation_id = ANY($1)
                 AND NOT EXISTS (SELECT 1 FROM import_ids i WHERE i.id = m.id AND i.entity = $2)"#,
            &ids,
            messages,
        )
        .fetch_all(&mut *tx)
        .await?;
        let removed: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|id| !kept.contains(id))
            .collect();
        // Of those kept, the importer's messages still as it wrote them.
        let mine: HashSet<Id> = sqlx::query_scalar!(
            r#"SELECT m.id AS "id: Id" FROM messages m JOIN import_ids i ON i.id = m.id AND i.entity = $2
               WHERE m.conversation_id = ANY($1)
                 AND m.edited_at IS NOT DISTINCT FROM to_timestamp(NULLIF((i.written->>0)::bigint, 0))
                 AND m.deleted_at IS NOT DISTINCT FROM to_timestamp(NULLIF((i.written->>1)::bigint, 0))"#,
            &kept,
            messages,
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        let all: HashSet<Id> = sqlx::query_scalar!(
            r#"SELECT id AS "id: Id" FROM messages WHERE conversation_id = ANY($1)"#,
            &removed,
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .chain(mine.iter().copied())
        .collect();
        release(import, &mut tx, &all).await?;
        let all_ids: Vec<i64> = all.iter().map(|id| id.get()).collect();
        sqlx::query!(
            "DELETE FROM import_ids WHERE entity = $1 AND id = ANY($2)",
            messages,
            &all_ids,
        )
        .execute(&mut *tx)
        .await?;
        let mine_ids: Vec<i64> = mine.iter().map(|id| id.get()).collect();
        sqlx::query!("DELETE FROM messages WHERE id = ANY($1)", &mine_ids)
            .execute(&mut *tx)
            .await?;
        recount(&mut tx, &kept).await?;
        let done = sqlx::query_scalar!(
            "DELETE FROM conversations WHERE id = ANY($1) RETURNING id",
            &removed,
        )
        .fetch_all(&mut *tx)
        .await?;
        let legacy: Vec<i64> = chunk.iter().map(|g| g.0).collect();
        import.forget_in(&mut tx, entity, &legacy).await?;
        tx.commit().await?;
        import.report.counts(name).removed += done.len() as u64;
        import.report.counts(module.message().name()).removed += all.len() as u64;
        for _ in 0..kept.len() {
            import.report.note(name, "kept_written_in_una_rs");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: i64 = 1_750_000_000;

    #[test]
    fn a_message_follows_una_until_changed_here() {
        // New.
        assert_eq!(decide(None, None, (0, 0)), Step::Insert);
        // There as UNA has it: a run that stopped wrote it.
        assert_eq!(decide(None, Some((None, None)), (0, 0)), Step::Adopt);
        // As written, and UNA has it so.
        assert_eq!(decide(Some((0, 0)), Some((None, None)), (0, 0)), Step::Same);
        // UNA edited it, then deleted it.
        assert_eq!(
            decide(Some((0, 0)), Some((None, None)), (AT, 0)),
            Step::Update {
                edited: None,
                deleted: None
            }
        );
        assert_eq!(
            decide(Some((AT, 0)), Some((Some(AT * MICROS), None)), (0, AT + 5)),
            Step::Update {
                edited: Some(AT * MICROS),
                deleted: None
            }
        );
        // Edited or deleted here: theirs, whatever UNA does.
        let here = Some((Some(AT * MICROS + 123), None));
        assert_eq!(decide(Some((0, 0)), here, (AT, 0)), Step::Theirs);
        assert_eq!(decide(Some((0, 0)), here, (0, 0)), Step::Theirs);
        let gone_here = Some((None, Some(AT * MICROS + 9)));
        assert_eq!(decide(Some((0, 0)), gone_here, (0, 0)), Step::Theirs);
        // Gone here with its conversation.
        assert_eq!(
            decide(Some((0, 0)), None, (0, 0)),
            Step::Skip("deleted_in_una_rs")
        );
        // Not remembered, and not as UNA has it.
        assert_eq!(decide(None, here, (0, 0)), Step::Skip("changed_in_una_rs"));
    }

    #[test]
    fn mentions_are_read_from_unas_editor() {
        let html = concat!(
            r#"<p>Hi <a class="bx-mention" href="https://site/u/ada" data-denotation-char="@" "#,
            r#"data-value="Ada &amp; Co" data-id="7" data-url="https://site/u/ada">@Ada &amp; Co</a>, "#,
            r#"<a href="https://example.com">a link</a> and "#,
            r#"<a data-id="9" data-value="@Brook" class="ql-x bx-mention">@Brook</a> "#,
            r#"<a class="bx-mention" data-id="7" data-value="Ada">@Ada</a> "#,
            r#"<a class="bx-mention" data-value="Nobody">@Nobody</a></p>"#
        );
        assert_eq!(
            mentions_of(html),
            [(7, "Ada & Co".to_owned()), (9, "Brook".to_owned())]
        );
        assert!(mentions_of("@ada plain text").is_empty());
        // Each is its words, the link to UNA's page gone; other links stay.
        assert_eq!(
            unlink_mentions(html),
            concat!(
                "<p>Hi @Ada &amp; Co, ",
                r#"<a href="https://example.com">a link</a> and "#,
                "@Brook @Ada @Nobody</p>"
            )
        );
        assert_eq!(
            unlink_mentions("<p>a <a class=\"bx-mention\">x"),
            "<p>a <a class=\"bx-mention\">x"
        );
    }

    #[test]
    fn records_read_back() {
        let json = serde_json::json!([AT, 0]);
        assert_eq!(read_record(Some(&json)), Some((AT, 0)));
        assert_eq!(read_record(None), None);
        let record = Record {
            title: Some("Pier".into()),
            members: BTreeMap::from([(
                3,
                Member {
                    muted: true,
                    ..Member::default()
                },
            )]),
            read: Some(-7),
            here: true,
            diverged: true,
        };
        let back: Record = serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap();
        assert_eq!(back, record);
    }
}
