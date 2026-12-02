//! The outbox: writes kept before their first try and sent in order, each
//! with the `Idempotency-Key` it was queued with (docs/sync-design.md,
//! "Writing", and section 3's "Writing"; docs/web-offline.md, "The outbox").
//!
//! - Nothing answered (status 0), 5xx, 429, and 409 `idempotency_in_progress`
//!   are tried again with the same key, after the server's `Retry-After` or a
//!   wait that doubles from a second to five minutes.
//! - 401, and 403 `csrf_failed` (the session cookie is another session's now):
//!   the session ended. The write waits for sign-in instead of being dropped,
//!   and so do the writes after it, to keep their order. Neither ran.
//! - Any other refusal is kept, with its status and `code`, for the host to
//!   show and roll back; it is never sent again and holds nothing up.
//! - A write to a slot (an item's reaction) replaces the one waiting there,
//!   if that one was never tried; the replacement has its own key, since the
//!   server refuses one key with another body.
//! - A write still unsent after a week is kept as `expired`, to show as not
//!   sent; it is sent again only when the host asks ([`SyncCore::resend`]).
//! - **A key protects a resend only where the server keeps it**: una-rs keeps
//!   a key a week, for the account that sent it, bound to the profile it
//!   acted as (crates/una-kernel/src/idempotency.rs). The host names whose
//!   keys it sends with (`session` in the calls: the account and the profile,
//!   the same in every session of theirs). A write that may have run (tried,
//!   and no answer said it didn't: nothing answered, a gateway's 502 or 504,
//!   a host stopped while it was out, a 409 still running) is sent again by
//!   itself only as the same account and profile it was first tried as, and
//!   within [`KEY_KEPT`] of that try: after a new sign-in too, and days
//!   later. Otherwise it is kept as `unsure`, for the person to send again or
//!   not: sent by itself it could be done twice. So is one the server says
//!   was sent as another profile (422 `idempotency_key_other_profile`).
//!
//! The write being sent is the core's in memory ([`SyncCore::next_write`]):
//! taking it is written with the transaction before (the enqueue, the last
//! write's settle) where the host asks for both at once
//! ([`SyncCore::enqueue_then_next`], [`SyncCore::settle_then_next`]), so a
//! write sent at once costs two commits, not three. A row whose try was
//! written and that has no answer is one a stopped host left out: it is sent
//! again with its key.

use serde::{Deserialize, Serialize};

use crate::store::{Store, Write, WriteState};
use crate::{Error, Result, SyncCore};

const SECOND: i64 = 1_000;
const MAX_WAIT: i64 = 300 * SECOND;
pub(crate) const WEEK: i64 = 7 * 24 * 3600 * SECOND;
/// How long after its first try a write that may have run is sent again by itself: under the week una-rs keeps a
/// key (`http.idempotency_key_days`, never less), with an hour to spare for clocks. A write is `expired` a week
/// after it was made, so one tried at once turns `unsure` an hour before that.
pub const KEY_KEPT: i64 = WEEK - 3600 * SECOND;
/// The most a write's body and what the host keeps to draw it may be, together, in bytes.
pub const MAX_WRITE: usize = 256 * 1024;

/// A write as the host queues it.
#[derive(Debug, Clone, Deserialize)]
pub struct NewWrite {
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub slot: Option<String>,
    /// A fresh key from the host's random source (`crypto.randomUUID()`, `UUID()`).
    pub key: String,
    /// What the host keeps to draw the write while it waits (JSON); the core never reads it.
    #[serde(default)]
    pub meta: Option<String>,
}

/// How a send went.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Outcome {
    /// The HTTP status; 0 when nothing answered.
    pub status: u16,
    /// `Retry-After`, in seconds.
    #[serde(default)]
    pub retry_after: Option<u32>,
    /// The problem document's `code`.
    #[serde(default)]
    pub code: Option<String>,
}

/// What became of a write after an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Settled {
    /// Done, and out of the outbox.
    Sent,
    /// Tried again at `at`.
    Retry {
        at: i64,
    },
    WaitingSignIn,
    Refused {
        status: u16,
        code: Option<String>,
    },
    /// The server has the key from a try as another profile: it may have run as that one. Kept as `unsure`.
    Unsure,
}

/// The server's answer to a key first sent as another profile of the account.
const OTHER_PROFILE: &str = "idempotency_key_other_profile";

/// Writes that are never queued, as `send` sends them without a key: sign-in and the routes marked
/// `x-una-secret` (web/src/app/send.ts's `UNKEYED`).
pub fn is_unkeyed(path: &str) -> bool {
    if path.starts_with("/auth/") || path.starts_with("/me/2fa/") {
        return true;
    }
    if matches!(
        path,
        "/me/confirm" | "/me/password" | "/me/email" | "/me/delete"
    ) {
        return true;
    }
    let segments = |rest: &str| rest.split('/').map(str::to_owned).collect::<Vec<_>>();
    if let Some(rest) = path.strip_prefix("/admin/agents/") {
        let rest = segments(rest);
        return match rest.as_slice() {
            [first] => first == "providers",
            [first, second] => first == "providers" || second == "webhook-key",
            _ => false,
        };
    }
    if let Some(rest) = path.strip_prefix("/groups/") {
        return matches!(segments(rest).as_slice(), [_, last] if last == "invite-links");
    }
    false
}

fn backoff(attempts: u32) -> i64 {
    let n = attempts.saturating_sub(1).min(16);
    (SECOND << n).min(MAX_WAIT)
}

/// Whether the last try may have run on the server: tried, and no answer said it didn't.
fn may_have_run(w: &Write) -> bool {
    if w.attempts == 0 {
        return false;
    }
    match w.status {
        // Taken and never settled: the host stopped while it was out.
        None => true,
        Some(0 | 502 | 504) => true,
        Some(409) => w.code.as_deref() == Some("idempotency_in_progress"),
        _ => false,
    }
}

/// States a write is kept in to show, never sent by itself, holding nothing up.
fn shown_only(state: WriteState) -> bool {
    matches!(
        state,
        WriteState::Refused | WriteState::Unsure | WriteState::Expired | WriteState::Void
    )
}

impl<S: Store> SyncCore<S> {
    /// Queues a write; answers it as kept, with its `seq`. A key already queued answers that write, so a host
    /// that asks twice (a tab that heard no answer) keeps one.
    pub fn enqueue(&mut self, new: NewWrite, now: i64) -> Result<Write> {
        Ok(self.enqueue_then_next(new, now, None)?.0)
    }

    /// [`SyncCore::enqueue`], and with `session` (whose keys the host sends with now, as it names them: the
    /// account and profile), the next write to send in the same transaction: the one just queued, when nothing is
    /// ahead of it.
    pub fn enqueue_then_next(
        &mut self,
        new: NewWrite,
        now: i64,
        session: Option<&str>,
    ) -> Result<(Write, Option<Write>)> {
        if is_unkeyed(&new.path) {
            return Err(Error::Unkeyed(new.path));
        }
        let size =
            new.body.as_ref().map_or(0, String::len) + new.meta.as_ref().map_or(0, String::len);
        if size > MAX_WRITE {
            return Err(Error::Write(format!("{size} bytes, over {MAX_WRITE}")));
        }
        if new.key.is_empty()
            || new.key.len() > 255
            || !new.key.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(Error::Write(
                "its key is not 1 to 255 visible ASCII characters".into(),
            ));
        }
        let in_flight = self.in_flight;
        self.tx(move |core| {
            let writes = core.store.writes()?;
            if let Some(kept) = writes.iter().find(|w| w.key == new.key) {
                let next = match session {
                    Some(session) => core.take(now, session)?,
                    None => None,
                };
                return Ok((kept.clone(), next));
            }
            if let Some(slot) = &new.slot {
                for w in &writes {
                    if w.slot.as_ref() == Some(slot)
                        && w.state == WriteState::Pending
                        && w.attempts == 0
                        && Some(w.seq) != in_flight
                    {
                        core.store.delete_write(w.seq)?;
                    }
                }
            }
            let mut write = Write {
                about: crate::about(&new.path),
                seq: 0,
                key: new.key,
                method: new.method,
                path: new.path,
                body: new.body,
                slot: new.slot,
                meta: new.meta,
                state: WriteState::Pending,
                attempts: 0,
                next_at: now,
                created_at: now,
                status: None,
                code: None,
                session: None,
                tried_at: None,
            };
            write.seq = core.store.put_write(&write)?;
            let next = match session {
                Some(session) => core.take(now, session)?,
                None => None,
            };
            Ok((write, next))
        })
    }

    /// The next write to send as `session` (the host's name for whose keys it sends with: the account and the
    /// profile, the same in every session of theirs), now out, or none: the first that isn't only shown goes
    /// first, and nothing goes while it waits (for its time, for sign-in, or for an answer). Writes older than a
    /// week are kept as `expired`; one that may have run and whose key no longer protects it (first tried as
    /// another, or over [`KEY_KEPT`] ago), as `unsure`.
    pub fn next_write(&mut self, now: i64, session: &str) -> Result<Option<Write>> {
        if self.in_flight.is_some() {
            return Ok(None);
        }
        self.tx(|core| core.take(now, session))
    }

    /// Takes the next write, inside a transaction.
    fn take(&mut self, now: i64, session: &str) -> Result<Option<Write>> {
        if self.in_flight.is_some() {
            return Ok(None);
        }
        for mut w in self.store.writes()? {
            if shown_only(w.state) {
                continue;
            }
            if now - w.created_at > WEEK {
                w.state = WriteState::Expired;
                self.store.put_write(&w)?;
                continue;
            }
            if w.state != WriteState::Pending || w.next_at > now {
                return Ok(None);
            }
            // `tried_at` is the first try as `session`: the server's record of the key is no older.
            let same = w.session.as_deref() == Some(session);
            let fresh_key = w.tried_at.is_some_and(|at| now - at <= KEY_KEPT);
            if may_have_run(&w) && !(same && fresh_key) {
                w.state = WriteState::Unsure;
                self.store.put_write(&w)?;
                continue;
            }
            if !same {
                w.session = Some(session.to_owned());
                w.tried_at = Some(now);
            }
            w.attempts += 1;
            w.status = None;
            w.code = None;
            self.store.put_write(&w)?;
            self.in_flight = Some(w.seq);
            return Ok(Some(w));
        }
        Ok(None)
    }

    /// When the next write may go, if one waits for time alone: the host's timer.
    pub fn next_due(&mut self) -> Result<Option<i64>> {
        if self.in_flight.is_some() {
            return Ok(None);
        }
        for w in self.store.writes()? {
            match w.state {
                s if shown_only(s) => continue,
                WriteState::Pending => return Ok(Some(w.next_at)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Says how a write's send went.
    pub fn settle(&mut self, seq: i64, outcome: Outcome, now: i64) -> Result<Settled> {
        self.tx(|core| core.settle_in(seq, outcome, now))
    }

    /// [`SyncCore::settle`], and the next write to send in `session`, in one transaction.
    pub fn settle_then_next(
        &mut self,
        seq: i64,
        outcome: Outcome,
        now: i64,
        session: &str,
    ) -> Result<(Settled, Option<Write>)> {
        self.tx(|core| {
            let settled = core.settle_in(seq, outcome, now)?;
            Ok((settled, core.take(now, session)?))
        })
    }

    fn settle_in(&mut self, seq: i64, outcome: Outcome, now: i64) -> Result<Settled> {
        if self.in_flight == Some(seq) {
            self.in_flight = None;
        }
        let mut w = self
            .store
            .writes()?
            .into_iter()
            .find(|w| w.seq == seq)
            .ok_or(Error::NoWrite(seq))?;
        let status = outcome.status;
        w.status = Some(status);
        w.code = outcome.code.clone();
        let code = outcome.code.as_deref();
        let again = status == 0
            || status == 429
            || status >= 500
            || (status == 409 && code == Some("idempotency_in_progress"));
        let settled = if (200..300).contains(&status) {
            self.store.delete_write(seq)?;
            return Ok(Settled::Sent);
        } else if status == 422 && code == Some(OTHER_PROFILE) {
            // Sent before as another profile: it may have run as that one, and this key won't say.
            w.state = WriteState::Unsure;
            Settled::Unsure
        } else if status == 401 || (status == 403 && code == Some("csrf_failed")) {
            w.state = WriteState::WaitingSignIn;
            Settled::WaitingSignIn
        } else if again {
            let asked = i64::from(outcome.retry_after.unwrap_or(0)) * SECOND;
            w.state = WriteState::Pending;
            w.next_at = now + asked.max(backoff(w.attempts));
            Settled::Retry { at: w.next_at }
        } else {
            w.state = WriteState::Refused;
            Settled::Refused {
                status,
                code: outcome.code,
            }
        };
        self.store.put_write(&w)?;
        Ok(settled)
    }

    /// Someone signed in again as the same profile: what waited for it may go now, and a write that may have run
    /// goes again by itself too while its key is kept ([`SyncCore::next_write`]).
    pub fn signed_in(&mut self, now: i64) -> Result<()> {
        self.tx(|core| {
            for mut w in core.store.writes()? {
                if w.state == WriteState::WaitingSignIn {
                    w.state = WriteState::Pending;
                    w.next_at = now;
                    core.store.put_write(&w)?;
                }
            }
            Ok(())
        })
    }

    /// The device is online again, or the socket opened: what waits for time alone may go now.
    pub fn online(&mut self, now: i64) -> Result<()> {
        self.tx(|core| {
            for mut w in core.store.writes()? {
                if w.state == WriteState::Pending && w.next_at > now {
                    w.next_at = now;
                    core.store.put_write(&w)?;
                }
            }
            Ok(())
        })
    }

    /// The outbox as it is, to show.
    pub fn writes(&mut self) -> Result<Vec<Write>> {
        self.store.writes()
    }

    /// Makes void every write about `id` that hasn't gone out: waiting, for its time or for sign-in. The one being
    /// sent settles as the server answers it, and a refused, unsure or expired one stays as it is. Answers their
    /// `seq`s. Inside the transaction that applies the tombstone.
    pub(crate) fn void_about(&mut self, id: &str) -> Result<Vec<i64>> {
        let mut void = Vec::new();
        for mut w in self.store.writes()? {
            if w.about.as_deref() != Some(id)
                || Some(w.seq) == self.in_flight
                || !matches!(w.state, WriteState::Pending | WriteState::WaitingSignIn)
            {
                continue;
            }
            w.state = WriteState::Void;
            self.store.put_write(&w)?;
            void.push(w.seq);
        }
        Ok(void)
    }

    /// The write being sent, if one is out.
    pub fn in_flight(&self) -> Option<i64> {
        self.in_flight
    }

    /// Takes a write out of the outbox: a refused, unsure, expired or void one out of view, or a waiting one the person
    /// no longer wants sent. Answers false for the write being sent, which stays: it may land.
    pub fn dismiss(&mut self, seq: i64) -> Result<bool> {
        if self.in_flight == Some(seq) {
            return Ok(false);
        }
        self.tx(|core| core.store.delete_write(seq))?;
        Ok(true)
    }

    /// Sends an `unsure` or `expired` write again, as the person asked: from now, as if never tried, with its
    /// key. Answers false for a write in another state.
    pub fn resend(&mut self, seq: i64, now: i64) -> Result<bool> {
        self.tx(|core| {
            let Some(mut w) = core.store.writes()?.into_iter().find(|w| w.seq == seq) else {
                return Err(Error::NoWrite(seq));
            };
            if !matches!(w.state, WriteState::Unsure | WriteState::Expired) {
                return Ok(false);
            }
            w.state = WriteState::Pending;
            w.attempts = 0;
            w.status = None;
            w.code = None;
            w.session = None;
            w.tried_at = None;
            w.next_at = now;
            w.created_at = now;
            core.store.put_write(&w)?;
            Ok(true)
        })
    }
}
