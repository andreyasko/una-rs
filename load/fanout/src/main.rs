//! Load test for the change stream (`docs/sync-design.md`, section 4).
//!
//! Opens many WebSockets as seeded members, each holding the same public
//! activities, then reacts to those activities at a steady rate and
//! measures how long each new count takes to reach every socket. With
//! several `--base` URLs the sockets are spread over servers and the writes
//! go to the first, so what's measured crosses servers (`NOTIFY`, or Valkey
//! with `[realtime] valkey_url`).
//!
//! `--writers N` measures writes instead: N members toggle reactions as fast
//! as they can for `--duration` seconds, which is where `NOTIFY`'s commit
//! lock shows.
//!
//! Sessions are written straight into the database (`--database-url`, a
//! seeded one: see `load/README.md`) and removed afterwards.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use clap::Parser;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::{Mutex, watch};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use una_core::{IdGenerator, SystemClock};

const AGENT: &str = "una-fanout";

#[derive(Parser, Debug)]
#[command(about = "Many sockets holding the same items, measured as they change")]
struct Args {
    /// una-rs servers. Sockets are spread over them; writes go to the first.
    #[arg(long = "base", default_value = "http://127.0.0.1:8080")]
    bases: Vec<String>,
    /// The seeded database the servers use.
    #[arg(long, env = "DATABASE_URL")]
    database_url: String,
    /// Open sockets.
    #[arg(long, default_value_t = 1000)]
    connections: usize,
    /// Activities every socket holds, from the public feed.
    #[arg(long, default_value_t = 20)]
    items: usize,
    /// Reactions to make, spread over the items.
    #[arg(long, default_value_t = 300)]
    writes: usize,
    /// Reactions a second.
    #[arg(long, default_value_t = 20.0)]
    rate: f64,
    /// Sockets connecting at once.
    #[arg(long, default_value_t = 100)]
    connect_concurrency: usize,
    /// Measure writes instead: this many members toggling reactions.
    #[arg(long)]
    writers: Option<usize>,
    /// Seconds the write measurement runs.
    #[arg(long, default_value_t = 20)]
    duration: u64,
    /// Server processes to sample for CPU and memory while measuring.
    #[arg(long = "pid")]
    pids: Vec<u32>,
}

#[derive(Clone)]
struct Session {
    token: String,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let db = PgPool::connect(&args.database_url)
        .await
        .context("connecting to the database")?;
    sqlx::query("DELETE FROM sessions WHERE user_agent = $1")
        .bind(AGENT)
        .execute(&db)
        .await?;
    let result = run(&args, &db).await;
    sqlx::query("DELETE FROM sessions WHERE user_agent = $1")
        .bind(AGENT)
        .execute(&db)
        .await?;
    result
}

async fn run(args: &Args, db: &PgPool) -> anyhow::Result<()> {
    let http = reqwest::Client::builder()
        .pool_max_idle_per_host(256)
        .build()?;
    let base = args.bases.first().context("a --base")?.clone();

    let viewer = sessions(db, 1, &[], 0).await?;
    let first = viewer.first().context("a seeded member")?;
    let feed: Value = http
        .get(format!("{base}/api/v1/feeds/public?limit={}", args.items))
        .bearer_auth(&first.token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let activities: Vec<Value> = feed["items"].as_array().cloned().unwrap_or_default();
    if activities.is_empty() {
        bail!("the public feed is empty; seed the database first");
    }
    let objects: Vec<i64> = activities
        .iter()
        .filter_map(|a| a["object"]["id"].as_str()?.parse().ok())
        .collect();

    if let Some(writers) = args.writers {
        let members = sessions(db, writers, &objects, 1).await?;
        return measure_writes(args, &http, &base, &members, &activities).await;
    }

    let listeners = sessions(db, args.connections, &[], 1).await?;
    let per_item = args.writes.div_ceil(activities.len());
    let writers = sessions(db, per_item, &objects, 1 + args.connections).await?;
    if writers.len() < per_item {
        bail!("only {} members haven't reacted yet", writers.len());
    }
    measure_fanout(args, &http, &base, &listeners, &writers, &activities).await
}

/// Sessions for `n` people (who haven't reacted to `untouched`), skipping
/// the first `skip`, written straight into the database.
async fn sessions(
    db: &PgPool,
    n: usize,
    untouched: &[i64],
    skip: usize,
) -> anyhow::Result<Vec<Session>> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT p.id, p.account_id FROM profiles p
         JOIN accounts a ON a.id = p.account_id
         WHERE p.kind = 'person' AND p.status = 'active'
           AND NOT EXISTS (SELECT 1 FROM reactions r WHERE r.profile_id = p.id AND r.target_id = ANY($1))
         ORDER BY p.id OFFSET $2 LIMIT $3",
    )
    .bind(untouched)
    .bind(skip as i64)
    .bind(n as i64)
    .fetch_all(db)
    .await?;
    let ids = IdGenerator::new(511, Arc::new(SystemClock));
    let mut out = Vec::with_capacity(rows.len());
    let (mut session_ids, mut accounts, mut hashes, mut profiles) =
        (vec![], vec![], vec![], vec![]);
    for (profile, account) in rows {
        let token = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>());
        session_ids.push(ids.next_id()?.get());
        accounts.push(account);
        hashes.push(Sha256::digest(token.as_bytes()).to_vec());
        profiles.push(profile);
        out.push(Session { token });
    }
    sqlx::query(
        "INSERT INTO sessions (id, account_id, token_hash, kind, active_profile_id, user_agent, expires_at)
         SELECT id, account, hash, 'native', profile, $5, now() + interval '1 day'
         FROM unnest($1::bigint[], $2::bigint[], $3::bytea[], $4::bigint[]) AS t(id, account, hash, profile)",
    )
    .bind(&session_ids)
    .bind(&accounts)
    .bind(&hashes)
    .bind(&profiles)
    .bind(AGENT)
    .execute(db)
    .await?;
    Ok(out)
}

/// What one socket saw: (item, count, when) for each change to a held item.
type Seen = Vec<(usize, u64, Instant)>;

async fn measure_fanout(
    args: &Args,
    http: &reqwest::Client,
    base: &str,
    listeners: &[Session],
    writers: &[Session],
    activities: &[Value],
) -> anyhow::Result<()> {
    let index: Arc<HashMap<String, usize>> = Arc::new(
        activities
            .iter()
            .enumerate()
            .filter_map(|(i, a)| Some((a["id"].as_str()?.to_owned(), i)))
            .collect(),
    );
    let hello = json!({
        "type": "hello",
        "holds": activities.iter().map(|a| json!({
            "type": "activity", "id": a["id"], "version": a["version"],
        })).collect::<Vec<_>>(),
    })
    .to_string();
    let base_counts: Vec<u64> = activities
        .iter()
        .map(|a| a["object"]["stats"]["reactions"].as_u64().unwrap_or(0))
        .collect();

    let (stop_tx, stop) = watch::channel(false);
    let clock = Instant::now();
    let last_frame = Arc::new(AtomicU64::new(0));
    let ready = Arc::new(AtomicUsize::new(0));
    let failed = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(tokio::sync::Semaphore::new(args.connect_concurrency));
    let started = Instant::now();
    let mut tasks = Vec::with_capacity(listeners.len());
    for (n, session) in listeners.iter().enumerate() {
        let url = ws_url(&args.bases[n % args.bases.len()]);
        let (token, hello, index) = (session.token.clone(), hello.clone(), index.clone());
        let (ready, failed, gate, stop) =
            (ready.clone(), failed.clone(), gate.clone(), stop.clone());
        let last_frame = last_frame.clone();
        tasks.push(tokio::spawn(async move {
            let seen = socket(
                url,
                token,
                hello,
                index,
                ready,
                gate,
                stop,
                (clock, last_frame),
            )
            .await;
            if seen.is_err() {
                failed.fetch_add(1, Ordering::Relaxed);
            }
            seen.unwrap_or_default()
        }));
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    while ready.load(Ordering::Relaxed) + failed.load(Ordering::Relaxed) < listeners.len()
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let connected = ready.load(Ordering::Relaxed);
    println!(
        "sockets: {connected} of {} said hello in {:.1}s ({} failed) over {} server(s)",
        listeners.len(),
        started.elapsed().as_secs_f64(),
        failed.load(Ordering::Relaxed),
        args.bases.len(),
    );
    // Let the hello rounds settle.
    tokio::time::sleep(Duration::from_secs(2)).await;

    let sampler = Sampler::start(&args.pids);
    let mut made: Vec<Vec<Instant>> = vec![Vec::new(); activities.len()];
    let mut write_latency = Vec::with_capacity(args.writes);
    let mut ticker = tokio::time::interval(Duration::from_secs_f64(1.0 / args.rate));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let writing = Instant::now();
    for k in 0..args.writes {
        ticker.tick().await;
        let item = k % activities.len();
        let writer = &writers[k / activities.len()];
        let object = activities[item]["object"]["id"]
            .as_str()
            .unwrap_or_default();
        let sent = Instant::now();
        let reply = http
            .put(format!("{base}/api/v1/content/{object}/reaction"))
            .bearer_auth(&writer.token)
            .json(&json!({ "kind": "like" }))
            .send()
            .await?;
        if !reply.status().is_success() {
            bail!("a reaction was refused: {}", reply.status());
        }
        let done = Instant::now();
        write_latency.push(done - sent);
        made[item].push(done);
    }
    let wrote = writing.elapsed();
    // Until two quiet seconds pass (at most a minute): the last changes
    // arrive after the coalescing window and whatever rounds are queued.
    let settle = Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let quiet = clock.elapsed().as_millis() as u64 - last_frame.load(Ordering::Relaxed);
        if quiet >= 2_000 || settle.elapsed() > Duration::from_secs(60) {
            break;
        }
    }
    let drained = settle.elapsed().saturating_sub(Duration::from_secs(2));
    let usage = sampler.stop().await;
    let _ = stop_tx.send(true);
    let mut seen_all = Vec::with_capacity(tasks.len());
    for task in tasks {
        seen_all.push(task.await.unwrap_or_default());
    }

    let finals: Vec<u64> = base_counts
        .iter()
        .zip(&made)
        .map(|(b, m)| b + m.len() as u64)
        .collect();
    let mut delivery = Vec::new();
    let mut frames = 0usize;
    let mut complete = 0usize;
    for seen in &seen_all {
        frames += seen.len();
        let mut last = base_counts.clone();
        for &(item, count, at) in seen {
            let Some(change) = count
                .checked_sub(base_counts[item] + 1)
                .and_then(|n| made[item].get(n as usize))
            else {
                continue;
            };
            delivery.push(at.saturating_duration_since(*change));
            last[item] = last[item].max(count);
        }
        if last == finals {
            complete += 1;
        }
    }
    println!(
        "writes: {} reactions at {:.1}/s over {} items; write p50 {} p99 {}",
        args.writes,
        args.writes as f64 / wrote.as_secs_f64(),
        activities.len(),
        ms(percentile(&mut write_latency, 0.50)),
        ms(percentile(&mut write_latency, 0.99)),
    );
    println!(
        "delivery: {frames} item changes received ({:.0}/s); latency of the newest count p50 {} p90 {} p99 {} max {}",
        frames as f64 / wrote.as_secs_f64(),
        ms(percentile(&mut delivery, 0.50)),
        ms(percentile(&mut delivery, 0.90)),
        ms(percentile(&mut delivery, 0.99)),
        ms(percentile(&mut delivery, 1.0)),
    );
    println!(
        "complete: {complete} of {connected} sockets ended with every item's final count ({:.1}%), {:.1}s after the last write",
        100.0 * complete as f64 / connected.max(1) as f64,
        drained.as_secs_f64(),
    );
    usage.print();
    Ok(())
}

fn ws_url(base: &str) -> String {
    format!(
        "{}/api/v1/realtime",
        base.replacen("http://", "ws://", 1)
            .replacen("https://", "wss://", 1)
    )
}

#[allow(clippy::too_many_arguments)]
async fn socket(
    url: String,
    token: String,
    hello: String,
    index: Arc<HashMap<String, usize>>,
    ready: Arc<AtomicUsize>,
    gate: Arc<tokio::sync::Semaphore>,
    mut stop: watch::Receiver<bool>,
    (clock, last_frame): (Instant, Arc<AtomicU64>),
) -> anyhow::Result<Seen> {
    let mut socket = {
        let _permit = gate.acquire().await?;
        let mut request = url.into_client_request()?;
        request.headers_mut().insert(
            "authorization",
            HeaderValue::from_str(&format!("Bearer {token}"))?,
        );
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await?;
        socket.send(Message::text(hello)).await?;
        // Wait for the hello's answer before letting the next one connect.
        loop {
            let message = tokio::time::timeout(Duration::from_secs(60), socket.next())
                .await?
                .context("closed before answering hello")??;
            if message
                .to_text()
                .is_ok_and(|t| t.contains("\"type\":\"sync\""))
            {
                break;
            }
        }
        socket
    };
    ready.fetch_add(1, Ordering::Relaxed);
    let mut seen = Seen::new();
    loop {
        let message = tokio::select! {
            m = socket.next() => m,
            _ = stop.changed() => break,
        };
        let Some(Ok(message)) = message else { break };
        let Ok(text) = message.to_text() else {
            continue;
        };
        if !text.contains("\"type\":\"sync\"") {
            continue;
        }
        let at = Instant::now();
        last_frame.fetch_max(clock.elapsed().as_millis() as u64, Ordering::Relaxed);
        let frame: Value = serde_json::from_str(text)?;
        for change in frame["data"]["changes"].as_array().into_iter().flatten() {
            let Some(item) = change["id"].as_str().and_then(|id| index.get(id)) else {
                continue;
            };
            if let Some(count) = change["data"]["object"]["stats"]["reactions"].as_u64() {
                seen.push((*item, count, at));
            }
        }
    }
    let _ = socket.close(None).await;
    Ok(seen)
}

/// `--writers`: members toggling reactions as fast as they can.
async fn measure_writes(
    args: &Args,
    http: &reqwest::Client,
    base: &str,
    members: &[Session],
    activities: &[Value],
) -> anyhow::Result<()> {
    let objects: Arc<Vec<String>> = Arc::new(
        activities
            .iter()
            .filter_map(|a| a["object"]["id"].as_str().map(str::to_owned))
            .collect(),
    );
    let latencies = Arc::new(Mutex::new(Vec::new()));
    let refused = Arc::new(Mutex::new(HashMap::<String, usize>::new()));
    let until = Instant::now() + Duration::from_secs(args.duration);
    let sampler = Sampler::start(&args.pids);
    let started = Instant::now();
    let mut tasks = Vec::new();
    let writers = members.len();
    for (n, member) in members.iter().enumerate() {
        let (http, base, token) = (http.clone(), base.to_owned(), member.token.clone());
        let (objects, latencies, refused) = (objects.clone(), latencies.clone(), refused.clone());
        tasks.push(tokio::spawn(async move {
            let mut mine = Vec::new();
            // Each writer its own items where there are enough, so writes
            // don't queue behind each other's row locks.
            let mine_items: Vec<usize> = if objects.len() >= writers {
                (0..objects.len()).filter(|i| i % writers == n).collect()
            } else {
                vec![n % objects.len()]
            };
            let mut k = 0;
            let mut reacted = vec![false; objects.len()];
            while Instant::now() < until {
                let item = mine_items[k % mine_items.len()];
                k += 1;
                let url = format!("{base}/api/v1/content/{}/reaction", objects[item]);
                let sent = Instant::now();
                let reply = if reacted[item] {
                    http.delete(&url).bearer_auth(&token).send().await
                } else {
                    http.put(&url)
                        .bearer_auth(&token)
                        .json(&json!({ "kind": "like" }))
                        .send()
                        .await
                };
                match reply {
                    Ok(r) if r.status().is_success() => {
                        reacted[item] = !reacted[item];
                        mine.push(sent.elapsed());
                    }
                    Ok(r) => {
                        *refused
                            .lock()
                            .await
                            .entry(r.status().to_string())
                            .or_default() += 1;
                    }
                    Err(e) => {
                        let why = if e.is_timeout() { "timeout" } else { "network" };
                        *refused.lock().await.entry(why.to_owned()).or_default() += 1;
                    }
                }
            }
            latencies.lock().await.extend(mine);
        }));
    }
    for task in tasks {
        let _ = task.await;
    }
    let elapsed = started.elapsed();
    let usage = sampler.stop().await;
    let mut latencies = latencies.lock().await.clone();
    println!(
        "writes: {} members, {} reactions in {:.1}s = {:.0}/s (refused: {:?}); p50 {} p99 {}",
        members.len(),
        latencies.len(),
        elapsed.as_secs_f64(),
        latencies.len() as f64 / elapsed.as_secs_f64(),
        refused.lock().await,
        ms(percentile(&mut latencies, 0.50)),
        ms(percentile(&mut latencies, 0.99)),
    );
    usage.print();
    Ok(())
}

fn percentile(values: &mut [Duration], p: f64) -> Duration {
    if values.is_empty() {
        return Duration::ZERO;
    }
    values.sort_unstable();
    let i = ((values.len() - 1) as f64 * p).round() as usize;
    values[i.min(values.len() - 1)]
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

/// CPU and memory of the server processes, sampled once a second with `ps`.
struct Sampler {
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<Usage>,
}

#[derive(Default)]
struct Usage {
    /// pid → (CPU % samples, largest RSS in KiB).
    by_pid: Vec<(u32, Vec<f64>, u64)>,
}

impl Usage {
    fn print(&self) {
        for (pid, cpu, rss) in &self.by_pid {
            let mean = cpu.iter().sum::<f64>() / cpu.len().max(1) as f64;
            let peak = cpu.iter().cloned().fold(0.0, f64::max);
            println!(
                "server {pid}: CPU mean {mean:.0}% peak {peak:.0}%, memory up to {:.0} MiB",
                *rss as f64 / 1024.0
            );
        }
    }
}

impl Sampler {
    fn start(pids: &[u32]) -> Self {
        let (stop, mut stopped) = watch::channel(false);
        let pids = pids.to_vec();
        let task = tokio::spawn(async move {
            let mut usage = Usage {
                by_pid: pids.iter().map(|p| (*p, Vec::new(), 0)).collect(),
            };
            if pids.is_empty() {
                return usage;
            }
            loop {
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(1)) => {}
                    _ = stopped.changed() => return usage,
                }
                for (pid, cpu, rss) in &mut usage.by_pid {
                    let Ok(out) = tokio::process::Command::new("ps")
                        .args(["-o", "%cpu=,rss=", "-p", &pid.to_string()])
                        .output()
                        .await
                    else {
                        continue;
                    };
                    let text = String::from_utf8_lossy(&out.stdout);
                    let mut parts = text.split_whitespace();
                    if let (Some(c), Some(r)) = (parts.next(), parts.next()) {
                        cpu.push(c.parse().unwrap_or(0.0));
                        *rss = (*rss).max(r.parse().unwrap_or(0));
                    }
                }
            }
        });
        Self { stop, task }
    }

    async fn stop(self) -> Usage {
        let _ = self.stop.send(true);
        self.task.await.unwrap_or_default()
    }
}
