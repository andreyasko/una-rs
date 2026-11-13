//! No two processes ever stamp the same node id into the same millisecond.
//!
//! Each "process" here is a generator with its own clock and a keeper that
//! is stepped by hand, all against one database. Nothing waits for real
//! time to pass except the two tests that watch a running kernel's keeper,
//! and those poll with a generous deadline.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{TimeZone, Utc};
use sqlx::postgres::PgPoolOptions;
use sqlx::{ConnectOptions, PgPool};
use tokio_util::sync::CancellationToken;
use una_core::{Clock, Id, IdGenerator, ManualClock, NoId};
use una_db::Db;
use una_kernel::node::{AHEAD, Keeper, Node, RENEW_EVERY, STALE_AFTER, Step};
use una_kernel::{Config, IdSource, Kernel, KernelOptions, Registry, Roles};

/// Where every row's reservation starts in these tests: far from the
/// machine's own time, so nothing here depends on it.
const BASE: i64 = 1_900_000_000_000;
const AHEAD_MS: i64 = AHEAD.as_millis() as i64;

async fn reset(pool: &PgPool) {
    sqlx::query("UPDATE node_claims SET reserved_ms = $1")
        .bind(BASE)
        .execute(pool)
        .await
        .unwrap();
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Row {
    node: i16,
    holder: Option<String>,
    round: i32,
    floor_ms: i64,
    reserved_ms: i64,
    renewed_at: String,
}

async fn row(pool: &PgPool, node: u16) -> Row {
    sqlx::query_as(
        "SELECT node, holder, round, floor_ms, reserved_ms, renewed_at::text AS renewed_at
         FROM node_claims WHERE node = $1",
    )
    .bind(node as i16)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// What the database's clock would say of a holder that vanished.
async fn stale(pool: &PgPool, node: u16) {
    sqlx::query("UPDATE node_claims SET renewed_at = now() - interval '1 hour' WHERE node = $1")
        .bind(node as i16)
        .execute(pool)
        .await
        .unwrap();
}

/// A process: a generator, the clock of its host, and its keeper.
struct Proc {
    clock: Arc<ManualClock>,
    ids: Arc<IdGenerator>,
    keeper: Keeper,
}

impl Proc {
    fn new(pool: &PgPool, clock_ms: i64, wanted: Option<u16>) -> Self {
        Self::settling(pool, clock_ms, wanted, 0, Arc::new(AtomicU64::new(0)))
    }

    /// With `database.lost_write_margin_ms` and a monotonic clock that
    /// moves only when `ticks` is changed.
    fn settling(
        pool: &PgPool,
        clock_ms: i64,
        wanted: Option<u16>,
        settle_ms: u64,
        ticks: Arc<AtomicU64>,
    ) -> Self {
        Self::on(
            Db::from_pool(pool.clone()),
            clock_ms,
            wanted,
            settle_ms,
            ticks,
        )
    }

    fn on(
        db: Db,
        clock_ms: i64,
        wanted: Option<u16>,
        settle_ms: u64,
        ticks: Arc<AtomicU64>,
    ) -> Self {
        let clock = Arc::new(ManualClock::new(
            Utc.timestamp_millis_opt(clock_ms).unwrap(),
        ));
        let ids = Arc::new(IdGenerator::unclaimed(clock.clone()));
        let keeper = Keeper::new(
            db,
            clock.clone(),
            ids.clone(),
            wanted,
            Duration::from_millis(settle_ms),
        )
        .with_ticks(Arc::new(move || {
            Duration::from_millis(ticks.load(Ordering::Relaxed))
        }));
        Self { clock, ids, keeper }
    }

    fn set(&self, unix_ms: i64) {
        self.clock.set(Utc.timestamp_millis_opt(unix_ms).unwrap());
    }

    /// Steps until ids can be made.
    async fn start(&mut self) -> u16 {
        for _ in 0..4 {
            self.keeper.step().await;
            if let Some(node) = self.ids.node() {
                return node;
            }
        }
        panic!("no node id: {}", self.keeper.status());
    }

    /// Makes ids until `count` are made or the generator refuses.
    fn make(&self, count: usize) -> (Vec<Id>, Option<NoId>) {
        let mut made = Vec::new();
        for _ in 0..count {
            match self.ids.next_id() {
                Ok(id) => made.push(id),
                Err(e) => return (made, Some(e)),
            }
        }
        (made, None)
    }
}

fn ms_of(ids: &[Id]) -> (i64, i64) {
    let ms = ids.iter().map(|id| id.timestamp_ms());
    (ms.clone().min().unwrap(), ms.max().unwrap())
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn processes_starting_together_take_different_ids(pool: PgPool) {
    reset(&pool).await;
    let mut procs: Vec<Proc> = (0..6)
        .map(|_| Proc::new(&pool, BASE + 1_000, None))
        .collect();
    let steps = futures::future::join_all(procs.iter_mut().map(|p| p.keeper.step())).await;
    assert!(steps.iter().all(|step| *step == Step::Claimed), "{steps:?}");
    let mut nodes = Vec::new();
    for proc in &mut procs {
        nodes.push(proc.start().await);
    }
    nodes.sort_unstable();
    // The lowest free ones, and nobody's twice.
    assert_eq!(nodes, [0, 1, 2, 3, 4, 5]);
}

/// The rule itself, with every clock against it: the taker's clock is
/// far behind the holder's, and the holder is frozen and comes back an
/// hour later still believing the id is its own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_taker_starts_above_everything_a_frozen_holder_can_stamp(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 100_000, None);
    assert_eq!(a.start().await, 0);
    let (early, _) = a.make(10);
    assert_eq!(ms_of(&early), (BASE + 100_000, BASE + 100_000));

    // A stops answering; by the database's clock it looks gone.
    stale(&pool, 0).await;
    let mut b = Proc::new(&pool, BASE + 1_000, Some(0));
    assert_eq!(b.keeper.step().await, Step::Claimed);
    let floor = b.keeper.floor_ms().unwrap();
    assert_eq!(floor, BASE + 100_000 + AHEAD_MS, "what A had reserved");
    assert_eq!(a.ids.ceiling_ms(), Some(floor));

    // B's clock is behind ids A may have made: it makes none yet.
    assert_eq!(b.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(b.ids.next_id(), Err(NoId::NoNode));
    assert!(
        b.keeper.status().contains("behind"),
        "{}",
        b.keeper.status()
    );

    // A wakes up an hour later and goes on, its keeper not yet having run.
    a.set(BASE + 3_700_000);
    let (late, refused) = a.make(10_000);
    assert_eq!(refused, Some(NoId::Exhausted));
    assert_eq!(late.len(), 4096, "one millisecond's worth, then nothing");
    assert_eq!(ms_of(&late), (floor, floor), "never past what it reserved");

    // B issues once its own clock has passed the floor, not a tick sooner.
    b.set(floor);
    b.keeper.step().await;
    assert_eq!(b.ids.next_id(), Err(NoId::NoNode));
    b.set(floor + 1);
    b.keeper.step().await;
    let (after, _) = b.make(10);
    assert_eq!(after[0].node(), 0);
    assert_eq!(ms_of(&after), (floor + 1, floor + 1));

    // A's keeper finds the id gone and takes another without a restart.
    assert_eq!(a.keeper.step().await, Step::Lost);
    assert_eq!(a.ids.next_id(), Err(NoId::NoNode));
    assert_eq!(a.start().await, 1);
    let all: HashSet<Id> = early
        .iter()
        .chain(&late)
        .chain(&after)
        .chain(&a.make(10).0)
        .copied()
        .collect();
    assert_eq!(all.len(), 10 + 4096 + 10 + 10);
}

/// A holder whose clock ran ahead leaves ids "from the future" behind.
/// The next holder of that id doesn't reuse their milliseconds, and a
/// process free to choose takes an id it needn't wait for.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_clock_that_ran_ahead_is_waited_out_or_avoided(pool: PgPool) {
    reset(&pool).await;
    let day = 86_400_000;
    let mut a = Proc::new(&pool, BASE + day, None);
    assert_eq!(a.start().await, 0);
    let (made, _) = a.make(5);
    a.keeper.release().await;
    let released = row(&pool, 0).await;
    assert_eq!(released.holder, None);
    assert_eq!(released.reserved_ms, BASE + day, "the last one used");

    let mut pinned = Proc::new(&pool, BASE + 1_000, Some(0));
    pinned.keeper.step().await;
    pinned.keeper.step().await;
    assert_eq!(pinned.ids.node(), None);
    assert_eq!(pinned.keeper.floor_ms(), Some(BASE + day));
    pinned.set(BASE + day + 1);
    assert_eq!(pinned.start().await, 0);
    assert!(pinned.make(1).0[0] > made[4]);
    pinned.keeper.release().await;

    // Free to choose, it takes the lowest id whose reservation its clock
    // has passed.
    let mut free = Proc::new(&pool, BASE + 1_000, None);
    assert_eq!(free.start().await, 1);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_clean_stop_lets_the_next_start_at_once(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 5_000, None);
    assert_eq!(a.start().await, 0);
    let (made, _) = a.make(3);
    let a_ids = a.ids.clone();
    a.keeper.release().await;
    assert_eq!(a_ids.next_id(), Err(NoId::Stopped));
    let released = row(&pool, 0).await;
    assert_eq!(
        (released.holder, released.reserved_ms),
        (None, BASE + 5_000)
    );

    // On another host whose clock is a little behind: the same
    // millisecond is not used again, the next one is.
    let mut b = Proc::new(&pool, BASE + 5_000, None);
    b.keeper.step().await;
    b.keeper.step().await;
    assert_eq!(b.keeper.node(), Some(1), "an id it needn't wait for");
    b.keeper.release().await;

    let mut c = Proc::new(&pool, BASE + 5_000, Some(0));
    c.keeper.step().await;
    c.keeper.step().await;
    assert_eq!(c.ids.node(), None);
    c.set(BASE + 5_001);
    assert_eq!(c.start().await, 0);
    let (next, _) = c.make(1);
    assert!(next[0] > made[2]);
    assert_eq!(next[0].timestamp_ms(), BASE + 5_001);
}

/// A process stopped before it issued anything, on an id it took from a
/// holder that is still alive, must not lower what that holder reserved;
/// and a holder that lost its id can't release the new holder's row.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_release_touches_only_its_own_claim_and_never_lowers_its_floor(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 50_000, None);
    assert_eq!(a.start().await, 0);
    let a_ceiling = a.ids.ceiling_ms().unwrap();

    stale(&pool, 0).await;
    let mut b = Proc::new(&pool, BASE + 1_000, Some(0));
    assert_eq!(b.keeper.step().await, Step::Claimed);
    // B is stopped while it waits; it never made an id (last used: none).
    b.keeper.release().await;
    let after_b = row(&pool, 0).await;
    assert_eq!(after_b.holder, None);
    assert!(after_b.reserved_ms >= a_ceiling, "{after_b:?}");

    let mut c = Proc::new(&pool, BASE + 1_000, Some(0));
    assert_eq!(c.keeper.step().await, Step::Claimed);
    assert!(c.keeper.floor_ms().unwrap() >= a_ceiling);
    let held_by_c = row(&pool, 0).await;

    // A, which lost the id two holders ago, stops.
    let (made, _) = a.make(5);
    assert!(ms_of(&made).1 <= a_ceiling);
    a.keeper.release().await;
    assert_eq!(row(&pool, 0).await, held_by_c, "not A's row to release");
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_holder_whose_token_is_gone_stops_and_takes_another_id(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 1_000, None);
    assert_eq!(a.start().await, 0);
    sqlx::query("UPDATE node_claims SET holder = 'someone-else', renewed_at = clock_timestamp() WHERE node = 0")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(a.keeper.step().await, Step::Lost);
    assert_eq!(a.ids.node(), None);
    assert_eq!(a.again_now(Step::Lost), Duration::ZERO);
    assert_eq!(a.start().await, 1);

    // With a configured id there is no other to take: it says who has it.
    let mut pinned = Proc::new(&pool, BASE + 1_000, Some(0));
    assert_eq!(pinned.keeper.step().await, Step::NotFree);
    assert_eq!(pinned.ids.next_id(), Err(NoId::NoNode));
    assert!(
        pinned.keeper.status().contains("node_id 0 is held by"),
        "{}",
        pinned.keeper.status()
    );
    stale(&pool, 0).await;
    assert_eq!(pinned.keeper.step().await, Step::Claimed);
}

impl Proc {
    fn again_now(&self, step: Step) -> Duration {
        self.keeper.again_in(step)
    }
}

/// The database away for longer than the reservation: ids come from the
/// last reserved millisecond, then calls fail one by one, and the first
/// renewals after it is back bring ids back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_used_up_reservation_refuses_then_recovers(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 1_000, None);
    assert_eq!(a.start().await, 0);
    let ceiling = a.ids.ceiling_ms().unwrap();
    assert_eq!(ceiling, BASE + 1_000 + AHEAD_MS);

    a.set(BASE + 600_000);
    let (made, refused) = a.make(5_000);
    assert_eq!((made.len(), refused), (4096, Some(NoId::Exhausted)));
    assert_eq!(ms_of(&made), (ceiling, ceiling));

    // The first renewal confirms the one before it, which is as old; a
    // short pause is asked for and the second brings the ceiling forward.
    let step = a.keeper.step().await;
    assert_eq!(step, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.next_id(), Err(NoId::Exhausted));
    assert_eq!(a.again_now(step), Duration::ZERO);
    a.keeper.step().await;
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 600_000 + AHEAD_MS));
    let id = a.ids.next_id().unwrap();
    assert_eq!((id.timestamp_ms(), id.node()), (BASE + 600_000, 0));
    assert!(id > made[4095]);
}

/// With `lost_write_margin_ms`, nothing is stamped under a reservation
/// until a statement sent that long after its acknowledgement finds it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reservation_is_used_only_once_it_has_settled(pool: PgPool) {
    reset(&pool).await;
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::settling(&pool, BASE + 1_000, None, 1_000, ticks.clone());
    assert_eq!(a.keeper.step().await, Step::Claimed);
    let claimed = row(&pool, 0).await;

    ticks.store(999, Ordering::Relaxed);
    assert_eq!(
        a.keeper.step().await,
        Step::Settling(Duration::from_millis(1))
    );
    assert_eq!(row(&pool, 0).await, claimed, "nothing was sent");
    assert_eq!(a.ids.next_id(), Err(NoId::NoNode));

    ticks.store(1_000, Ordering::Relaxed);
    a.set(BASE + 2_000);
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    // The ceiling is the claim's reservation, a second old, and not the
    // one just written. Both reach the margin further than without one.
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 1_000 + AHEAD_MS + 1_000));
    assert_eq!(
        row(&pool, 0).await.reserved_ms,
        BASE + 2_000 + AHEAD_MS + 1_000
    );
    assert_eq!(
        a.keeper.step().await,
        Step::Settling(Duration::from_millis(1_000))
    );
}

/// A failover that loses the newest acknowledged writes: the keeper finds
/// a row older than its last answer and doesn't use what was lost.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reservation_the_database_lost_is_never_stamped_under(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 1_000, None);
    assert_eq!(a.start().await, 0);
    let before = row(&pool, 0).await;
    a.set(BASE + 20_000);
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    let lost = row(&pool, 0).await;
    assert_eq!(lost.reserved_ms, BASE + 20_000 + AHEAD_MS);

    // The standby that takes over never got that renewal.
    restore(&pool, &before).await;
    a.set(BASE + 21_000);
    assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    assert!(
        a.ids.ceiling_ms().unwrap() < lost.reserved_ms,
        "the lost reservation is not the ceiling"
    );
    assert!(a.ids.ceiling_ms().unwrap() <= before.reserved_ms);
    // What is in the surviving history is used as usual.
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 21_000 + AHEAD_MS));

    // And a claim that was lost outright never issues anything.
    let untouched = row(&pool, 1).await;
    let ticks = Arc::new(AtomicU64::new(0));
    let mut b = Proc::settling(&pool, BASE + 1_000, None, 1_000, ticks.clone());
    assert_eq!(b.keeper.step().await, Step::Claimed);
    assert_eq!(b.keeper.node(), Some(1));
    restore(&pool, &untouched).await;
    ticks.store(1_000, Ordering::Relaxed);
    assert_eq!(b.keeper.step().await, Step::Lost);
    assert_eq!(b.ids.next_id(), Err(NoId::NoNode));
}

async fn restore(pool: &PgPool, to: &Row) {
    sqlx::query(
        "UPDATE node_claims SET holder = $2, round = $3, floor_ms = $4, reserved_ms = $5,
                renewed_at = $6::timestamptz
         WHERE node = $1",
    )
    .bind(to.node)
    .bind(&to.holder)
    .bind(to.round)
    .bind(to.floor_ms)
    .bind(to.reserved_ms)
    .bind(&to.renewed_at)
    .execute(pool)
    .await
    .unwrap();
}

/// A small deterministic generator, so a failing run can be repeated.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Every id anyone made. No id twice, no millisecond of a node stamped
/// by two generators, and the rule that makes both so: everything stamped
/// under one claim of a node is above that claim's floor, and at or below
/// the floor of every later claim of the node.
#[derive(Default)]
struct Ledger {
    ids: HashSet<Id>,
    stamped: HashMap<(u16, i64), usize>,
    /// By node, generator and the claim's floor: the first and last
    /// millisecond stamped under that claim.
    claims: HashMap<(u16, usize, i64), (i64, i64)>,
}

impl Ledger {
    fn record(&mut self, owner: usize, proc: &Proc, made: &[Id], at: &str) {
        for id in made {
            let (node, ms) = (id.node(), id.timestamp_ms());
            assert!(self.ids.insert(*id), "{at}: {id:?} twice");
            let by = *self.stamped.entry((node, ms)).or_insert(owner);
            assert_eq!(
                by, owner,
                "{at}: node {node} at {ms} stamped by two processes"
            );
            assert_eq!(
                proc.keeper.node(),
                Some(node),
                "{at}: an id under a node not held"
            );
            let floor = proc.keeper.floor_ms().unwrap();
            assert!(ms > floor, "{at}: {ms} is not above the floor {floor}");
            let range = self.claims.entry((node, owner, floor)).or_insert((ms, ms));
            *range = (range.0.min(ms), range.1.max(ms));
        }
    }

    fn check_ranges(&self, at: &str) {
        for ((node, owner, floor), (_, last)) in &self.claims {
            for ((other_node, other, other_floor), (_, other_last)) in &self.claims {
                if node != other_node || (owner, floor) == (other, other_floor) {
                    continue;
                }
                assert!(
                    last <= other_floor || other_last <= floor,
                    "{at}: node {node} was stamped up to {last} by process {owner} (floor \
                     {floor}) and up to {other_last} by process {other} (floor {other_floor})"
                );
            }
        }
    }
}

/// How many node ids the simulated processes fight over.
const CONTESTED: i16 = 3;
const SETTLE_MS: u64 = 1_000;

struct Sim {
    pool: PgPool,
    rng: Rng,
    ticks: Arc<AtomicU64>,
    /// Live processes with the number that tells their generators apart.
    procs: Vec<(usize, Proc)>,
    /// Generators whose process "crashed": frozen threads that may wake up
    /// and stamp at any later time.
    zombies: Vec<(usize, Proc)>,
    born: usize,
    /// The contested rows after every write, with when it was acknowledged.
    history: Vec<(u64, Vec<Row>)>,
    ledger: Ledger,
}

impl Sim {
    /// Clocks stand on multiples of 250 ms so that ranges which overlap
    /// by mistake meet on the same millisecond.
    fn some_clock(&mut self, around: i64) -> i64 {
        around + (self.rng.below(240) as i64 - 120) * 250
    }

    fn spawn(&mut self, around: i64) -> (usize, Proc) {
        self.born += 1;
        let at = self.some_clock(around);
        let wanted = (self.rng.below(4) == 0).then(|| self.rng.below(CONTESTED as u64) as u16);
        (
            self.born,
            Proc::settling(&self.pool, at, wanted, SETTLE_MS, self.ticks.clone()),
        )
    }

    async fn snapshot(&mut self) {
        let mut rows = Vec::new();
        for node in 0..CONTESTED {
            rows.push(row(&self.pool, node as u16).await);
        }
        self.history
            .push((self.ticks.load(Ordering::Relaxed), rows));
    }

    /// The database loses every write acknowledged less than the margin
    /// ago, as a promoted standby that lagged by that much would.
    async fn fail_over(&mut self) {
        let now = self.ticks.load(Ordering::Relaxed);
        let Some(kept) = self
            .history
            .iter()
            .rposition(|(at, _)| at + SETTLE_MS <= now)
        else {
            return;
        };
        self.history.truncate(kept + 1);
        let rows = self.history[kept].1.clone();
        for row in &rows {
            restore(&self.pool, row).await;
        }
    }
}

/// Random interleavings of processes with clocks that disagree, jump and
/// run backwards; freezes, crashes, stops and restarts; ids taken from
/// live holders; and a database that loses its newest writes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn no_interleaving_stamps_a_millisecond_of_a_node_twice(pool: PgPool) {
    for seed in 1..=6_u64 {
        reset(&pool).await;
        // Only a few ids are free, so the processes take them from each other.
        sqlx::query(
            "UPDATE node_claims
             SET holder = CASE WHEN node < $1 THEN NULL ELSE 'pinned' END, round = 0,
                 floor_ms = 0,
                 renewed_at = CASE WHEN node < $1 THEN '-infinity' ELSE 'infinity' END::timestamptz",
        )
        .bind(CONTESTED)
        .execute(&pool)
        .await
        .unwrap();
        let mut sim = Sim {
            pool: pool.clone(),
            rng: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            ticks: Arc::new(AtomicU64::new(0)),
            procs: Vec::new(),
            zombies: Vec::new(),
            born: 0,
            history: Vec::new(),
            ledger: Ledger::default(),
        };
        sim.snapshot().await;
        for _ in 0..4 {
            let proc = sim.spawn(BASE);
            sim.procs.push(proc);
        }
        // Where new hosts' clocks start. It runs faster than the monotonic
        // clock on purpose: wall clocks owe it nothing.
        let mut around = BASE;

        for op in 0..1_500 {
            let which = sim.rng.below(sim.procs.len() as u64) as usize;
            match sim.rng.below(100) {
                0..40 => {
                    sim.procs[which].1.keeper.step().await;
                    sim.snapshot().await;
                }
                40..58 => {
                    let count = if sim.rng.below(8) == 0 { 5_000 } else { 3 };
                    let zombie = !sim.zombies.is_empty() && sim.rng.below(3) == 0;
                    let (owner, proc) = if zombie {
                        let at = sim.rng.below(sim.zombies.len() as u64) as usize;
                        &sim.zombies[at]
                    } else {
                        &sim.procs[which]
                    };
                    let (made, _) = proc.make(count);
                    sim.ledger
                        .record(*owner, proc, &made, &format!("seed {seed} op {op}"));
                }
                58..70 => {
                    // A clock drifts, steps back, or jumps as after a freeze.
                    let by = match sim.rng.below(6) {
                        0 => -2_000,
                        1 => 40_000,
                        _ => sim.rng.below(8) as i64 * 250,
                    };
                    let zombie = !sim.zombies.is_empty() && sim.rng.below(3) == 0;
                    let proc = if zombie {
                        let at = sim.rng.below(sim.zombies.len() as u64) as usize;
                        &sim.zombies[at].1
                    } else {
                        &sim.procs[which].1
                    };
                    proc.set(proc.clock.now_ms() + by);
                }
                70..82 => {
                    let by = sim.rng.below(1_500);
                    sim.ticks.fetch_add(by, Ordering::Relaxed);
                    around += by as i64 * 20;
                }
                82..87 => {
                    stale(&pool, sim.rng.below(CONTESTED as u64) as u16).await;
                    sim.snapshot().await;
                }
                87..92 => {
                    // A clean stop, and a start right after on another host.
                    let fresh = sim.spawn(around);
                    let (_, stopped) = std::mem::replace(&mut sim.procs[which], fresh);
                    stopped.keeper.release().await;
                    sim.snapshot().await;
                }
                92..96 => {
                    // A crash: nothing is released, and what was running
                    // may still stamp ids later.
                    let fresh = sim.spawn(around);
                    let crashed = std::mem::replace(&mut sim.procs[which], fresh);
                    sim.zombies.push(crashed);
                }
                _ => sim.fail_over().await,
            }
        }
        sim.ledger.check_ranges(&format!("seed {seed}"));
        assert!(
            sim.ledger.claims.len() >= 6,
            "seed {seed}: only {} claims ever made ids; the run proves little",
            sim.ledger.claims.len()
        );
    }
}

/// A kernel claims its id like any server, whatever `environment` says;
/// only code can ask for a fixed one.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_kernel_claims_its_node_id_and_keeps_renewing(pool: PgPool) {
    assert_eq!(
        Config::for_tests().environment,
        una_kernel::Environment::Test
    );
    let kernel = common::kernel(&pool, vec![]).await;
    let node = kernel.state().ids().node().expect("a node id");
    let claimed = row(&pool, node).await;
    assert!(claimed.holder.is_some());
    let id = kernel.state().new_id().unwrap();
    assert_eq!(id.node(), node);
    assert!(id.timestamp_ms() > claimed.floor_ms);

    // A second process on the same database takes another.
    let other = common::kernel(&pool, vec![]).await;
    assert_ne!(other.state().ids().node(), Some(node));

    // The keeper goes on after shutdown is asked for: what is still
    // draining makes ids until the node is released.
    let shutdown = CancellationToken::new();
    let mut tasks = kernel.spawn(Roles { worker: true }, shutdown.clone());
    shutdown.cancel();
    while tasks.join_next().await.is_some() {}
    let at_shutdown = row(&pool, node).await.reserved_ms;
    let renewed = common::eventually(Duration::from_secs(30), || async {
        row(&pool, node).await.reserved_ms > at_shutdown
    })
    .await;
    assert!(renewed, "the reservation stopped moving after shutdown");
    let last = kernel.state().new_id().unwrap();

    kernel.release_node().await;
    let released = row(&pool, node).await;
    assert_eq!(released.holder, None);
    assert!(released.reserved_ms >= last.timestamp_ms());
    assert!(released.reserved_ms < at_shutdown, "{released:?}");
    let refused = kernel.state().new_id().unwrap_err();
    assert!(
        matches!(
            refused,
            una_core::Error::Unavailable {
                reason: "ids_unavailable"
            }
        ),
        "{refused:?}"
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_fixed_node_id_touches_no_claim(pool: PgPool) {
    let before: Vec<Row> = all_rows(&pool).await;
    let kernel = Kernel::new(
        Config::for_tests(),
        Registry::build(&[]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions {
            ids: IdSource::Fixed(7),
            ..KernelOptions::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(kernel.state().new_id().unwrap().node(), 7);
    kernel.release_node().await;
    assert_eq!(all_rows(&pool).await, before);
}

async fn all_rows(pool: &PgPool) -> Vec<Row> {
    sqlx::query_as(
        "SELECT node, holder, round, floor_ms, reserved_ms, renewed_at::text AS renewed_at
         FROM node_claims ORDER BY node",
    )
    .fetch_all(pool)
    .await
    .unwrap()
}

/// A configured id that a live process holds: the start fails and says
/// who has it, rather than sharing the id.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_configured_id_goes_to_one_process(pool: PgPool) {
    let config = Config {
        node_id: Some(5),
        ..Config::for_tests()
    };
    let first = Kernel::new(
        config.clone(),
        Registry::build(&[]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(first.state().ids().node(), Some(5));

    let mut second = Proc::new(&pool, Utc::now().timestamp_millis(), Some(5));
    assert_eq!(second.keeper.step().await, Step::NotFree);
    assert!(
        second.keeper.status().contains("node_id 5 is held by"),
        "{}",
        second.keeper.status()
    );

    // Given back, it is free for the next at once.
    first.release_node().await;
    assert_eq!(second.keeper.step().await, Step::Claimed);
}

const MAX_MARGIN_MS: u64 = una_kernel::MAX_LOST_WRITE_MARGIN_MS;

/// Renewals come every two seconds whatever the margin, so a holder never
/// looks abandoned for waiting out a long one, neither between renewals
/// nor between its claim and its first id.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn renewals_keep_their_pace_under_the_longest_margin(pool: PgPool) {
    assert!(STALE_AFTER >= RENEW_EVERY * 5);
    reset(&pool).await;
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::settling(&pool, BASE + 1_000, None, MAX_MARGIN_MS, ticks.clone());
    assert_eq!(a.keeper.step().await, Step::Claimed);
    let pace = RENEW_EVERY.as_millis() as u64;
    assert_eq!(
        a.keeper.step().await,
        Step::Settling(RENEW_EVERY.min(Duration::from_millis(MAX_MARGIN_MS)))
    );

    let mut sent = 0;
    let mut granted_at = None;
    for at in (pace..=3 * MAX_MARGIN_MS).step_by(pace as usize) {
        ticks.store(at, Ordering::Relaxed);
        a.set(BASE + 1_000 + at as i64);
        let before = row(&pool, 0).await;
        let step = a.keeper.step().await;
        assert!(matches!(step, Step::Renewed { .. }), "at {at}: {step:?}");
        let after = row(&pool, 0).await;
        assert_eq!(after.round, before.round + 1, "a statement every time");
        assert_ne!(after.renewed_at, before.renewed_at);
        sent += 1;
        if granted_at.is_none() && a.ids.node().is_some() {
            granted_at = Some(at);
        }
        if let Some(ceiling) = a.ids.ceiling_ms() {
            // Only what was acknowledged a margin before the statement
            // that found it again.
            let relied_on = BASE + 1_000 + (at - MAX_MARGIN_MS) as i64;
            assert!(ceiling <= relied_on + AHEAD_MS + MAX_MARGIN_MS as i64);
            assert!(ceiling >= relied_on - pace as i64 + AHEAD_MS + MAX_MARGIN_MS as i64);
        }
    }
    assert!(sent > 10);
    let first = MAX_MARGIN_MS.next_multiple_of(pace);
    assert_eq!(granted_at, Some(first), "ids as soon as the claim settled");
    // Under way, close to the whole of AHEAD is left to stamp in.
    let left = a.ids.ceiling_ms().unwrap() - a.clock.now_ms();
    assert!(left >= AHEAD_MS - pace as i64, "{left}");

    // A second process that wants this very id finds it held throughout.
    let mut b = Proc::new(&pool, BASE + 1_000, Some(0));
    assert_eq!(b.keeper.step().await, Step::NotFree);
}

/// The slowest start there is fits the time a start is given, at the
/// largest margin the configuration accepts: a configured id whose holder
/// was killed, taken as soon as it looks abandoned.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_slowest_start_fits_its_timeout_at_the_largest_margin(pool: PgPool) {
    let config = Config {
        database: una_db::DbConfig {
            lost_write_margin_ms: MAX_MARGIN_MS,
            ..Config::for_tests().database
        },
        ..Config::for_tests()
    };
    config.validate().expect("the largest margin is accepted");

    reset(&pool).await;
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::settling(&pool, BASE, Some(3), MAX_MARGIN_MS, ticks.clone());
    let mut now = 0;
    while a.ids.node().is_none() {
        now += 500;
        ticks.store(now, Ordering::Relaxed);
        a.set(BASE + now as i64);
        a.keeper.step().await;
    }
    let (made, _) = a.make(3);
    // Killed right after a renewal: its reservation is as far ahead as one
    // ever is.
    let killed = now;
    let timeout = a.keeper.start_timeout();

    // The replacement starts at once and gets the row when it looks stale.
    let mut b = Proc::settling(
        &pool,
        BASE + killed as i64,
        Some(3),
        MAX_MARGIN_MS,
        ticks.clone(),
    );
    assert_eq!(b.keeper.step().await, Step::NotFree);
    now += STALE_AFTER.as_millis() as u64 + 1_000;
    stale(&pool, 3).await;
    while b.ids.node().is_none() {
        assert!(
            Duration::from_millis(now - killed) < timeout,
            "no id {} s after the start: {}",
            (now - killed) / 1_000,
            b.keeper.status()
        );
        ticks.store(now, Ordering::Relaxed);
        b.set(BASE + now as i64);
        b.keeper.step().await;
        now += 500;
    }
    assert!(b.make(1).0[0] > made[2]);
    // The killed one, back from the dead, has nothing above B's floor.
    a.set(BASE + 3_600_000);
    let (late, _) = a.make(5_000);
    assert!(ms_of(&late).1 <= b.keeper.floor_ms().unwrap());
}

/// A second pool on the same database that sees another `node_claims`:
/// what the request path shows when it reaches a different server.
async fn elsewhere(pool: &PgPool) -> PgPool {
    sqlx::query("CREATE SCHEMA elsewhere")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("CREATE TABLE elsewhere.node_claims AS SELECT * FROM public.node_claims")
        .execute(pool)
        .await
        .unwrap();
    let options = (*pool.connect_options())
        .clone()
        .options([("search_path", "elsewhere")]);
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap()
}

async fn replicate(pool: &PgPool) {
    sqlx::query("DELETE FROM elsewhere.node_claims")
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO elsewhere.node_claims SELECT * FROM public.node_claims")
        .execute(pool)
        .await
        .unwrap();
}

/// The keeper's statements and requests reach different servers: only
/// what the requests' one shows is relied on, and a disagreement isn't
/// asked about more often for ids being needed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_reservation_the_request_path_doesnt_show_is_not_used(pool: PgPool) {
    reset(&pool).await;
    let requests = elsewhere(&pool).await;
    let db = Db::from_pools(requests, pool.clone());
    let mut a = Proc::on(db, BASE + 1_000, None, 0, Arc::new(AtomicU64::new(0)));
    assert_eq!(a.keeper.step().await, Step::Claimed);
    for _ in 0..3 {
        let step = a.keeper.step().await;
        assert_eq!(step, Step::Unconfirmed);
        assert!(a.keeper.again_in(step) >= Duration::from_millis(500));
        assert_eq!(a.ids.next_id(), Err(NoId::NoNode));
    }

    // The other server catches up to here, and no further.
    replicate(&pool).await;
    let shown = row(&pool, 0).await;
    a.set(BASE + 50_000);
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.node(), Some(0));
    assert_eq!(a.ids.ceiling_ms(), Some(shown.reserved_ms));
    for _ in 0..3 {
        assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    }
    assert_eq!(
        a.ids.ceiling_ms(),
        Some(shown.reserved_ms),
        "nothing the requests' server hasn't got"
    );
    assert!(row(&pool, 0).await.reserved_ms > shown.reserved_ms);

    replicate(&pool).await;
    a.keeper.step().await;
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 50_000 + AHEAD_MS));
}

/// A renewal that got no answer and went through all the same: its round
/// number is never sent again, so the next one is told from a row another
/// process took, and nothing is relied on across the gap.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_renewal_that_timed_out_and_committed_is_not_taken_for_a_loss(pool: PgPool) {
    reset(&pool).await;
    let mut a = Proc::new(&pool, BASE + 1_000, None);
    assert_eq!(a.start().await, 0);
    let before = row(&pool, 0).await;
    let ceiling = a.ids.ceiling_ms();

    // The row is locked for longer than the keeper waits for an answer.
    let mut lock = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM node_claims WHERE node = 0 FOR UPDATE")
        .execute(&mut *lock)
        .await
        .unwrap();
    a.set(BASE + 20_000);
    assert_eq!(a.keeper.step().await, Step::Failed);
    lock.rollback().await.unwrap();
    let applied = common::eventually(Duration::from_secs(30), || async {
        row(&pool, 0).await.round == before.round + 1
    })
    .await;
    assert!(applied, "the abandoned statement never went through");
    assert_eq!(a.ids.ceiling_ms(), ceiling);

    assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    assert_eq!(row(&pool, 0).await.round, before.round + 2);
    assert_eq!(a.ids.ceiling_ms(), ceiling, "not what got no answer");
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 20_000 + AHEAD_MS));
    assert_eq!(a.ids.node(), Some(0));
}

/// A start that gets no id in time fails saying why, and gives back the
/// row it had taken.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_start_that_times_out_gives_its_claim_back(pool: PgPool) {
    reset(&pool).await;
    // Every id's reservation is ahead of this host's clock.
    let a = Proc::new(&pool, BASE - 60_000, None);
    let node = Node::spawn(a.keeper);
    let failed = node.ready_within(Duration::from_secs(3)).await.unwrap_err();
    assert!(
        format!("{failed:#}").contains("ms behind ids already issued under node id 0"),
        "{failed:#}"
    );
    let released = row(&pool, 0).await;
    assert_eq!((released.holder, released.reserved_ms), (None, BASE));
    assert_eq!(a.ids.next_id(), Err(NoId::Stopped));
}

/// The generator finding its clock past the ceiling, as after a freeze,
/// has the reservation renewed now and not at the next renewal: this
/// keeper's is an hour away.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_generator_short_of_reserved_time_has_it_renewed_at_once(pool: PgPool) {
    reset(&pool).await;
    let a = Proc::new(&pool, BASE + 1_000, None);
    let (clock, ids) = (a.clock.clone(), a.ids.clone());
    let node = Node::spawn(a.keeper.with_pace(Duration::from_secs(3_600)));
    node.ready_within(Duration::from_secs(30)).await.unwrap();
    let ceiling = ids.ceiling_ms().unwrap();

    // Frozen for an hour.
    clock.set(Utc.timestamp_millis_opt(BASE + 3_600_000).unwrap());
    assert_eq!(ids.next_id().unwrap().timestamp_ms(), ceiling);
    let renewed = common::eventually(Duration::from_secs(30), || async {
        ids.ceiling_ms().unwrap() > BASE + 3_600_000
    })
    .await;
    assert!(renewed, "nothing renewed the reservation");
    assert_eq!(ids.next_id().unwrap().timestamp_ms(), BASE + 3_600_000);
    node.release().await;
}

/// A process that must use its configured id and lost it to a live one
/// would wait for good. It gives up after the time a start is given; one
/// free to choose never has to.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_configured_id_lost_for_good_is_given_up(pool: PgPool) {
    reset(&pool).await;
    let ticks = Arc::new(AtomicU64::new(0));
    let mut pinned = Proc::settling(&pool, BASE + 1_000, Some(3), 0, ticks.clone());
    assert_eq!(pinned.start().await, 3);
    let mut free = Proc::settling(&pool, BASE + 1_000, None, 0, ticks.clone());
    assert_eq!(free.start().await, 0);
    let timeout = pinned.keeper.start_timeout().as_millis() as u64;

    // Others take both rows and go on renewing them.
    sqlx::query(
        "UPDATE node_claims SET holder = 'another', renewed_at = 'infinity' WHERE node IN (0, 3)",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(pinned.keeper.step().await, Step::Lost);
    assert_eq!(free.keeper.step().await, Step::Lost);
    assert_eq!(pinned.keeper.step().await, Step::NotFree);
    assert!(!pinned.keeper.gave_up());
    ticks.store(timeout - 1, Ordering::Relaxed);
    assert_eq!(pinned.keeper.step().await, Step::NotFree);
    assert!(!pinned.keeper.gave_up());
    ticks.store(timeout, Ordering::Relaxed);
    assert_eq!(pinned.keeper.step().await, Step::NotFree);
    assert!(pinned.keeper.gave_up());
    assert_eq!(free.start().await, 1);
    assert!(!free.keeper.gave_up());

    // Getting it back in time is not giving up, however late that is asked.
    let mut back = Proc::settling(&pool, BASE + 1_000, Some(4), 0, ticks.clone());
    assert_eq!(back.start().await, 4);
    sqlx::query(
        "UPDATE node_claims SET holder = 'another', renewed_at = 'infinity' WHERE node = 4",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(back.keeper.step().await, Step::Lost);
    sqlx::query("UPDATE node_claims SET holder = NULL WHERE node = 4")
        .execute(&pool)
        .await
        .unwrap();
    back.set(BASE + 100_000);
    assert_eq!(back.start().await, 4);
    ticks.store(10 * timeout, Ordering::Relaxed);
    assert!(!back.keeper.gave_up());

    // A running keeper says so to whoever runs the process.
    let node = Node::spawn(pinned.keeper);
    let gave_up = node.gave_up();
    tokio::time::timeout(Duration::from_secs(30), gave_up.cancelled())
        .await
        .expect("the process is told to stop");
}

/// After a freeze that outlasted the reservation, ids are back one margin
/// after the process wakes up: the first statement reserves anew without
/// waiting for the old reservation, which wouldn't help, to settle. That
/// is within what queueing a job or an event waits for.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn ids_come_back_one_margin_after_a_long_freeze(pool: PgPool) {
    reset(&pool).await;
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::settling(&pool, BASE + 1_000, None, 1_000, ticks.clone());
    a.keeper.step().await;
    ticks.store(1_000, Ordering::Relaxed);
    a.keeper.step().await;
    assert_eq!(a.ids.node(), Some(0));

    // The machine was suspended: its monotonic clock stood still.
    a.set(BASE + 3_600_000);
    assert!(matches!(a.keeper.step().await, Step::Renewed { .. }));
    assert_eq!(a.make(5_000).1, Some(NoId::Exhausted));
    ticks.store(1_999, Ordering::Relaxed);
    a.keeper.step().await;
    assert_eq!(a.ids.next_id(), Err(NoId::Exhausted));
    ticks.store(2_000, Ordering::Relaxed);
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.next_id().unwrap().timestamp_ms(), BASE + 3_600_000);
    assert!(a.ids.patience() > Duration::from_millis(1_000));
}

/// Requests holding every connection of their pool, and more of them
/// waiting, don't keep reservations from being confirmed: the read-back
/// over the request path has a connection of its own.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_full_request_pool_doesnt_hold_reservations_up(pool: PgPool) {
    reset(&pool).await;
    let config = una_db::DbConfig {
        url: pool.connect_options().to_url_lossy().to_string(),
        max_connections: 1,
        min_connections: 0,
        ..una_db::DbConfig::default()
    };
    let db = Db::connect(&config, "una-test").await.unwrap();
    let _busy = db.rw().acquire().await.unwrap();

    let mut a = Proc::on(db, BASE + 1_000, None, 0, Arc::new(AtomicU64::new(0)));
    assert_eq!(a.start().await, 0);
    a.set(BASE + 50_000);
    a.keeper.step().await;
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 50_000 + AHEAD_MS));
}

const MIGRATION: &str = include_str!("../../../migrations/20261115000225_kernel_node_claims.sql");

async fn database_now(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp()) * 1000)::bigint")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Where the migration starts the rows. On a database no process ever
/// started on, at zero: nothing was stamped, and a first start waits for
/// nobody's clock. On one that processes with hand-set node ids ran on
/// (they wrote `modules`), at the database's present, which bounds what
/// they stamped before.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_migration_starts_rows_above_what_earlier_processes_stamped(pool: PgPool) {
    let fresh = all_rows(&pool).await;
    assert_eq!(fresh.len(), 480);
    assert!(
        fresh.iter().all(|row| row.reserved_ms == 0),
        "{:?}",
        fresh[0]
    );

    // The same migration on a site upgraded from 0.5.
    sqlx::query("INSERT INTO modules (name, version) VALUES ('system', '1')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DROP TABLE node_claims")
        .execute(&pool)
        .await
        .unwrap();
    let before = database_now(&pool).await;
    sqlx::raw_sql(MIGRATION).execute(&pool).await.unwrap();
    let after = database_now(&pool).await;
    let upgraded = all_rows(&pool).await;
    assert_eq!(upgraded.len(), 480);
    assert!(
        upgraded
            .iter()
            .all(|row| (before..=after).contains(&row.reserved_ms) && row.holder.is_none()),
        "{:?}",
        upgraded[0]
    );
}

/// On an upgraded site a host whose clock is far behind the database's
/// can't start: every row is reserved up to the database's time. The
/// failure names the clocks, not ids nobody made.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_start_on_a_host_far_behind_the_database_says_so(pool: PgPool) {
    let database = database_now(&pool).await;
    reset_to(&pool, database).await;
    let a = Proc::new(&pool, database - 3_600_000, None);
    let node = Node::spawn(a.keeper);
    let failed = node.ready_within(Duration::from_secs(3)).await.unwrap_err();
    let said = format!("{failed:#}");
    assert!(
        said.contains("this host's clock is 36") && said.contains("s behind the database server's"),
        "{said}"
    );
    assert!(said.contains("Correct this host's clock"), "{said}");
    let released = row(&pool, 0).await;
    assert_eq!((released.holder, released.reserved_ms), (None, database));
}

async fn reset_to(pool: &PgPool, reserved_ms: i64) {
    sqlx::query("UPDATE node_claims SET reserved_ms = $1")
        .bind(reserved_ms)
        .execute(pool)
        .await
        .unwrap();
}

/// A request path that answers the read-back late, every time, as a
/// pooler does when requests keep all its server connections busy: the
/// answers are waited for and used, and ids neither fail to start nor run
/// out. Given up after a statement's usual limit and sent again, each
/// read would only go to the back of the queue.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_read_back_that_queues_behind_requests_is_waited_for(pool: PgPool) {
    reset(&pool).await;
    // Longer than a statement is given, by a wide margin.
    sqlx::query("CREATE SCHEMA elsewhere")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "CREATE VIEW elsewhere.node_claims AS
         SELECT c.* FROM public.node_claims c WHERE (SELECT true FROM pg_sleep(2.5))",
    )
    .execute(&pool)
    .await
    .unwrap();
    let options = (*pool.connect_options())
        .clone()
        .options([("search_path", "elsewhere")]);
    let requests = PgPoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await
        .unwrap();
    let db = Db::from_pools(requests, pool.clone());
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::on(db, BASE + 1_000, None, 0, ticks.clone());

    assert_eq!(a.keeper.step().await, Step::Claimed);
    // The step doesn't wait for the answer beyond its own limit, and
    // relies on nothing meanwhile.
    assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    assert_eq!(a.ids.next_id(), Err(NoId::NoNode));
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.node(), Some(0));
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 1_000 + AHEAD_MS));
    assert_eq!(row(&pool, 0).await.round, 2);

    // And so on: the ceiling follows the clock, a slow answer behind.
    ticks.store(10_000, Ordering::Relaxed);
    a.set(BASE + 11_000);
    let mut steps = 0;
    while a.ids.ceiling_ms() < Some(BASE + 11_000 + AHEAD_MS) {
        steps += 1;
        assert!(
            steps <= 6,
            "the ceiling never followed: {:?}",
            a.ids.ceiling_ms()
        );
        a.keeper.step().await;
    }
    assert_eq!(a.ids.next_id().unwrap().timestamp_ms(), BASE + 11_000);

    // With little reserved time left a late answer isn't waited for: the
    // read is given up at the usual limit and a new one sent, as for a
    // connection that died.
    a.set(BASE + 11_000 + AHEAD_MS);
    ticks.store(40_000, Ordering::Relaxed);
    for _ in 0..2 {
        assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    }
    assert_eq!(a.ids.ceiling_ms(), Some(BASE + 11_000 + AHEAD_MS));
}

/// A request path whose every read of `node_claims` first sleeps for as
/// long as `elsewhere.delay` says when the read starts: 2.5 s, longer than
/// a statement is given, until a test changes it.
async fn queued(pool: &PgPool) -> PgPool {
    for statement in [
        "CREATE SCHEMA elsewhere",
        "CREATE TABLE elsewhere.delay AS SELECT 2.5::float8 AS secs",
        "CREATE VIEW elsewhere.node_claims AS
         SELECT c.* FROM public.node_claims c
         WHERE (SELECT true FROM pg_sleep((SELECT secs FROM elsewhere.delay)))",
    ] {
        sqlx::query(statement).execute(pool).await.unwrap();
    }
    let options = (*pool.connect_options())
        .clone()
        .options([("search_path", "elsewhere")]);
    PgPoolOptions::new()
        .max_connections(2)
        .connect_with(options)
        .await
        .unwrap()
}

/// A read-back answered late confirms what was acknowledged a margin
/// before it was sent, and nothing acknowledged since: not even what has
/// become a margin old while the answer was on its way, and which the
/// answer shows.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_late_read_back_confirms_only_what_had_settled_when_it_was_sent(pool: PgPool) {
    reset(&pool).await;
    let db = Db::from_pools(queued(&pool).await, pool.clone());
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::on(db, BASE + 1_000, None, 1_000, ticks.clone());
    assert_eq!(a.keeper.step().await, Step::Claimed);
    let claimed = row(&pool, 0).await.reserved_ms;
    assert_eq!(claimed, BASE + 1_000 + AHEAD_MS + 1_000);

    // The claim has settled: this step's renewal is acknowledged, then the
    // read is sent, and its answer doesn't come in time.
    ticks.store(1_000, Ordering::Relaxed);
    a.set(BASE + 10_000);
    assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    let renewed = row(&pool, 0).await;
    assert_eq!(
        (renewed.round, renewed.reserved_ms),
        (1, BASE + 10_000 + AHEAD_MS + 1_000)
    );
    assert_eq!(a.ids.next_id(), Err(NoId::NoNode));

    // The answer is taken two seconds later. By now the renewal is older
    // than the margin, and the read, sent after it, shows its round; but
    // it was sent in the renewal's own millisecond, not a margin after.
    ticks.store(3_000, Ordering::Relaxed);
    let mut steps = 0;
    while a.ids.ceiling_ms().is_none() {
        steps += 1;
        assert!(steps <= 3, "the answer never came: {}", a.keeper.status());
        a.keeper.step().await;
    }
    assert_eq!(a.ids.node(), Some(0));
    assert_eq!(a.ids.ceiling_ms(), Some(claimed), "only the claim's own");

    // A read sent now is a margin after the renewal, and confirms it.
    let mut steps = 0;
    while a.ids.ceiling_ms() == Some(claimed) {
        steps += 1;
        assert!(steps <= 4, "the renewal was never confirmed");
        a.keeper.step().await;
    }
    assert_eq!(a.ids.ceiling_ms(), Some(renewed.reserved_ms));
}

/// A read-back on its way when the row is found not as the last answer
/// left it is given up: what comes after is confirmed by a read sent after
/// it, in the step where it has first settled, and not held up behind an
/// answer about a row that is gone.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_read_back_sent_before_the_row_changed_is_not_waited_for(pool: PgPool) {
    reset(&pool).await;
    let db = Db::from_pools(queued(&pool).await, pool.clone());
    let ticks = Arc::new(AtomicU64::new(0));
    let mut a = Proc::on(db, BASE + 1_000, None, 1_000, ticks.clone());
    assert_eq!(a.keeper.step().await, Step::Claimed);
    let claimed = row(&pool, 0).await;

    ticks.store(1_000, Ordering::Relaxed);
    a.set(BASE + 10_000);
    assert_eq!(a.keeper.step().await, Step::Unconfirmed, "a read is sent");
    assert_eq!(row(&pool, 0).await.round, 1);

    // The standby that takes over never got that renewal. From here on
    // the request path answers at once; the read on its way does not.
    restore(&pool, &claimed).await;
    sqlx::query("UPDATE elsewhere.delay SET secs = 0")
        .execute(&pool)
        .await
        .unwrap();
    ticks.store(3_000, Ordering::Relaxed);
    a.set(BASE + 20_000);
    assert_eq!(a.keeper.step().await, Step::Unconfirmed);
    let after = row(&pool, 0).await;
    assert_eq!(
        (after.round, after.reserved_ms),
        (2, BASE + 20_000 + AHEAD_MS + 1_000)
    );
    assert_eq!(a.ids.ceiling_ms(), None, "nothing from before is relied on");

    ticks.store(3_999, Ordering::Relaxed);
    assert_eq!(
        a.keeper.step().await,
        Step::Settling(Duration::from_millis(1))
    );
    assert_eq!(a.ids.next_id(), Err(NoId::NoNode));

    // Settled: a new read is sent and answered within this step.
    ticks.store(4_000, Ordering::Relaxed);
    assert_eq!(a.keeper.step().await, Step::Renewed { confirmed: true });
    assert_eq!(a.ids.node(), Some(0));
    assert_eq!(a.ids.ceiling_ms(), Some(after.reserved_ms));
}

struct Broken;

impl una_kernel::Module for Broken {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "broken",
            version: "1",
            core: false,
            depends_on: &[],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.install(|state| async move {
            // The node id is there for what a start does after taking it.
            state.new_id()?;
            anyhow::bail!("this module can't start")
        });
    }
}

/// A start that fails after it took its node id gives the id back, so the
/// next start doesn't find it held by nobody.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_start_that_fails_after_taking_an_id_gives_it_back(pool: PgPool) {
    let failed = Kernel::new(
        Config::for_tests(),
        Registry::build(&[Arc::new(Broken) as Arc<dyn una_kernel::Module>]).unwrap(),
        Db::from_pool(pool.clone()),
        KernelOptions::default(),
    )
    .await
    .err()
    .expect("the start fails");
    assert!(format!("{failed:#}").contains("this module can't start"));
    let rows = all_rows(&pool).await;
    assert!(
        rows.iter().all(|row| row.holder.is_none()),
        "an id is still held"
    );
    let used: Vec<&Row> = rows.iter().filter(|row| row.reserved_ms > 0).collect();
    assert_eq!(used.len(), 1, "one id was taken, used and given back");
    assert_eq!(used[0].node, 0);
}
