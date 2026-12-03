//! Which node id this process stamps into its ids, and up to when.
//!
//! Two processes that stamp one node id in one millisecond make the same
//! ids, so a process takes a row of `node_claims` and stamps only inside a
//! range of milliseconds the row gives it:
//!
//! - above the **floor**: the reservation the row held when the process
//!   wrote itself in as holder, returned by that same statement;
//! - up to the **ceiling**: a reservation of its own that the database
//!   showed it again in a later statement.
//!
//! While a holder's token is in the row only its own statements change the
//! reservation, and they only raise it; whoever takes the row next reads it
//! under the row's lock. So the next holder's floor is at or above every
//! ceiling the previous one ever had, and the ranges of a node's successive
//! holders don't overlap. Nothing in that compares two clocks, measures a
//! lease or needs a session to stay alive: a clock only chooses which
//! millisecond inside its own range a process uses, and a process frozen for
//! an hour wakes up with the range it had.
//!
//! The ceiling is behind the row on purpose. A reservation is used once a
//! statement sent at least `database.lost_write_margin_ms` after it was
//! acknowledged finds it still there, and the database requests write to
//! shows it too: so a write the database acknowledged and then lost in a
//! crash or a failover was never stamped under, as long as the database
//! loses nothing older than that margin (docs/operations.md, "Node ids").
//! Renewals keep their own pace whatever the margin; each confirms the
//! earlier ones that have become old enough.
//!
//! The database's clock is read for one thing: guessing which holders are
//! gone, so their ids can be taken. A wrong guess costs a live holder its
//! id (its next renewal matches no row and it takes another); it can't make
//! two processes share a range.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, bail};
use futures::future::BoxFuture;
use sqlx::{PgConnection, PgPool};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use una_core::{Clock, Id, IdGenerator, NoId};
use una_db::Db;

/// How often a holder renews. Also how soon it learns its id was taken.
pub const RENEW_EVERY: Duration = Duration::from_secs(2);
/// How far past its clock, and past the margin a reservation waits out
/// before it is used, a holder reserves: about how long the database can be
/// away before ids run out.
pub const AHEAD: Duration = Duration::from_secs(30);
/// A holder that hasn't renewed for this long, by the database's clock,
/// looks gone and its id may be taken. Several renewals, whatever the
/// margin: the pace of renewals doesn't depend on it.
pub const STALE_AFTER: Duration = Duration::from_secs(15);
/// Every round trip gives up after this long, connection included, so a
/// database that stopped answering never stalls the keeper.
const STATEMENT_TIMEOUT: Duration = Duration::from_millis(1_500);
const RETRY: Duration = Duration::from_millis(500);
const NOT_FREE_RETRY: Duration = Duration::from_secs(1);
/// Between any two statements, so nothing the database answers can make
/// the keeper spin.
const MIN_PAUSE: Duration = Duration::from_millis(10);
/// With less than this left of what was reserved, a reservation is
/// confirmed as soon as it has settled rather than at the next renewal.
const SHORT: Duration = Duration::from_secs(15);
/// On top of what a start can need at the worst.
const START_SLACK: Duration = Duration::from_secs(15);
const RELEASE_TIMEOUT: Duration = Duration::from_secs(2);
/// The least that queueing a job or an event waits for a renewal.
const MIN_PATIENCE: Duration = Duration::from_secs(2);
/// Answered statements kept while none can be relied on yet. Reached only
/// when the read-back keeps failing; the oldest are long settled by then.
const MAX_PENDING: usize = 64;
/// The longest a read-back is left waiting for its answer. A pooler with
/// every server connection busy answers late, not never, and a read given
/// up and sent again goes to the back of its queue.
const READ_BACK_PATIENCE: Duration = SHORT;
/// A host's clock this far behind the database server's is worth naming
/// as what a start waits for.
const CLOCK_BEHIND: Duration = Duration::from_secs(1);

/// Where a kernel's node id comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IdSource {
    /// A row of `node_claims`, taken and kept by this process.
    #[default]
    Claimed,
    /// This node id with nothing behind it, for tests: their clocks jump by
    /// days and their databases have one process. Only code can choose it;
    /// no configuration value does.
    Fixed(u16),
}

/// A monotonic reading, for the intervals measured here: how long ago a
/// statement was acknowledged. A clock that stops while the machine is
/// suspended only makes those waits longer.
pub type Ticks = Arc<dyn Fn() -> Duration + Send + Sync>;

/// What one [`Keeper::step`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Took a row. No id is made under it yet.
    Claimed,
    /// No row could be taken: the configured id has a live holder, or
    /// every id has.
    NotFree,
    /// Nothing to send yet: no renewal is due and no acknowledged statement
    /// is old enough to be relied on.
    Settling(Duration),
    /// Renewed. `confirmed`: an earlier reservation was found again, old
    /// enough, and is now the ceiling.
    Renewed { confirmed: bool },
    /// Renewed, but the row wasn't as the last answer left it, or the
    /// request path didn't show it: nothing new is relied on.
    Unconfirmed,
    /// The row has another holder. Nothing more is stamped under this id.
    Lost,
    /// The database didn't answer.
    Failed,
}

#[derive(Debug)]
struct Claim {
    node: u16,
    token: String,
    floor: i64,
    /// The number of this claim's last statement, answered or not.
    round: i32,
    /// The last statement the database answered.
    last: Acked,
    /// Answered statements not relied on yet, oldest first. Each found the
    /// row as the one before it had left it, so a server that has one of
    /// them has all the earlier ones.
    pending: VecDeque<Acked>,
    /// The highest reservation relied on.
    ceiling: Option<i64>,
    granted: bool,
    /// The read-back that hasn't answered yet, if one is on its way.
    reading: Option<Reading>,
}

/// A read of the claim over the request path, on its way. It outlives the
/// step that sent it, so that renewals keep their pace while a busy pooler
/// holds it in its queue.
#[derive(Debug)]
struct Reading {
    /// Read before it was sent. Whatever it shows, it shows of a moment no
    /// earlier than this: it confirms what was acknowledged at least the
    /// margin before, exactly as an answer that came at once would.
    sent: Duration,
    answer: JoinHandle<anyhow::Result<Option<i32>>>,
    give_up: CancellationToken,
}

impl Drop for Reading {
    fn drop(&mut self) {
        // Its connection is the only one of its kind: it isn't left
        // waiting for an answer nobody will read.
        self.give_up.cancel();
    }
}

/// A statement the database answered.
#[derive(Debug, Clone, Copy)]
struct Acked {
    round: i32,
    reserved: i64,
    at: Duration,
}

/// What the request path shows of a claim.
enum Seen {
    Round(i32),
    NoClaim,
    NoAnswer,
    /// Not yet, and the read is still worth waiting for.
    Waiting,
}

/// Takes a node id and keeps its reservation ahead of the clock, one
/// statement per [`step`](Self::step). A server runs it in a task
/// ([`Node`]); tests call `step` themselves.
pub struct Keeper {
    db: Db,
    clock: Arc<dyn Clock>,
    ids: Arc<IdGenerator>,
    wanted: Option<u16>,
    settle: Duration,
    pace: Duration,
    owner: String,
    ticks: Ticks,
    claim: Option<Claim>,
    /// Why there is no id yet, for whoever waits for one.
    status: String,
    failures: u32,
    doubts: u32,
    /// Since when a process that must use its configured id is without it.
    lost_at: Option<Duration>,
}

impl Keeper {
    /// `wanted`: the configured `node_id`, when this process must use that
    /// one. `settle`: `database.lost_write_margin_ms`.
    pub fn new(
        db: Db,
        clock: Arc<dyn Clock>,
        ids: Arc<IdGenerator>,
        wanted: Option<u16>,
        settle: Duration,
    ) -> Self {
        let started = std::time::Instant::now();
        let name = db
            .rw()
            .connect_options()
            .get_application_name()
            .unwrap_or("una")
            .to_owned();
        let owner = match std::env::var("HOSTNAME") {
            Ok(host) if !host.is_empty() => format!("{name} on {host}, pid {}", std::process::id()),
            _ => format!("{name}, pid {}", std::process::id()),
        };
        // Ids come back, after a freeze or a lost id, once a new
        // reservation has settled; waiting less than that is waiting for
        // nothing.
        ids.set_patience(MIN_PATIENCE.max(settle + Duration::from_secs(1)));
        Self {
            db,
            clock,
            ids,
            wanted,
            settle,
            pace: RENEW_EVERY,
            owner,
            ticks: Arc::new(move || started.elapsed()),
            claim: None,
            status: "no node id was taken yet".into(),
            failures: 0,
            doubts: 0,
            lost_at: None,
        }
    }

    /// Replaces the monotonic clock, for tests.
    #[must_use]
    pub fn with_ticks(mut self, ticks: Ticks) -> Self {
        self.ticks = ticks;
        self
    }

    /// Replaces [`RENEW_EVERY`], for tests that must tell a renewal that
    /// was asked for from one that was due anyway.
    #[must_use]
    pub fn with_pace(mut self, pace: Duration) -> Self {
        self.pace = pace;
        self
    }

    /// The node this keeper holds a row for, granted to the generator or not.
    pub fn node(&self) -> Option<u16> {
        self.claim.as_ref().map(|claim| claim.node)
    }

    /// The reservation the row held when this keeper took it.
    pub fn floor_ms(&self) -> Option<i64> {
        self.claim.as_ref().map(|claim| claim.floor)
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    /// The ceiling trails the row by the margin and a renewal, so the
    /// reservation reaches that much further.
    fn ahead_ms(&self) -> i64 {
        millis(AHEAD + self.settle)
    }

    /// The longest a start should take: a configured id whose holder was
    /// killed is free once it looks stale, usable once this clock has
    /// passed what was reserved under it, and relied on a margin later.
    pub fn start_timeout(&self) -> Duration {
        STALE_AFTER + AHEAD + self.settle * 2 + START_SLACK
    }

    /// Whether a process that must use its configured id has been without
    /// it, the database answering, for as long as a start may take. Such a
    /// process would otherwise wait for good: another one has its id.
    pub fn gave_up(&self) -> bool {
        self.wanted.is_some()
            && self.failures == 0
            && self
                .lost_at
                .is_some_and(|at| (self.ticks)().saturating_sub(at) >= self.start_timeout())
    }

    /// Sends at most one statement that changes the row.
    pub async fn step(&mut self) -> Step {
        let step = match self.claim.take() {
            None => self.take().await,
            Some(claim) => self.renew(claim).await,
        };
        match step {
            Step::Failed => self.failures += 1,
            Step::Settling(_) => {}
            Step::Unconfirmed => {
                self.failures = 0;
                self.doubts += 1;
            }
            _ => {
                self.failures = 0;
                self.doubts = 0;
            }
        }
        step
    }

    /// When to step again.
    pub fn again_in(&self, step: Step) -> Duration {
        match step {
            Step::Lost => Duration::ZERO,
            Step::Settling(left) => left,
            Step::NotFree => NOT_FREE_RETRY,
            Step::Failed => RETRY,
            // Whatever it found won't have changed in a moment.
            Step::Unconfirmed => self.next_due().max(RETRY),
            Step::Claimed | Step::Renewed { .. } => self.next_due(),
        }
    }

    fn next_due(&self) -> Duration {
        let Some(claim) = &self.claim else {
            return Duration::ZERO;
        };
        let now = self.clock.now_ms();
        let mut at = claim.last.at + self.pace;
        // No id yet, or few reserved milliseconds left after a freeze or a
        // database that was away: what was acknowledged is confirmed as
        // soon as it has settled.
        let hurry = match claim.ceiling {
            None => true,
            Some(_) => claim.granted && self.runway_ms(now) < millis(SHORT),
        };
        if hurry && let Some(oldest) = claim.pending.front() {
            at = at.min(oldest.at + self.settle);
        }
        let mut wait = at.saturating_sub((self.ticks)());
        if self.outrun(claim) {
            wait = Duration::ZERO;
        }
        if !claim.granted && claim.ceiling.is_some() {
            let behind = u64::try_from(claim.floor - now + 1).unwrap_or(0);
            wait = wait.min(Duration::from_millis(behind));
        }
        wait
    }

    /// Whether the clock has come close to, or passed, even the newest
    /// reservation in the row, as after a freeze: confirming what is
    /// pending wouldn't help, and the sooner a new one is acknowledged the
    /// sooner it has settled.
    fn outrun(&self, claim: &Claim) -> bool {
        claim.last.reserved < self.clock.now_ms() + millis(SHORT)
    }

    fn runway_ms(&self, now: i64) -> i64 {
        self.ids.ceiling_ms().map_or(0, |ceiling| ceiling - now)
    }

    async fn take(&mut self) -> Step {
        // New for every attempt: one that timed out may still commit, and
        // nothing may ever be stamped under a claim whose answer was lost.
        let token = format!("{:032x}", rand::random::<u128>());
        let now = self.clock.now_ms();
        let wanted = self.wanted.map(|node| node as i16);
        let stale = STALE_AFTER.as_secs_f64();
        let (target, holder, owner) = (now + self.ahead_ms(), token.clone(), self.owner.clone());
        // Ids that need no wait on this clock first; among those, one given
        // back before one whose holder vanished.
        let taken = bounded(self.db.direct(), move |conn| {
            Box::pin(async move {
                sqlx::query!(
                    r#"WITH pick AS (
                         SELECT node, reserved_ms FROM node_claims
                         WHERE ($4::smallint IS NULL OR node = $4)
                           AND (holder IS NULL
                                OR renewed_at < clock_timestamp() - make_interval(secs => $5))
                         ORDER BY (reserved_ms >= $3), (holder IS NOT NULL), node
                         LIMIT 1
                         FOR UPDATE SKIP LOCKED
                       )
                       UPDATE node_claims c
                       SET holder = $1, round = 0, floor_ms = pick.reserved_ms,
                           reserved_ms = GREATEST(pick.reserved_ms, $2),
                           renewed_at = clock_timestamp(), owner = $6
                       FROM pick
                       WHERE c.node = pick.node
                       RETURNING c.node, c.floor_ms, c.reserved_ms"#,
                    holder,
                    target,
                    now,
                    wanted,
                    stale,
                    owner,
                )
                .fetch_optional(conn)
                .await
            })
        })
        .await;
        match taken {
            Err(e) => {
                self.status = format!("the database didn't give a node id: {e:#}");
                self.warn_failing(&e);
                Step::Failed
            }
            Ok(None) => {
                self.status = self.why_not_free().await;
                Step::NotFree
            }
            Ok(Some(row)) => {
                let node = row.node as u16;
                self.status = format!("node id {node} is taken; waiting for it to settle");
                debug!(node, floor = row.floor_ms, "took a node id");
                let acked = Acked {
                    round: 0,
                    reserved: row.reserved_ms,
                    // Read after the answer: the wait counts from the
                    // acknowledgement, not from the sending.
                    at: (self.ticks)(),
                };
                self.claim = Some(Claim {
                    node,
                    token,
                    floor: row.floor_ms,
                    round: 0,
                    last: acked,
                    pending: VecDeque::from([acked]),
                    ceiling: None,
                    granted: false,
                    reading: None,
                });
                Step::Claimed
            }
        }
    }

    /// Starts making ids once a reservation is relied on and this clock has
    /// passed the floor. Waiting rather than stamping ahead of the clock
    /// keeps ids in time order.
    fn grant_if_due(&mut self, claim: &mut Claim) {
        let Some(ceiling) = claim.ceiling.filter(|_| !claim.granted) else {
            return;
        };
        let now = self.clock.now_ms();
        if now > claim.floor && ceiling > claim.floor {
            self.ids.grant(claim.node, claim.floor, ceiling);
            claim.granted = true;
            self.lost_at = None;
            self.status = format!("issuing ids under node id {}", claim.node);
            info!(node = claim.node, "issuing ids under this node id");
        } else {
            self.status = format!(
                "this host's clock is {} ms behind ids already issued under node id {}",
                claim.floor - now,
                claim.node
            );
        }
    }

    async fn renew(&mut self, mut claim: Claim) -> Step {
        self.grant_if_due(&mut claim);
        // Read before the statement is sent: what it confirms was
        // acknowledged at least the margin before the sending.
        let now = (self.ticks)();
        let due = claim.last.at + self.pace;
        let settles = claim.pending.front().map(|oldest| oldest.at + self.settle);
        if now < due && settles.is_none_or(|at| now < at) && !self.outrun(&claim) {
            let next = settles.map_or(due, |at| at.min(due));
            self.claim = Some(claim);
            return Step::Settling(next - now);
        }
        // Used up even if the statement fails: it may still commit, and a
        // number sent twice couldn't tell "already applied" from "taken".
        claim.round += 1;
        let target = self.clock.now_ms().max(self.ids.last_ms()) + self.ahead_ms();
        let (node, token, round) = (claim.node as i16, claim.token.clone(), claim.round);
        let renewed = bounded(self.db.direct(), move |conn| {
            Box::pin(async move {
                sqlx::query!(
                    r#"WITH old AS (
                         SELECT round, reserved_ms FROM node_claims
                         WHERE node = $1 AND holder = $2 AND round < $3
                         FOR UPDATE
                       )
                       UPDATE node_claims c
                       SET round = $3, reserved_ms = GREATEST(old.reserved_ms, $4),
                           renewed_at = clock_timestamp()
                       FROM old
                       WHERE c.node = $1
                       RETURNING old.round AS "old_round!", old.reserved_ms AS "old_reserved!",
                                 c.reserved_ms"#,
                    node,
                    token,
                    round,
                    target,
                )
                .fetch_optional(conn)
                .await
            })
        })
        .await;
        let row = match renewed {
            Err(e) => {
                self.warn_failing(&e);
                self.claim = Some(claim);
                return Step::Failed;
            }
            Ok(None) => return self.lose(&claim),
            Ok(Some(row)) => row,
        };
        // The row as this statement found it is the one the last answered
        // statement left, so this server's history holds every pending
        // statement. Otherwise a statement was lost, or one that got no
        // answer went in between: none of them is known to be there.
        let intact = row.old_round == claim.last.round && row.old_reserved >= claim.last.reserved;
        if !intact {
            debug!(
                node = claim.node,
                found = row.old_round,
                left = claim.last.round,
                "the node id's row isn't as the last answer left it"
            );
            claim.pending.clear();
            // Sent while the row was something else.
            claim.reading = None;
        }
        let (confirmed, doubted) = self.confirm(&mut claim, intact, now).await;
        self.answered(claim, row.reserved_ms, confirmed, doubted)
            .await
    }

    /// Lets go of a claim another process took.
    fn lose(&mut self, claim: &Claim) -> Step {
        // Promptness only: what was granted stays this claim's own
        // range, which the new holder starts above.
        if claim.granted {
            self.ids.revoke();
        }
        warn!(
            node = claim.node,
            "another process took this node id; taking another"
        );
        self.status = format!("node id {} was taken by another process", claim.node);
        if self.wanted.is_some() && self.lost_at.is_none() {
            self.lost_at = Some((self.ticks)());
        }
        Step::Lost
    }

    /// Relies on the pending statements the request path shows, raising
    /// the claim's ceiling: the reservation confirmed, if any, and whether
    /// this step leaves the claim in doubt. `intact` is whether the row was
    /// as the last answered statement left it.
    async fn confirm(
        &mut self,
        claim: &mut Claim,
        intact: bool,
        now: Duration,
    ) -> (Option<i64>, bool) {
        let settle = self.settle;
        let old_enough = |acked: &Acked| acked.at + settle <= now;
        let mut doubted = !intact;
        let mut confirmed = None;
        if claim.pending.front().is_some_and(old_enough) {
            // A read sent at an earlier step, and answered only now, shows
            // the row as of no earlier than its own sending: what was old
            // enough then, not what has become so since.
            let (seen, sent) = self.requests_see(claim, now).await;
            let shown = |acked: &Acked| acked.at + settle <= sent;
            // A statement the request path shows brings all the pending
            // ones before it, as above.
            match seen {
                Seen::Round(seen) => {
                    while let Some(acked) = claim.pending.front().copied()
                        && shown(&acked)
                        && acked.round <= seen
                    {
                        confirmed = Some(acked.reserved);
                        claim.pending.pop_front();
                    }
                    if confirmed.is_none() && claim.pending.front().is_some_and(shown) {
                        self.warn_unseen(claim, Some(seen));
                    }
                }
                Seen::NoClaim => self.warn_unseen(claim, None),
                Seen::NoAnswer | Seen::Waiting => {}
            }
            doubted = confirmed.is_none();
        }
        if let Some(reserved) = confirmed {
            let ceiling = claim.ceiling.map_or(reserved, |known| known.max(reserved));
            claim.ceiling = Some(ceiling);
            if claim.granted {
                self.ids.raise(claim.node, ceiling);
            }
        }
        (confirmed, doubted)
    }

    /// Records the answer to this step's statement and what it leaves the
    /// claim relying on.
    async fn answered(
        &mut self,
        mut claim: Claim,
        reserved: i64,
        confirmed: Option<i64>,
        doubted: bool,
    ) -> Step {
        claim.last = Acked {
            round: claim.round,
            reserved,
            at: (self.ticks)(),
        };
        if claim.pending.len() >= MAX_PENDING {
            claim.pending.pop_front();
        }
        claim.pending.push_back(claim.last);
        self.grant_if_due(&mut claim);
        if !claim.granted
            && claim.ceiling.is_some()
            && let Some(why) = self.clock_behind_database(&claim).await
        {
            self.status = why;
        }
        self.claim = Some(claim);
        if doubted {
            Step::Unconfirmed
        } else {
            Step::Renewed {
                confirmed: confirmed.is_some(),
            }
        }
    }

    /// The round of this claim that the database requests write to shows,
    /// and when the read that says so was sent.
    /// The keeper's statements go past the pooler; if they reach a server
    /// requests no longer do, its answers say nothing about where ids are
    /// stored. Asked over a connection requests never take, so a busy
    /// request pool doesn't hold reservations up.
    ///
    /// A step waits [`STATEMENT_TIMEOUT`] for the answer, as for any other.
    /// A read that hasn't answered by then stays on its way while it is
    /// [worth waiting for](Self::worth_waiting), and a later step takes its
    /// answer: behind a pooler in transaction mode it queues for the server
    /// connections requests use, and giving it up would only send the next
    /// one to the back of that queue.
    async fn requests_see(&self, claim: &mut Claim, now: Duration) -> (Seen, Duration) {
        let mut reading = claim.reading.take().unwrap_or_else(|| {
            let give_up = CancellationToken::new();
            let answer = tokio::spawn(read_back(
                self.db.aside().clone(),
                claim.node as i16,
                claim.token.clone(),
                give_up.clone(),
            ));
            Reading {
                sent: now,
                answer,
                give_up,
            }
        });
        let sent = reading.sent;
        let failed = match tokio::time::timeout(STATEMENT_TIMEOUT, &mut reading.answer).await {
            Ok(Ok(Ok(Some(round)))) => return (Seen::Round(round), sent),
            Ok(Ok(Ok(None))) => return (Seen::NoClaim, sent),
            Ok(Ok(Err(e))) => e,
            Ok(Err(e)) => anyhow::Error::new(e).context("the read-back stopped"),
            Err(_) if self.worth_waiting(claim, sent) => {
                claim.reading = Some(reading);
                return (Seen::Waiting, sent);
            }
            Err(_) => anyhow::anyhow!("the database didn't answer in time"),
        };
        if self.doubts.is_multiple_of(20) {
            warn!(
                error = format!("{failed:#}"),
                "couldn't read the node id reservation back over database.url; not using it yet"
            );
        }
        (Seen::NoAnswer, sent)
    }

    /// Whether a read-back sent at `sent` and not answered yet is left on
    /// its way. It gates only raising the ceiling, so while plenty of what
    /// was reserved is left a late answer costs nothing; with little left
    /// (or after [`READ_BACK_PATIENCE`]) it is more likely a connection
    /// that died than a queue, and a new one is tried each time, as before.
    fn worth_waiting(&self, claim: &Claim, sent: Duration) -> bool {
        (self.ticks)().saturating_sub(sent) < READ_BACK_PATIENCE
            && (!claim.granted || self.runway_ms(self.clock.now_ms()) >= millis(SHORT))
    }

    /// Says so when what a claim waits for is this host's clock being
    /// behind the database server's: a reservation is written from a
    /// holder's clock, or from the database's by the migration that made
    /// the row, and no id is made before this clock has passed it. Without
    /// this the wait reads as ids "from the future", which names nothing an
    /// operator can fix.
    async fn clock_behind_database(&self, claim: &Claim) -> Option<String> {
        let database = bounded(self.db.direct(), |conn| {
            Box::pin(async move {
                sqlx::query_scalar!(
                    r#"SELECT (extract(epoch FROM clock_timestamp()) * 1000)::bigint AS "now!""#
                )
                .fetch_one(conn)
                .await
            })
        })
        .await
        .ok()?;
        // Read after the answer, so the round trip makes it look less
        // behind, never more.
        let now = self.clock.now_ms();
        let behind = database - now;
        (behind >= millis(CLOCK_BEHIND) && claim.floor >= now).then(|| {
            format!(
                "this host's clock is {} s behind the database server's, and node id {} is \
                 reserved for another {} s of this host's time; no id is made before that. \
                 Correct this host's clock (or the database server's)",
                behind / 1_000,
                claim.node,
                (claim.floor - now) / 1_000 + 1,
            )
        })
    }

    fn warn_unseen(&self, claim: &Claim, seen: Option<i32>) {
        // Once, then every twentieth time it is found so.
        if self.doubts.is_multiple_of(20) {
            warn!(
                node = claim.node,
                round = claim.round,
                ?seen,
                "database.url doesn't show the node id reservation that database.direct_url \
                 acknowledged; not using it"
            );
        }
    }

    async fn why_not_free(&self) -> String {
        let Some(node) = self.wanted else {
            return "no node id is free: all 480 are held by running processes".into();
        };
        let wanted = node as i16;
        let holder = bounded(self.db.direct(), move |conn| {
            Box::pin(async move {
                sqlx::query!(
                    r#"SELECT owner,
                              EXTRACT(EPOCH FROM clock_timestamp() - renewed_at)::float8 AS "ago!"
                       FROM node_claims WHERE node = $1"#,
                    wanted,
                )
                .fetch_optional(conn)
                .await
            })
        })
        .await;
        match holder {
            Ok(Some(row)) => format!(
                "node_id {node} is held by `{}`, which renewed it {:.0} s ago; \
                 unset node_id to take a free one",
                row.owner.trim(),
                row.ago
            ),
            _ => format!("node_id {node} is held by another process"),
        }
    }

    fn warn_failing(&self, error: &anyhow::Error) {
        // Once per outage, then about every ten seconds.
        if self.failures.is_multiple_of(20) {
            warn!(
                error = format!("{error:#}"),
                // Where database.direct_url points: after a failover it
                // has to follow the primary as database.url does.
                host = self.db.direct().connect_options().get_host(),
                reserved_ms = self.runway_ms(self.clock.now_ms()).max(0),
                "can't renew the node id reservation; ids keep coming while it lasts"
            );
        }
    }

    /// Stops the generator for good and gives the id back, lowering the
    /// reservation to the last millisecond used so that whoever starts next
    /// doesn't wait for one nobody will use.
    pub async fn release(mut self) {
        let last = self.ids.seal();
        let Some(claim) = self.claim.take() else {
            return;
        };
        let (node, token) = (claim.node as i16, claim.token);
        // The database keeps it above what this claim found, whatever it is
        // sent; the token keeps it off a row someone else has taken.
        let released = bounded(self.db.direct(), move |conn| {
            Box::pin(async move {
                sqlx::query!(
                    "UPDATE node_claims
                     SET holder = NULL, reserved_ms = GREATEST(floor_ms, LEAST(reserved_ms, $3))
                     WHERE node = $1 AND holder = $2",
                    node,
                    token,
                    last,
                )
                .execute(conn)
                .await
            })
        });
        match tokio::time::timeout(RELEASE_TIMEOUT, released).await {
            Ok(Ok(_)) => debug!(node = claim.node, "gave the node id back"),
            Ok(Err(e)) => warn!(
                node = claim.node,
                error = format!("{e:#}"),
                "couldn't give the node id back; it frees itself in a moment"
            ),
            Err(_) => warn!(
                node = claim.node,
                "couldn't give the node id back in time; it frees itself in a moment"
            ),
        }
    }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

/// One statement on a connection of `pool`, given up after
/// [`STATEMENT_TIMEOUT`]. A connection that didn't answer is closed, not
/// put back: its statement may still be running.
async fn bounded<T, F>(pool: &PgPool, run: F) -> anyhow::Result<T>
where
    F: for<'c> FnOnce(&'c mut PgConnection) -> BoxFuture<'c, sqlx::Result<T>>,
{
    let mut conn = tokio::time::timeout(STATEMENT_TIMEOUT, pool.acquire())
        .await
        .context("no database connection in time")??;
    match tokio::time::timeout(STATEMENT_TIMEOUT, run(&mut conn)).await {
        Ok(result) => Ok(result?),
        Err(_) => {
            drop(conn.detach());
            bail!("the database didn't answer in time")
        }
    }
}

/// One read of a claim's round over `pool`, for as long as the answer
/// takes or until `give_up`. A connection given up on is closed, not put
/// back: its statement may still be running.
async fn read_back(
    pool: PgPool,
    node: i16,
    token: String,
    give_up: CancellationToken,
) -> anyhow::Result<Option<i32>> {
    let mut conn = tokio::select! {
        conn = pool.acquire() => conn.context("no database connection")?,
        () = give_up.cancelled() => bail!("no database connection in time"),
    };
    let seen = {
        let read = sqlx::query_scalar!(
            "SELECT round FROM node_claims WHERE node = $1 AND holder = $2",
            node,
            token,
        )
        .fetch_optional(&mut *conn);
        tokio::select! {
            seen = read => Some(seen),
            () = give_up.cancelled() => None,
        }
    };
    match seen {
        Some(seen) => Ok(seen?),
        None => {
            drop(conn.detach());
            bail!("the database didn't answer in time")
        }
    }
}

/// A running [`Keeper`]. It renews until [`release`](Self::release), and
/// deliberately knows nothing of the process's shutdown signal: work that
/// is still draining needs ids.
pub struct Node {
    stop: CancellationToken,
    task: Mutex<Option<JoinHandle<Keeper>>>,
    status: watch::Receiver<String>,
    ids: Arc<IdGenerator>,
    start_timeout: Duration,
    gave_up: CancellationToken,
}

impl Node {
    pub fn spawn(keeper: Keeper) -> Self {
        let stop = CancellationToken::new();
        let gave_up = CancellationToken::new();
        let nudge = Arc::new(Notify::new());
        let ids = keeper.ids.clone();
        let start_timeout = keeper.start_timeout();
        // The generator found the clock past its ceiling, as after a
        // freeze: the keeper's timer hasn't seen that time pass.
        ids.on_short({
            let nudge = nudge.clone();
            move || nudge.notify_one()
        });
        let (status_tx, status) = watch::channel(keeper.status.clone());
        let task = tokio::spawn(run(keeper, stop.clone(), nudge, status_tx, gave_up.clone()));
        Self {
            stop,
            task: Mutex::new(Some(task)),
            status,
            ids,
            start_timeout,
            gave_up,
        }
    }

    /// Waits until ids can be made. Fails, saying what stood in the way,
    /// when that takes longer than a start should.
    pub async fn ready(&self) -> anyhow::Result<()> {
        self.ready_within(self.start_timeout).await
    }

    /// [`ready`](Self::ready) with another limit. A claim that made no id
    /// in time is given back.
    pub async fn ready_within(&self, limit: Duration) -> anyhow::Result<()> {
        let mut status = self.status.clone();
        let granted = async {
            while self.ids.node().is_none() {
                if status.changed().await.is_err() {
                    break;
                }
            }
        };
        if tokio::time::timeout(limit, granted).await.is_err() {
            let reason = self.status.borrow().clone();
            self.release().await;
            bail!("no node id after {} s: {reason}", limit.as_secs());
        }
        Ok(())
    }

    /// Cancelled when the process must use its configured `node_id`, lost
    /// it to another process and didn't get it back in the time a start is
    /// given. The process should stop, as it would have refused to start.
    pub fn gave_up(&self) -> CancellationToken {
        self.gave_up.clone()
    }

    /// Why there is no id, or that there is one.
    pub fn status(&self) -> String {
        self.status.borrow().clone()
    }

    /// Stops renewing and gives the id back. No id is made afterwards.
    pub async fn release(&self) {
        let task = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(task) = task else {
            return;
        };
        self.stop.cancel();
        if let Ok(keeper) = task.await {
            keeper.release().await;
        }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        // Not released: the row stops being renewed and is taken once it
        // looks stale, above everything stamped under it.
        if let Some(task) = self.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            task.abort();
        }
    }
}

async fn run(
    mut keeper: Keeper,
    stop: CancellationToken,
    nudge: Arc<Notify>,
    status: watch::Sender<String>,
    gave_up: CancellationToken,
) -> Keeper {
    loop {
        let step = keeper.step().await;
        status.send_replace(keeper.status.clone());
        if keeper.gave_up() {
            gave_up.cancel();
        }
        let pause = keeper.again_in(step).max(MIN_PAUSE);
        // Only a renewal that went well is worth sending sooner for being
        // needed: a database that is away or disagrees isn't asked more
        // often, and nothing settles faster.
        let nudgeable = matches!(step, Step::Renewed { .. });
        tokio::select! {
            () = tokio::time::sleep(pause) => {}
            () = nudge.notified(), if nudgeable => {
                tokio::select! {
                    () = tokio::time::sleep(MIN_PAUSE) => {}
                    () = stop.cancelled() => return keeper,
                }
            }
            () = stop.cancelled() => return keeper,
        }
    }
}

/// An id for work nobody would retry soon (queueing a job, recording an
/// event): when the reserved milliseconds are used up it waits for the
/// renewal that is already on its way, for as long as one can take
/// ([`IdGenerator::patience`]), then fails like any other.
pub(crate) async fn patient_id(ids: &IdGenerator) -> Result<Id, NoId> {
    let started = tokio::time::Instant::now();
    loop {
        match ids.next_id() {
            Err(NoId::Exhausted | NoId::NoNode) if started.elapsed() < ids.patience() => {
                tokio::time::sleep(MIN_PAUSE).await;
            }
            other => return other,
        }
    }
}
