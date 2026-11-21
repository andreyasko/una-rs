//! `una seed` at a small size: it writes what `--plan` says, in chunks that
//! a later run continues from, and its people can read their home feeds.

#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../src/modules.rs"]
mod modules;
#[allow(dead_code)]
#[path = "../src/seed.rs"]
mod seed;

use std::collections::{BTreeMap, HashSet};
use std::process::Command;

use serde_json::json;
use sqlx::{ConnectOptions, PgPool};
use una_testkit::{Auth, TestApp};

use seed::{ChunkSizes, Outcome, SeedOptions};

/// Small enough to run in a test, with several chunks in every step that
/// has a range, so continuing mid-step is exercised.
fn options(stop_after: Option<usize>) -> SeedOptions {
    SeedOptions {
        people: 200,
        follows: 6,
        posts: 3,
        groups: 7,
        inbox_days: None,
        jobs: 3,
        stop_after,
        chunks: Some(ChunkSizes {
            people: 64,
            follows: 50,
            posts: 128,
            inbox: 100,
        }),
    }
}

/// Every table the seed writes, with its rows.
async fn counts(pool: &PgPool) -> BTreeMap<&'static str, i64> {
    let mut counts = BTreeMap::new();
    for table in seed::TABLES {
        // `table` is one of the seed's own table names.
        let n: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(pool)
                .await
                .unwrap();
        counts.insert(table, n);
    }
    counts
}

async fn chunks(pool: &PgPool) -> Vec<(String, i64, i64)> {
    sqlx::query_as("SELECT step, first, rows FROM seed_chunks ORDER BY step, first")
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_stopped_seed_continues_and_writes_what_the_plan_says(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let before = counts(&pool).await;
    let planned: BTreeMap<&str, i64> = seed::plan(app.state(), &options(None))
        .await
        .unwrap()
        .into_iter()
        .collect();
    assert!(
        planned.values().all(|rows| *rows > 0),
        "every table gets rows: {planned:?}"
    );

    // Two chunks of people, then five chunks a run until the world is
    // written.
    let first = seed::seed(app.state(), &options(Some(2))).await.unwrap();
    assert_eq!(first, Outcome::Stopped);
    let written = chunks(&pool).await;
    assert_eq!(written.len(), 2, "{written:?}");
    let partial = counts(&pool).await;
    assert_eq!(partial["accounts"] - before["accounts"], 128);
    assert_eq!(partial["content"], before["content"]);

    let mut runs = 1;
    loop {
        runs += 1;
        assert!(runs < 100, "the seed never finished");
        let kept = chunks(&pool).await;
        let outcome = seed::seed(app.state(), &options(Some(5))).await.unwrap();
        let now = chunks(&pool).await;
        // A run continues: what earlier runs finished is not written again.
        assert!(kept.iter().all(|chunk| now.contains(chunk)));
        if outcome == Outcome::Seeded {
            break;
        }
        assert_eq!(outcome, Outcome::Stopped);
        assert_eq!(now.len(), kept.len() + 5);
    }

    let after = counts(&pool).await;
    for (table, rows) in &planned {
        assert_eq!(after[table] - before[table], *rows, "{table}");
    }
    let seeded = chunks(&pool).await;
    let recorded: i64 = seeded
        .iter()
        .filter(|(step, ..)| step == "follows")
        .map(|(_, _, rows)| rows)
        .sum();
    assert_eq!(recorded, planned["follows"]);

    // The report has every step and what each table holds.
    let report = seed::report(app.state()).await.unwrap();
    for step in ["people", "follows", "posts", "inboxes", "hot"] {
        assert!(
            report.lines().any(|line| line.starts_with(step)),
            "{report}"
        );
    }
    for table in seed::TABLES {
        let line = report
            .lines()
            .rev()
            .find(|line| line.split_whitespace().next() == Some(table))
            .unwrap();
        let rows_and_mb: Vec<i64> = line
            .split_whitespace()
            .skip(1)
            .map(|word| word.parse().unwrap())
            .collect();
        assert!(rows_and_mb[0] > 0, "{report}");
    }

    // Once finished, a run with the same options writes nothing.
    let again = seed::seed(app.state(), &options(None)).await.unwrap();
    assert_eq!(again, Outcome::AlreadySeeded);
    assert_eq!(counts(&pool).await, after);
    assert_eq!(chunks(&pool).await, seeded);

    // Other options would draw another world over this one.
    let mut other = options(None);
    other.people = 300;
    let refused = seed::seed(app.state(), &other).await.unwrap_err();
    assert!(refused.to_string().contains("other options"), "{refused:#}");
    other = options(None);
    other.inbox_days = Some(7);
    assert!(seed::seed(app.state(), &other).await.is_err());
    assert_eq!(counts(&pool).await, after);

    // A seeded person with the fullest inbox signs in and reads home.
    let (profile, handle): (i64, String) = sqlx::query_as(
        "SELECT p.id, p.handle FROM feed_inbox i JOIN profiles p ON p.id = i.profile_id
         GROUP BY p.id, p.handle ORDER BY count(*) DESC, p.id LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let number = handle.strip_prefix("seed_").unwrap();
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": format!("seed{number}@example.test"), "password": "password", "client": "native" }),
        )
        .await;
    assert_eq!(login.status, 200, "{}", login.body);
    let member = Auth::Bearer(login.body["session"]["token"].as_str().unwrap().to_owned());
    let home = app.get("/api/v1/feeds/home", &member).await;
    assert_eq!(home.status, 200, "{}", home.body);
    let items = home.body["items"].as_array().unwrap();
    assert!(!items.is_empty(), "{}", home.body);
    let inbox: HashSet<String> =
        sqlx::query_scalar("SELECT activity_id::text FROM feed_inbox WHERE profile_id = $1")
            .bind(profile)
            .fetch_all(&pool)
            .await
            .unwrap()
            .into_iter()
            .collect();
    for item in items {
        let id = item["id"].as_str().unwrap();
        assert!(inbox.contains(id), "{id} is not in the inbox: {item}");
    }

    // The first seeded person owns the site, so it opens Studio, and the
    // audit log says the command line gave it.
    let login = app
        .post(
            "/api/v1/auth/login",
            &Auth::None,
            json!({ "email": "seed1@example.test", "password": "password", "client": "native" }),
        )
        .await;
    assert_eq!(login.status, 200, "{}", login.body);
    let owner = Auth::Bearer(login.body["session"]["token"].as_str().unwrap().to_owned());
    let me = app.get("/api/v1/me", &owner).await;
    assert_eq!(me.status, 200, "{}", me.body);
    assert_eq!(me.body["studio_roles"], json!(["owner"]), "{}", me.body);
    let audited: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit
         WHERE action = 'studio_role.grant' AND account_id IS NULL
           AND details->>'role' = 'owner' AND details->>'by' = 'cli'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    // The owners are told, as `grant-studio-role` tells them: here the new
    // owner is the only one.
    let told = || async {
        sqlx::query_scalar::<_, String>(
            "SELECT payload->>'to' FROM jobs
             WHERE kind = 'mail.send' AND payload->>'template' = 'acl.email.owner_added'
             ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(told().await, ["seed1@example.test"]);
    // Done once: a later call finds an owner and gives nothing.
    assert!(!seed::make_owner(app.state()).await.unwrap());

    // A database seeded before the seed made owners gets one when the seed
    // runs again, though it writes nothing else.
    sqlx::query("DELETE FROM account_studio_roles WHERE role = 'owner'")
        .execute(&pool)
        .await
        .unwrap();
    let again = seed::seed(app.state(), &options(None)).await.unwrap();
    assert_eq!(again, Outcome::AlreadySeeded);
    let owners: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM account_studio_roles WHERE role = 'owner'")
            .fetch_all(&pool)
            .await
            .unwrap();
    let seed1: i64 =
        sqlx::query_scalar("SELECT id FROM accounts WHERE email = 'seed1@example.test'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(owners, [seed1]);
    assert_eq!(told().await.len(), 2);
}

/// A site that already has an owner keeps its owners: the seed makes none.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_site_with_an_owner_gets_no_other(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let first = app.member("first_owner").await;
    app.grant_studio(&first, "owner").await;
    sqlx::query(
        "INSERT INTO accounts (id, email, password_hash) VALUES (1, 'seed1@example.test', 'x')",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(!seed::make_owner(app.state()).await.unwrap());
    let owners: i64 =
        sqlx::query_scalar("SELECT count(*) FROM account_studio_roles WHERE role = 'owner'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(owners, 1);
}

/// A database seeded before runs were recorded can't be continued: its
/// ids were drawn from a moment nothing kept.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_unrecorded_seed_is_refused(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    sqlx::query(
        "INSERT INTO accounts (id, email, password_hash) VALUES (1, 'seed1@example.test', 'x')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let refused = seed::seed(app.state(), &options(None)).await.unwrap_err();
    assert!(
        refused.to_string().contains("earlier version"),
        "{refused:#}"
    );
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM seed_runs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(runs, 0);
}

/// `una seed --plan` prints what a run would write and writes nothing.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_plan_is_printed_and_nothing_is_written(pool: PgPool) {
    let app = TestApp::with_modules(&pool, modules::all(), |_| {}).await;
    let mut expected = options(None);
    expected.chunks = None;
    let expected: BTreeMap<String, i64> = seed::plan(app.state(), &expected)
        .await
        .unwrap()
        .into_iter()
        .map(|(table, rows)| (table.to_owned(), rows))
        .collect();
    let before = counts(&pool).await;

    let mut command = Command::new(env!("CARGO_BIN_EXE_una"));
    command
        .args([
            "seed",
            "--plan",
            "--people",
            "200",
            "--follows",
            "6",
            "--posts",
            "3",
            "--groups",
            "7",
        ])
        .current_dir(std::env::temp_dir())
        .env_clear()
        .env(
            "DATABASE_URL",
            pool.connect_options().to_url_lossy().as_str(),
        )
        .env("UNA_DATABASE__MAX_CONNECTIONS", "4")
        .env("UNA_DATABASE__MIN_CONNECTIONS", "0");
    let output = tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed: BTreeMap<String, i64> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let table = words.next()?;
            let rows = words.next()?.parse().ok()?;
            seed::TABLES
                .contains(&table)
                .then(|| (table.to_owned(), rows))
        })
        .collect();
    assert_eq!(printed, expected);

    assert_eq!(counts(&pool).await, before);
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM seed_runs")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(runs, 0);
}
