//! The binary's commands and their node ids: each takes a free one while it
//! runs and gives it back when it ends. Run as processes, since that is
//! where the giving back is wired.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::Command;
use std::time::{Duration, Instant};

use sqlx::{ConnectOptions, PgPool};

/// The built binary against the test's database, away from any `una.toml`.
fn una(pool: &PgPool, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_una"));
    command
        .args(args)
        .current_dir(std::env::temp_dir())
        .env_clear()
        .env(
            "DATABASE_URL",
            pool.connect_options().to_url_lossy().as_str(),
        )
        // The test database loses no write.
        .env("UNA_DATABASE__LOST_WRITE_MARGIN_MS", "0")
        .env("UNA_DATABASE__MAX_CONNECTIONS", "4")
        .env("UNA_DATABASE__MIN_CONNECTIONS", "0");
    command
}

/// Node id 7 is another process's for the whole test.
async fn prepare(pool: &PgPool) {
    sqlx::query(
        "UPDATE node_claims SET holder = 'another', renewed_at = 'infinity' WHERE node = 7",
    )
    .execute(pool)
    .await
    .unwrap();
}

/// How many ids this test's processes hold, and how many they held and
/// gave back.
async fn held_and_released(pool: &PgPool) -> (i64, i64) {
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE holder IS NOT NULL),
                count(*) FILTER (WHERE holder IS NULL AND owner <> '')
         FROM node_claims WHERE node <> 7",
    )
    .fetch_one(pool)
    .await
    .unwrap()
}

/// `una seed` beside a server whose `node_id` it reads from the same
/// configuration: it takes another id instead of waiting for that one, and
/// gives it back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_command_takes_a_free_node_id_and_gives_it_back(pool: PgPool) {
    prepare(&pool).await;
    let mut seed = una(
        &pool,
        &[
            "seed",
            "--people",
            "10",
            "--follows",
            "1",
            "--posts",
            "1",
            "--groups",
            "1",
        ],
    );
    seed.env("UNA_NODE_ID", "7");
    let output = tokio::task::spawn_blocking(move || seed.output().unwrap())
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(held_and_released(&pool).await, (0, 1));
}

/// A worker holds its id until it has stopped, then gives it back.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_stopped_process_gives_its_node_id_back(pool: PgPool) {
    prepare(&pool).await;
    // Its log, to know when it listens for the signal that stops it.
    let log = std::env::temp_dir().join(format!("una-worker-{}.log", std::process::id()));
    let out = std::fs::File::create(&log).unwrap();
    let mut worker = una(&pool, &["worker"])
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let logged = || std::fs::read_to_string(&log).unwrap_or_default();
    while !logged().contains("worker running") {
        assert!(Instant::now() < deadline, "no worker: {}", logged());
        assert_eq!(worker.try_wait().unwrap(), None, "{}", logged());
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(held_and_released(&pool).await, (1, 0));

    let stopped = Command::new("kill")
        .args(["-TERM", &worker.id().to_string()])
        .status()
        .unwrap();
    assert!(stopped.success());
    let status = tokio::task::spawn_blocking(move || worker.wait().unwrap())
        .await
        .unwrap();
    assert!(status.success(), "{status:?}: {}", logged());
    assert_eq!(held_and_released(&pool).await, (0, 1));
    std::fs::remove_file(&log).ok();
}

/// A server that can't bind its address fails after it took a node id:
/// it gives the id back on the way out, like one that was stopped.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_server_that_cant_bind_gives_its_node_id_back(pool: PgPool) {
    prepare(&pool).await;
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap().to_string();
    let mut serve = una(&pool, &["serve"]);
    serve.env("UNA_HTTP__BIND", &addr);
    let output = tokio::task::spawn_blocking(move || serve.output().unwrap())
        .await
        .unwrap();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!output.status.success(), "{said}");
    assert!(said.contains(&format!("binding {addr}")), "{said}");
    assert_eq!(held_and_released(&pool).await, (0, 1), "{said}");
    drop(taken);
}
