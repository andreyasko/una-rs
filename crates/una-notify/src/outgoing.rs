//! What a kind about no content says about its notifications as they go
//! out by email or push.
//!
//! A notification about content is worded from the item's card and links to
//! its page; one about a profile from that profile. A kind about neither (a
//! private conversation, which isn't content) installs a [`Describer`] in
//! [`Describers`] with `Registrar::install`, and una-notify asks it whenever
//! an email or a push of the kind is made, so what goes out is what is
//! there then: an edit or a deletion in the meantime is respected, and
//! nothing private is kept in the notification or in a job.
//!
//! Such a kind's notifications are *standing*: never shown in the app (a
//! kind with a describer can't offer that channel), one per recipient and
//! `group_key` for as long as what it's about is unseen.
//!
//! - **Delivery** bumps the one row and queues nothing more than is queued
//!   already: no delivery record is kept per event (the row's `last_event`
//!   makes a repeat a no-op) and blocks aren't checked, so the module that
//!   delivers picks the recipients, and its describer words only what each
//!   may get.
//! - **It ends** when its module says it was seen ([`crate::forget`]) or
//!   its describer says [`Said::Done`], and is deleted then. Emailing it
//!   doesn't close it, as it closes other notifications the app doesn't
//!   show.
//! - **Nothing is announced twice.** A [`Wording::mark`] says how far it
//!   announces (the newest message's id); each channel keeps the mark it
//!   went out through, and goes out again only for a greater one.
//! - **Quiet times** ([`Timing`]) hold a channel back after it went out,
//!   until what it announced has been seen ([`Wording::seen`]) or the time
//!   is over; a push also waits a delay after the first event of a burst.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use futures::future::BoxFuture;
use serde_json::Value;
use una_core::Id;
use una_kernel::AppState;

/// One notification of the describer's kind, waiting to go out.
#[derive(Debug, Clone)]
pub struct Waiting {
    /// The latest event's actor.
    pub actor_id: Option<Id>,
    /// Events coalesced into it.
    pub actors: i32,
    /// The latest event's `data`, of the kind's declared type.
    pub data: Value,
}

/// How a notification is worded and where it leads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Wording {
    /// Under the app's address, as `/posts/1`: the email's link and the
    /// push's `path`.
    pub path: String,
    /// Arguments of the kind's catalog strings, over the ones every kind
    /// has (`actor`, `others`, `count`, `title`; `link` and `site` are
    /// always una-notify's). A kind may add its own, such as `excerpt`. An
    /// empty `actor` or `title` leaves the default.
    pub args: BTreeMap<String, String>,
    /// How far this announces: a number that only grows with what's new
    /// (the newest message's id). A channel that went out through a mark
    /// goes out again only for a greater one.
    pub mark: Option<i64>,
    /// How far the recipient has seen, on the same scale. A channel whose
    /// last announcement is within it is no longer held back by its quiet
    /// time.
    pub seen: Option<i64>,
}

/// What a describer says of one notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Said {
    /// It goes out, worded so.
    Send(Wording),
    /// Not now, though it may later: the recipient muted what it's about.
    /// The notification is kept.
    Wait,
    /// There's nothing left to say: everything was seen or is gone, or the
    /// recipient is. The notification is deleted.
    Done,
}

/// When a kind's notifications go out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Timing {
    /// How long a push waits after the first event of a burst; whatever
    /// comes meanwhile goes out with it. Zero pushes each event at once.
    pub push_delay: Duration,
    /// After a push of a notification, how long more events in it go
    /// without another, unless what was pushed has been seen. Zero pushes
    /// every burst.
    pub push_quiet: Duration,
    /// The same for email, after the hold every notification email waits.
    pub email_quiet: Duration,
}

/// How an email of several of a kind's notifications, and nothing else, is
/// worded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Digest {
    /// The catalog keys' stem: `<template>.subject`, `<template>.body` and
    /// `<template>.action`, given `{count}`, `{link}` and `{site}`.
    pub template: &'static str,
    /// Where its button leads, under the app's address.
    pub path: &'static str,
}

/// Words a kind's notifications at send time; see the module's notes.
pub trait Describer: Send + Sync + 'static {
    /// The kind it answers for, as declared with `Registrar::notification`.
    fn kind(&self) -> &'static str;

    /// When the kind's notifications go out. Pushes at once and every
    /// event, emails every hold, by default.
    fn timing(&self, _state: &AppState) -> Timing {
        Timing::default()
    }

    /// What to say of each of `rows`, for `recipient`, in `locale`, in the
    /// order given. Called once for all of a recipient's waiting rows of
    /// the kind, so read what they name in a fixed number of queries.
    fn describe<'a>(
        &'a self,
        state: &'a AppState,
        recipient: Id,
        rows: &'a [Waiting],
        locale: &'a str,
    ) -> BoxFuture<'a, anyhow::Result<Vec<Said>>>;

    /// How an email of several of its notifications alone is worded;
    /// without it, as any several notifications are.
    fn digest(&self) -> Option<Digest> {
        None
    }

    /// What the kind adds to the badge every push carries, for all the
    /// profiles of `recipient`'s account: what the app's list of
    /// notifications doesn't count (conversations with unread messages).
    /// One cheap query.
    fn badge<'a>(
        &'a self,
        _state: &'a AppState,
        _recipient: Id,
    ) -> BoxFuture<'a, anyhow::Result<i64>> {
        Box::pin(async { Ok(0) })
    }
}

/// The installed describers, by kind.
#[derive(Default)]
pub struct Describers(RwLock<HashMap<&'static str, Arc<dyn Describer>>>);

impl Describers {
    pub fn install(&self, describer: Arc<dyn Describer>) {
        self.0
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(describer.kind(), describer);
    }

    pub(crate) fn get(&self, kind: &str) -> Option<Arc<dyn Describer>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(kind)
            .cloned()
    }

    /// Whether `kind`'s notifications are standing ones.
    pub(crate) fn has(&self, kind: &str) -> bool {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(kind)
    }

    pub(crate) fn all(&self) -> Vec<Arc<dyn Describer>> {
        self.0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect()
    }

    /// The kinds with a describer.
    pub(crate) fn kinds(&self) -> Vec<String> {
        let mut kinds: Vec<String> = self
            .0
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .map(|k| (*k).to_owned())
            .collect();
        kinds.sort_unstable();
        kinds
    }

    /// When `kind`'s notifications go out: its describer's say, else at
    /// once.
    pub(crate) fn timing(&self, state: &AppState, kind: &str) -> Timing {
        self.get(kind).map(|d| d.timing(state)).unwrap_or_default()
    }
}

/// Whether a channel that last went out through `announced` is free of its
/// quiet time because the recipient has seen that far.
pub(crate) fn seen_through(seen: Option<i64>, announced: Option<i64>) -> bool {
    matches!((seen, announced), (Some(seen), Some(announced)) if seen >= announced)
}

/// `text` on one line, cut at a word to at most `chars` characters with an
/// ellipsis when it's longer.
pub fn excerpt(text: &str, chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= chars {
        return text;
    }
    let mut cut: String = text.chars().take(chars).collect();
    if let Some(at) = cut.rfind(' ') {
        cut.truncate(at);
    }
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::{excerpt, seen_through};

    #[test]
    fn excerpts_are_one_line_cut_at_a_word() {
        assert_eq!(excerpt("  a\n b  ", 10), "a b");
        assert_eq!(excerpt("one two three", 9), "one two…");
        assert_eq!(excerpt("abcdefghij", 4), "abcd…");
    }

    #[test]
    fn a_quiet_time_ends_once_what_was_announced_is_seen() {
        assert!(seen_through(Some(5), Some(5)));
        assert!(seen_through(Some(6), Some(5)));
        assert!(!seen_through(Some(4), Some(5)));
        assert!(!seen_through(None, Some(5)));
        assert!(!seen_through(Some(5), None));
    }
}
