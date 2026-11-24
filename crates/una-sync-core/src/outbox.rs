//! The outbox: writes kept before their first try and sent in order, each
//! with the `Idempotency-Key` it was queued with (docs/sync-design.md,
//! "Writing", and section 3's "Writing"; docs/review.md's stage 5).
//!
//! - Nothing answered (status 0), 5xx, 429, and 409 `idempotency_in_progress`
//!   are tried again with the same key, after the server's `Retry-After` or a
//!   wait that doubles from a second to five minutes.
//! - 401: the session ended. The write waits for sign-in instead of being
//!   dropped, and so do the writes after it, to keep their order.
//! - Any other refusal is kept, with its status and `code`, for the host to
//!   show and roll back; it is never sent again and holds nothing up.
//! - A write to a slot (an item's reaction) replaces the one waiting there,
//!   if that one was never sent; the replacement has its own key, since the
//!   server refuses one key with another body.
//! - A write still waiting after a week is dropped.

use serde::{Deserialize, Serialize};

use crate::store::{Store, Write, WriteState};
use crate::{Error, Result, SyncCore};

const SECOND: i64 = 1_000;
const MAX_WAIT: i64 = 300 * SECOND;
pub(crate) const WEEK: i64 = 7 * 24 * 3600 * SECOND;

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
}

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

impl<S: Store> SyncCore<S> {
    /// Queues a write; answers it as kept, with its `seq`.
    pub fn enqueue(&mut self, new: NewWrite, now: i64) -> Result<Write> {
        if is_unkeyed(&new.path) {
            return Err(Error::Unkeyed(new.path));
        }
        self.tx(|core| {
            if let Some(slot) = &new.slot {
                for w in core.store.writes()? {
                    if w.slot.as_ref() == Some(slot)
                        && w.state == WriteState::Pending
                        && w.attempts == 0
                    {
                        core.store.delete_write(w.seq)?;
                    }
                }
            }
            let mut write = Write {
                seq: 0,
                key: new.key,
                method: new.method,
                path: new.path,
                body: new.body,
                slot: new.slot,
                state: WriteState::Pending,
                attempts: 0,
                next_at: now,
                created_at: now,
                status: None,
                code: None,
            };
            write.seq = core.store.put_write(&write)?;
            Ok(write)
        })
    }

    /// The next write to send, now in flight, or none: the first that isn't refused goes first, and nothing
    /// goes while it waits (for its time, for sign-in, or for an answer). Drops writes older than a week.
    pub fn next_write(&mut self, now: i64) -> Result<Option<Write>> {
        self.tx(|core| {
            for mut w in core.store.writes()? {
                if w.state == WriteState::Refused {
                    continue;
                }
                if now - w.created_at > WEEK {
                    core.store.delete_write(w.seq)?;
                    continue;
                }
                if w.state != WriteState::Pending || w.next_at > now {
                    return Ok(None);
                }
                w.state = WriteState::InFlight;
                w.attempts += 1;
                core.store.put_write(&w)?;
                return Ok(Some(w));
            }
            Ok(None)
        })
    }

    /// When the next write may go, if one waits for time alone: the host's timer.
    pub fn next_due(&mut self) -> Result<Option<i64>> {
        for w in self.store.writes()? {
            match w.state {
                WriteState::Refused => continue,
                WriteState::Pending => return Ok(Some(w.next_at)),
                _ => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Says how a write's send went.
    pub fn settle(&mut self, seq: i64, outcome: Outcome, now: i64) -> Result<Settled> {
        self.tx(|core| {
            let mut w = core
                .store
                .writes()?
                .into_iter()
                .find(|w| w.seq == seq)
                .ok_or(Error::NoWrite(seq))?;
            let status = outcome.status;
            w.status = Some(status);
            w.code = outcome.code.clone();
            let again = status == 0
                || status == 429
                || status >= 500
                || (status == 409 && outcome.code.as_deref() == Some("idempotency_in_progress"));
            let settled = if (200..300).contains(&status) {
                core.store.delete_write(seq)?;
                return Ok(Settled::Sent);
            } else if status == 401 {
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
            core.store.put_write(&w)?;
            Ok(settled)
        })
    }

    /// Someone signed in again (as the same profile): what waited for it may go now.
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

    /// Takes a refused write out of view.
    pub fn dismiss(&mut self, seq: i64) -> Result<()> {
        self.tx(|core| core.store.delete_write(seq))
    }
}
