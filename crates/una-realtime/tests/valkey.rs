//! A server whose Valkey is away: down when the server starts, cutting the
//! subscriber off, or no longer answering. Its messages wait in the outbox
//! meanwhile, and arrive when Valkey is back.
//!
//! The Valkey is the compose file's, reached through a proxy of the test's
//! own ([`Proxy`]), so no other test notices.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{ReadHalf, WriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use una_core::Id;
use una_kernel::Roles;
use una_realtime::{RealtimeModule, ValkeyStats};
use una_testkit::{TestApp, racing};

const VALKEY: &str = "127.0.0.1:56379";
/// Longer than any wait between two tries.
const RECOVERS: Duration = Duration::from_secs(20);

/// The ports this file's proxies have had, so no two are given one.
static TAKEN: Mutex<BTreeSet<u16>> = Mutex::new(BTreeSet::new());

/// A port in front of Valkey that refuses connections until it is opened.
struct Proxy {
    address: SocketAddr,
    stalled: watch::Sender<bool>,
    refused: Arc<Refused>,
}

/// What gets its connection closed for an answer, and how many times yet.
#[derive(Default)]
struct Refused {
    subscribes: AtomicUsize,
    /// Of the connections after the first.
    connections: AtomicUsize,
}

/// Takes one from `left`; false when there's none.
fn take(left: &AtomicUsize) -> bool {
    left.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
        .is_ok()
}

impl Proxy {
    async fn closed() -> Self {
        loop {
            // Below the ports systems hand out, so that nothing else is
            // given this one between now and `open`.
            let any = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = 20_000 + any.local_addr().unwrap().port() % 10_000;
            if !TAKEN.lock().unwrap().insert(port) {
                continue;
            }
            if let Ok(free) = TcpListener::bind(("127.0.0.1", port)).await {
                return Self {
                    address: free.local_addr().unwrap(),
                    stalled: watch::Sender::new(false),
                    refused: Arc::default(),
                };
            }
        }
    }

    async fn open(&self) {
        let listener = TcpListener::bind(self.address).await.unwrap();
        let (stalled, refused) = (self.stalled.subscribe(), self.refused.clone());
        tokio::spawn(async move {
            let mut first = true;
            while let Ok((client, _)) = listener.accept().await {
                if !std::mem::take(&mut first) && take(&refused.connections) {
                    continue;
                }
                tokio::spawn(carry(client, stalled.clone(), refused.clone()));
            }
        });
    }

    /// Stops passing anything on, or passes on what was held back.
    fn stall(&self, on: bool) {
        self.stalled.send_replace(on);
    }
}

/// Copies both ways until either side closes or a `SUBSCRIBE` is refused.
async fn carry(mut client: TcpStream, stalled: watch::Receiver<bool>, refused: Arc<Refused>) {
    let mut valkey = TcpStream::connect(VALKEY).await.unwrap();
    let (from_client, to_client) = client.split();
    let (from_valkey, to_valkey) = valkey.split();
    let refuses =
        |bytes: &[u8]| bytes.windows(9).any(|w| w == b"SUBSCRIBE") && take(&refused.subscribes);
    tokio::select! {
        () = copy(from_client, to_valkey, stalled.clone(), refuses) => {}
        () = copy(from_valkey, to_client, stalled.clone(), |_| false) => {}
    }
}

async fn copy(
    mut from: ReadHalf<'_>,
    mut to: WriteHalf<'_>,
    mut stalled: watch::Receiver<bool>,
    refuses: impl Fn(&[u8]) -> bool,
) {
    let mut bytes = vec![0; 64 * 1024];
    while let Ok(n @ 1..) = from.read(&mut bytes).await {
        if refuses(&bytes[..n])
            || stalled.wait_for(|on| !on).await.is_err()
            || to.write_all(&bytes[..n]).await.is_err()
        {
            return;
        }
    }
}

/// Connections as a server configured with Valkey opens them, with `more`
/// session settings.
async fn outbox_pool(pool: &PgPool, more: &[(&str, &str)]) -> PgPool {
    let options = (*pool.connect_options())
        .clone()
        .options([("una.realtime", "outbox")])
        .options(more.iter().copied());
    sqlx::postgres::PgPoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await
        .unwrap()
}

async fn server(pool: &PgPool, proxy: &Proxy) -> TestApp {
    let url = format!("redis://{}", proxy.address);
    TestApp::with_config(pool, vec![Arc::new(RealtimeModule)], move |config| {
        config
            .sections
            .insert("realtime".into(), json!({ "valkey_url": url }));
    })
    .await
}

async fn send_hint(pool: &PgPool) {
    let mut conn = pool.acquire().await.unwrap();
    una_realtime::publish(&mut conn, Id::from_raw(1), "test.hint", json!({}))
        .await
        .unwrap();
}

async fn waiting(pool: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM realtime_outbox")
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Messages in the outbox that no transaction holds.
async fn free(pool: &PgPool) -> usize {
    sqlx::query("SELECT id FROM realtime_outbox FOR UPDATE SKIP LOCKED")
        .fetch_all(pool)
        .await
        .unwrap()
        .len()
}

fn subscribed(app: &TestApp) -> bool {
    let stats = app.state().ext::<ValkeyStats>();
    stats.subscribed.load(Ordering::Acquire)
}

fn received(app: &TestApp) -> u64 {
    let stats = app.state().ext::<ValkeyStats>();
    stats.received.load(Ordering::Acquire)
}

async fn eventually<F, Fut>(what: &str, within: Duration, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let holds = async {
        while !check().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    assert!(
        tokio::time::timeout(within, holds).await.is_ok(),
        "not within {within:?}: {what}"
    );
}

/// Messages sent to the outbox reach this server's subscriber.
async fn relays(app: &TestApp, pool: &PgPool) {
    let before = received(app);
    // One relayed before the subscription is made is heard by nobody.
    eventually("the server hears a message", RECOVERS, || async {
        send_hint(pool).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        received(app) > before
    })
    .await;
    eventually("the outbox is empty", RECOVERS, || async {
        waiting(pool).await == 0
    })
    .await;
    assert!(subscribed(app));
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_started_while_valkey_is_down_finds_it_later(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    let app = server(&pool, &proxy).await;
    send_hint(&pool).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!subscribed(&app));
    assert_eq!(
        free(&pool).await,
        1,
        "the message waits, and nothing holds it"
    );

    proxy.open().await;
    relays(&app, &pool).await;
}

/// Its publisher is let in and its subscriber isn't: it would go on
/// sending what it never hears.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_with_one_connection_refused_makes_it_later(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    proxy.refused.connections.store(2, Ordering::SeqCst);
    proxy.open().await;
    let app = server(&pool, &proxy).await;
    relays(&app, &pool).await;
    assert_eq!(proxy.refused.connections.load(Ordering::SeqCst), 0);
}

/// What waited goes out once this server hears what it sends, not as soon
/// as its publisher is let in.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_message_waits_for_the_subscriber_too(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    proxy.refused.connections.store(3, Ordering::SeqCst);
    proxy.open().await;
    send_hint(&pool).await;
    let app = server(&pool, &proxy).await;
    eventually("the server hears the message", RECOVERS, || async {
        received(&app) > 0
    })
    .await;
    eventually("the outbox is empty", RECOVERS, || async {
        waiting(&pool).await == 0
    })
    .await;
}

/// Each connection that is made subscribes again.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_subscriber_cut_off_subscribes_again(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    proxy.refused.subscribes.store(5, Ordering::SeqCst);
    proxy.open().await;
    let app = server(&pool, &proxy).await;
    relays(&app, &pool).await;
    assert_eq!(proxy.refused.subscribes.load(Ordering::SeqCst), 0);
}

/// The server asks for its database's name, which its channels are named
/// by, at a moment when the database fails it.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_started_while_its_database_fails_relays_later(pool: PgPool) {
    sqlx::raw_sql(
        "CREATE TABLE public.outage ();
         INSERT INTO public.outage DEFAULT VALUES;
         CREATE FUNCTION public.current_database() RETURNS name LANGUAGE plpgsql AS $$
         BEGIN
             IF EXISTS (SELECT FROM public.outage) THEN
                 RAISE EXCEPTION 'the database is away';
             END IF;
             RETURN pg_catalog.current_database();
         END $$;",
    )
    .execute(&pool)
    .await
    .unwrap();
    let pool = outbox_pool(&pool, &[("search_path", "public,pg_catalog")]).await;
    let proxy = Proxy::closed().await;
    proxy.open().await;
    let app = server(&pool, &proxy).await;
    send_hint(&pool).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!subscribed(&app));
    assert_eq!(waiting(&pool).await, 1);

    sqlx::query("DELETE FROM public.outage")
        .execute(&pool)
        .await
        .unwrap();
    relays(&app, &pool).await;
}

/// A publish that isn't answered gives up its transaction, and the message
/// stays for the next try. The one given up on may still arrive, as here,
/// so the message arrives once for every try.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_valkey_that_stops_answering_holds_no_rows_and_loses_none(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    proxy.open().await;
    let app = server(&pool, &proxy).await;
    relays(&app, &pool).await;

    let before = received(&app);
    proxy.stall(true);
    send_hint(&pool).await;
    eventually("the relay takes the message", RECOVERS, || async {
        waiting(&pool).await == 1 && free(&pool).await == 0
    })
    .await;
    eventually(
        "it gives the message back",
        Duration::from_secs(10),
        || async { free(&pool).await == 1 },
    )
    .await;

    proxy.stall(false);
    eventually("both tries arrive", RECOVERS, || async {
        received(&app) >= before + 2 && waiting(&pool).await == 0
    })
    .await;
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_stops_while_valkey_is_down(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    let app = server(&pool, &proxy).await;
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: false }, shutdown.clone());
    tokio::time::sleep(Duration::from_secs(1)).await;
    shutdown.cancel();
    let stopped = async { while tasks.join_next().await.is_some() {} };
    tokio::time::timeout(Duration::from_secs(3), stopped)
        .await
        .expect("nothing waits for Valkey");
}

/// Connected, but answering neither the publish under way nor the goodbyes.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_stops_while_valkey_doesnt_answer(pool: PgPool) {
    let pool = outbox_pool(&pool, &[]).await;
    let proxy = Proxy::closed().await;
    proxy.open().await;
    // The app's own relay and the one that stops are two servers, which
    // don't wait for each other's connection.
    let app = server(&racing(&pool), &proxy).await;
    relays(&app, &pool).await;
    let shutdown = CancellationToken::new();
    let mut tasks = app.kernel.spawn(Roles { worker: false }, shutdown.clone());
    tokio::time::sleep(Duration::from_secs(1)).await;
    proxy.stall(true);
    send_hint(&pool).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    shutdown.cancel();
    let stopped = async { while tasks.join_next().await.is_some() {} };
    // Five seconds for the publish and five for both goodbyes, at most.
    tokio::time::timeout(Duration::from_secs(13), stopped)
        .await
        .expect("each wait for Valkey ends");
}
