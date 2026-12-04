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
    let deadline = Instant::now() + Duration::from_mins(1);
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

/// Runs `una` with `args` to its end: whether it succeeded, and what it
/// wrote to stderr.
async fn run(pool: &PgPool, args: &[&str]) -> (bool, String) {
    let mut command = una(pool, args);
    let output = tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// `una admin grant-role` and `revoke-role` record each change in the
/// audit log as the command line's (no account, `"by": "cli"`), take a free
/// node id for its id and give it back, and keep the site's last permanent
/// admin, as the admin API does.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn admin_commands_are_audited_and_keep_the_last_admin(pool: PgPool) {
    prepare(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, email) VALUES (1, 'ada@example.test'), (2, 'bea@example.test')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let audit = || async {
        sqlx::query_as::<_, (Option<i64>, String, String, serde_json::Value)>(
            "SELECT account_id, action, target, details FROM admin_audit ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let admins = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM account_roles WHERE role = 'admin' ORDER BY account_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    let (ok, err) = run(&pool, &["admin", "grant-role", "ada@example.test", "admin"]).await;
    assert!(ok, "{err}");
    assert_eq!(admins().await, [1]);
    assert_eq!(
        audit().await,
        [(
            None,
            "role.grant".to_owned(),
            "1".to_owned(),
            serde_json::json!({ "role": "admin", "expires_at": null, "profile": null, "by": "cli" })
        )]
    );

    // The only permanent admin keeps the role; nothing is recorded.
    let (ok, err) = run(
        &pool,
        &["admin", "revoke-role", "ada@example.test", "admin"],
    )
    .await;
    assert!(!ok);
    assert!(err.contains("last_admin"), "{err}");
    assert_eq!(admins().await, [1]);
    assert_eq!(audit().await.len(), 1);

    // With a second one, the first may go.
    let (ok, err) = run(&pool, &["admin", "grant-role", "bea@example.test", "admin"]).await;
    assert!(ok, "{err}");
    let (ok, err) = run(
        &pool,
        &["admin", "revoke-role", "ada@example.test", "admin"],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(admins().await, [2]);
    let recorded = audit().await;
    assert_eq!(recorded.len(), 3);
    assert_eq!(
        recorded[2],
        (
            None,
            "role.revoke".to_owned(),
            "1".to_owned(),
            serde_json::json!({ "role": "admin", "profile": null, "account_only": false, "by": "cli" })
        )
    );
    // Every run gave its node id back, the refused one too.
    assert_eq!(held_and_released(&pool).await.0, 0);
}

/// `--profile` gives a role to one of the account's person or
/// organization profiles, by handle or id, rather than to the account; a
/// profile that isn't the account's is refused, and the last permanent
/// admin is kept across profiles.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn grant_role_names_a_profile(pool: PgPool) {
    prepare(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, email) VALUES (1, 'ada@example.test'), (2, 'bea@example.test')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO profiles (id, account_id, kind, handle, display_name) VALUES
           (11, 1, 'person', 'ada', 'Ada'), (12, 1, 'organization', 'quill', 'Quill'),
           (21, 2, 'person', 'bea', 'Bea')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let held = || async {
        sqlx::query_as::<_, (i64, String)>(
            "SELECT profile_id, role FROM profile_roles ORDER BY profile_id, role",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "grant-role",
            "ada@example.test",
            "premium",
            "--profile",
            "@quill",
        ],
    )
    .await;
    assert!(ok, "{err}");
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "grant-role",
            "ada@example.test",
            "admin",
            "--profile",
            "11",
        ],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(
        held().await,
        [(11, "admin".to_owned()), (12, "premium".to_owned())]
    );
    let account_roles: i64 = sqlx::query_scalar("SELECT count(*) FROM account_roles")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(account_roles, 0);
    // Bea's profile isn't Ada's.
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "grant-role",
            "ada@example.test",
            "premium",
            "--profile",
            "bea",
        ],
    )
    .await;
    assert!(!ok);
    assert!(
        err.contains("no person or organization profile bea"),
        "{err}"
    );
    // Ada's profile is the only admin: it keeps the role.
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "revoke-role",
            "ada@example.test",
            "admin",
            "--profile",
            "ada",
        ],
    )
    .await;
    assert!(!ok);
    assert!(err.contains("last_admin"), "{err}");
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "revoke-role",
            "ada@example.test",
            "premium",
            "--profile",
            "quill",
        ],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(held().await, [(11, "admin".to_owned())]);
    let details: serde_json::Value = sqlx::query_scalar(
        "SELECT details FROM admin_audit WHERE action = 'role.revoke' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(
        details,
        serde_json::json!({ "role": "premium", "profile": "12", "account_only": false, "by": "cli" })
    );
}

/// `una admin revoke-role` without `--profile` takes the role from the
/// account and every profile of it, as it did before roles were held by
/// profiles, so demoting a moderator the upgrade left on each profile
/// works; `--account-only` takes the account's own grant alone. A role
/// that follows from an account's state can't be given.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn revoke_role_without_a_profile_takes_it_everywhere(pool: PgPool) {
    prepare(&pool).await;
    sqlx::query("INSERT INTO accounts (id, email) VALUES (2, 'bob@example.test')")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO profiles (id, account_id, kind, handle, display_name) VALUES
           (21, 2, 'person', 'bob', 'Bob'), (22, 2, 'organization', 'kiln', 'Kiln')",
    )
    .execute(&pool)
    .await
    .unwrap();
    // As the upgrade leaves a moderator, and premium also on the account.
    sqlx::query(
        "INSERT INTO profile_roles (profile_id, role) VALUES
           (21, 'moderator'), (22, 'moderator'), (21, 'premium')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO account_roles (account_id, role) VALUES (2, 'premium')")
        .execute(&pool)
        .await
        .unwrap();
    let held = || async {
        sqlx::query_as::<_, (String, String)>(
            "SELECT 'account', role FROM account_roles
             UNION ALL SELECT profile_id::text, role FROM profile_roles
             ORDER BY 1, 2",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    let (ok, err) = run(
        &pool,
        &["admin", "revoke-role", "bob@example.test", "moderator"],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(
        held().await,
        [
            ("21".to_owned(), "premium".to_owned()),
            ("account".to_owned(), "premium".to_owned())
        ]
    );
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "revoke-role",
            "bob@example.test",
            "premium",
            "--account-only",
        ],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(held().await, [("21".to_owned(), "premium".to_owned())]);
    let (ok, _) = run(
        &pool,
        &[
            "admin",
            "revoke-role",
            "bob@example.test",
            "premium",
            "--account-only",
            "--profile",
            "bob",
        ],
    )
    .await;
    assert!(!ok);

    let (ok, err) = run(
        &pool,
        &["admin", "grant-role", "bob@example.test", "account"],
    )
    .await;
    assert!(!ok);
    assert!(err.contains("role_not_assignable"), "{err}");
    assert_eq!(held().await, [("21".to_owned(), "premium".to_owned())]);
}

/// `una admin grant-studio-role` and `revoke-studio-role` give and take
/// Studio roles, the owner too: how a site with no owner it can reach gets
/// one. Each change is recorded as the command line's, the last owner
/// keeps the role, and the owners are emailed when they change.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn studio_role_commands_are_audited_and_keep_the_last_owner(pool: PgPool) {
    prepare(&pool).await;
    sqlx::query(
        "INSERT INTO accounts (id, email) VALUES (1, 'ada@example.test'), (2, 'bea@example.test')",
    )
    .execute(&pool)
    .await
    .unwrap();
    let owners = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM account_studio_roles WHERE role = 'owner' ORDER BY account_id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let audited = || async {
        sqlx::query_as::<_, (Option<i64>, String, serde_json::Value)>(
            "SELECT account_id, action, details FROM admin_audit ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    // Emails queued to whom, of each template.
    let mailed = || async {
        sqlx::query_as::<_, (String, String)>(
            "SELECT payload->>'template', payload->>'to' FROM jobs WHERE kind = 'mail.send' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    let (ok, err) = run(
        &pool,
        &["admin", "grant-studio-role", "ada@example.test", "owner"],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(owners().await, [1]);
    assert_eq!(
        audited().await,
        [(
            None,
            "studio_role.grant".to_owned(),
            serde_json::json!({ "role": "owner", "expires_at": null, "by": "cli" })
        )]
    );
    assert_eq!(
        mailed().await,
        [(
            "acl.email.owner_added".to_owned(),
            "ada@example.test".to_owned()
        )]
    );

    // The last owner keeps it; nothing is recorded or sent.
    let (ok, err) = run(
        &pool,
        &["admin", "revoke-studio-role", "ada@example.test", "owner"],
    )
    .await;
    assert!(!ok);
    assert!(err.contains("last_owner"), "{err}");
    assert_eq!(owners().await, [1]);
    assert_eq!(audited().await.len(), 1);
    assert_eq!(mailed().await.len(), 1);

    // A second owner hears of itself and the first one hears of it; then
    // the first may go, and both hear of that. `--verify-email` verifies
    // the account, which holds no Studio role unverified where the site
    // asks for verified emails.
    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "grant-studio-role",
            "bea@example.test",
            "owner",
            "--verify-email",
        ],
    )
    .await;
    assert!(ok, "{err}");
    let verified: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM accounts WHERE email_verified_at IS NOT NULL ORDER BY id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(verified, [2]);
    let (ok, err) = run(
        &pool,
        &["admin", "revoke-studio-role", "ada@example.test", "owner"],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(owners().await, [2]);
    let mails = mailed().await;
    let of = |template: &str| -> Vec<String> {
        let mut to: Vec<String> = mails
            .iter()
            .filter(|m| m.0 == template)
            .map(|m| m.1.clone())
            .collect();
        to.sort();
        to
    };
    assert_eq!(
        of("acl.email.owner_added"),
        ["ada@example.test", "ada@example.test", "bea@example.test"]
    );
    assert_eq!(
        of("acl.email.owner_removed"),
        ["ada@example.test", "bea@example.test"]
    );
    let recorded = audited().await;
    assert_eq!(recorded.len(), 3);
    assert_eq!(
        recorded[2],
        (
            None,
            "studio_role.revoke".to_owned(),
            serde_json::json!({ "role": "owner", "by": "cli" })
        )
    );
    // A role that doesn't exist is refused.
    let (ok, err) = run(
        &pool,
        &["admin", "grant-studio-role", "bea@example.test", "nobody"],
    )
    .await;
    assert!(!ok);
    assert!(err.contains("studio role"), "{err}");

    // A suspended account can't sign in, and wouldn't count as an owner:
    // it gets no Studio role, nothing is recorded or sent, and the command
    // says why rather than report a recovered owner.
    sqlx::query(
        "INSERT INTO accounts (id, email, status) VALUES (3, 'cy@example.test', 'suspended')",
    )
    .execute(&pool)
    .await
    .unwrap();
    for role in ["owner", "operator"] {
        let (ok, err) = run(
            &pool,
            &["admin", "grant-studio-role", "cy@example.test", role],
        )
        .await;
        assert!(!ok, "{role}");
        assert!(err.contains("account_not_active"), "{err}");
        assert!(err.contains("cy@example.test"), "{err}");
    }
    let held: Vec<i64> =
        sqlx::query_scalar("SELECT account_id FROM account_studio_roles WHERE account_id = 3")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(held.is_empty());
    assert_eq!(owners().await, [2]);
    assert_eq!(audited().await.len(), 3);
    assert_eq!(mailed().await.len(), mails.len());
    assert_eq!(held_and_released(&pool).await.0, 0);
}

/// `una admin password-sign-in` switches the `sign_in` settings'
/// `password`, the way back in for a site that turned passwords off, and
/// records each change as the command line's.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn password_sign_in_is_switched_from_the_command_line(pool: PgPool) {
    prepare(&pool).await;
    let stored = || async {
        sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT value FROM settings WHERE key = 'sign_in'",
        )
        .fetch_optional(&pool)
        .await
        .unwrap()
    };
    let audit = || async {
        sqlx::query_as::<_, (Option<i64>, String, String, serde_json::Value)>(
            "SELECT account_id, action, target, details FROM admin_audit ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    assert_eq!(stored().await, None);

    let (ok, err) = run(&pool, &["admin", "password-sign-in", "off"]).await;
    assert!(ok, "{err}");
    assert_eq!(stored().await.unwrap()["password"], false);
    let (ok, err) = run(&pool, &["admin", "password-sign-in", "on"]).await;
    assert!(ok, "{err}");
    assert_eq!(stored().await.unwrap()["password"], true);

    let recorded = audit().await;
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    for ((account, action, target, details), password) in recorded.iter().zip([false, true]) {
        assert_eq!(
            (account, action.as_str(), target.as_str()),
            (&None, "settings.update", "sign_in")
        );
        assert_eq!(details["value"]["password"], password, "{details}");
        assert_eq!(details["by"], "cli", "{details}");
    }
    assert_eq!(held_and_released(&pool).await.0, 0);
}

/// `una admin clear-second-factor` turns an account's two-factor off (the
/// authenticator, its recovery codes and any second step open on it),
/// mails the address that it went and records it as the command line's:
/// the way back in for an owner asked for a code someone else set up
/// (docs/sign-in-providers.md, "Not done"). An account without one is left
/// alone, with nothing recorded or mailed, and an unknown address is
/// refused.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_second_factor_is_cleared_from_the_command_line(pool: PgPool) {
    prepare(&pool).await;
    for statement in [
        "INSERT INTO accounts (id, email) VALUES (1, 'ada@example.test'), (2, 'bea@example.test')",
        "INSERT INTO totp_credentials (account_id, secret_enc, enabled_at) VALUES (1, '\\x00', now())",
        "INSERT INTO recovery_codes (account_id, code_hash) VALUES (1, '\\x01'), (1, '\\x02')",
        "INSERT INTO auth_tokens (id, account_id, purpose, token_hash, expires_at)
         VALUES (1, 1, 'mfa_challenge', '\\x03', now() + interval '5 minutes')",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let left = || async {
        sqlx::query_as::<_, (i64, i64, i64)>(
            "SELECT (SELECT count(*) FROM totp_credentials),
                    (SELECT count(*) FROM recovery_codes),
                    (SELECT count(*) FROM auth_tokens WHERE used_at IS NULL)",
        )
        .fetch_one(&pool)
        .await
        .unwrap()
    };
    let audited = || async {
        sqlx::query_as::<_, (Option<i64>, String, String, serde_json::Value)>(
            "SELECT account_id, action, target, details FROM admin_audit ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let mailed = || async {
        sqlx::query_as::<_, (String, String)>(
            "SELECT payload->>'template', payload->>'to' FROM jobs WHERE kind = 'mail.send' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };

    let (ok, err) = run(
        &pool,
        &[
            "admin",
            "clear-second-factor",
            "--email",
            "ada@example.test",
        ],
    )
    .await;
    assert!(ok, "{err}");
    assert_eq!(left().await, (0, 0, 0));
    assert_eq!(
        audited().await,
        [(
            None,
            "two_factor.clear".to_owned(),
            "1".to_owned(),
            serde_json::json!({ "by": "cli" })
        )]
    );
    assert_eq!(
        mailed().await,
        [(
            "identity.email.two_factor_cleared".to_owned(),
            "ada@example.test".to_owned()
        )]
    );

    // Nothing left to clear, and an account that never had one: nothing
    // recorded or sent.
    for email in ["ada@example.test", "bea@example.test"] {
        let (ok, err) = run(&pool, &["admin", "clear-second-factor", "--email", email]).await;
        assert!(ok, "{err}");
    }
    let (ok, err) = run(
        &pool,
        &["admin", "clear-second-factor", "--email", "cy@example.test"],
    )
    .await;
    assert!(!ok);
    assert!(err.contains("no account uses cy@example.test"), "{err}");
    assert_eq!(audited().await.len(), 1);
    assert_eq!(mailed().await.len(), 1);
    assert_eq!(held_and_released(&pool).await.0, 0);
}

/// `una admin unlink-provider` removes an account's link to a sign-in
/// provider, ends its sessions, mails the address and records it as the
/// command line's, about the account. An account without that link is
/// left alone, with nothing recorded or mailed.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_providers_link_is_removed_from_the_command_line(pool: PgPool) {
    prepare(&pool).await;
    for statement in [
        "INSERT INTO accounts (id, email) VALUES (1, 'ada@example.test'), (2, 'bea@example.test')",
        "INSERT INTO external_identities (id, account_id, provider, subject) VALUES (1, 1, 'google', 'a'), (2, 2, 'google', 'b')",
        "INSERT INTO sessions (id, account_id, kind, token_hash, expires_at)
         VALUES (1, 1, 'native', '\\x01', now() + interval '1 day'), (2, 2, 'native', '\\x02', now() + interval '1 day')",
    ] {
        sqlx::query(statement).execute(&pool).await.unwrap();
    }
    let audited = || async {
        sqlx::query_as::<_, (Option<i64>, String, String, serde_json::Value, Option<i64>)>(
            "SELECT account_id, action, target, details, subject_account_id FROM admin_audit ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let mailed = || async {
        sqlx::query_as::<_, (String, String, String)>(
            "SELECT payload->>'template', payload->>'to', payload->'args'->>'provider'
             FROM jobs WHERE kind = 'mail.send' ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let unlink = |email: &'static str, provider: &'static str| {
        let pool = pool.clone();
        async move {
            run(
                &pool,
                &[
                    "admin",
                    "unlink-provider",
                    "--email",
                    email,
                    "--provider",
                    provider,
                ],
            )
            .await
        }
    };

    let (ok, err) = unlink("ada@example.test", "google").await;
    assert!(ok, "{err}");
    assert_eq!(
        sqlx::query_as::<_, (i64, String)>(
            "SELECT account_id, provider FROM external_identities ORDER BY id"
        )
        .fetch_all(&pool)
        .await
        .unwrap(),
        [(2, "google".to_owned())]
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT account_id FROM sessions WHERE revoked_at IS NULL ORDER BY id"
        )
        .fetch_all(&pool)
        .await
        .unwrap(),
        [2]
    );
    assert_eq!(
        audited().await,
        [(
            None,
            "external_identity.remove".to_owned(),
            "1".to_owned(),
            serde_json::json!({ "by": "cli", "provider": "google", "last_way_in": true }),
            Some(1),
        )]
    );
    assert_eq!(
        mailed().await,
        [(
            "identity.email.sign_in_method_removed_by_staff".to_owned(),
            "ada@example.test".to_owned(),
            "google".to_owned(),
        )]
    );

    // No such link (again, and a provider she never had), and no such
    // account: nothing recorded or sent.
    for provider in ["google", "okta"] {
        let (ok, err) = unlink("ada@example.test", provider).await;
        assert!(ok, "{err}");
    }
    let (ok, err) = unlink("cy@example.test", "google").await;
    assert!(!ok);
    assert!(err.contains("no account uses cy@example.test"), "{err}");
    assert_eq!(audited().await.len(), 1);
    assert_eq!(mailed().await.len(), 1);
    assert_eq!(held_and_released(&pool).await.0, 0);
}

/// Runs `una` with `args` and returns `(ok, stdout, stderr)`.
async fn run_io(pool: &PgPool, args: &[&str]) -> (bool, String, String) {
    let mut command = una(pool, args);
    let output = tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// `una jobs` lists, shows, retries, forgets, pauses and resumes jobs,
/// auditing every mutating command in the same transaction and releasing its
/// node id.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn una_jobs_lists_shows_retries_forgets_pauses_and_audits(pool: PgPool) {
    sqlx::query(
        "INSERT INTO jobs (id, kind, payload, status, attempts, max_attempts, unique_key, locked_by, last_error) VALUES
         (101, 'mail.send',    '{\"to\":\"ada@example.test\"}', 'dead',    5, 5, 'mail:1', NULL, 'smtp timeout'),
         (102, 'mail.send',    '{\"to\":\"bea@example.test\"}', 'dead',    5, 5, 'mail:2', NULL, 'smtp 550'),
         (103, 'notify.email', '{\"profile\":7}',               'dead',    3, 3, NULL,     NULL, 'template err'),
         (104, 'mail.send',    '{\"to\":\"cy@example.test\"}',  'running', 1, 5, 'mail:3', 'w-1', NULL),
         (105, 'mail.send',    '{\"to\":\"cy@example.test\"}',  'dead',    5, 5, 'mail:3', NULL, 'dup key')",
    )
    .execute(&pool)
    .await
    .unwrap();

    // `list` filters by status and kind.
    let (ok, out, err) = run_io(
        &pool,
        &["jobs", "list", "--status", "dead", "--kind", "mail.send"],
    )
    .await;
    assert!(ok, "{err}");
    assert!(
        out.contains("101") && out.contains("102") && out.contains("105"),
        "{out}"
    );
    assert!(!out.contains("103") && !out.contains("104"), "{out}");

    // `show` prints payload, attempts and full last_error.
    let (ok, out, err) = run_io(&pool, &["jobs", "show", "101"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("mail.send") && out.contains("5/5"), "{out}");
    assert!(
        out.contains("smtp timeout") && out.contains("ada@example.test"),
        "{out}"
    );

    // `retry` refuses a running job and a dead job whose unique key is live.
    let (ok, _, err) = run_io(&pool, &["jobs", "retry", "104"]).await;
    assert!(!ok);
    assert!(err.contains("currently running"), "{err}");
    let (ok, _, err) = run_io(&pool, &["jobs", "retry", "105"]).await;
    assert!(!ok);
    assert!(err.contains("unique key"), "{err}");

    // `retry <id>` requeues one dead job and resets attempts/error.
    let (ok, out, err) = run_io(&pool, &["jobs", "retry", "101"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("retried job 101"), "{out}");
    let row: (String, i32, Option<String>) =
        sqlx::query_as("SELECT status::text, attempts, last_error FROM jobs WHERE id = 101")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(row, ("queued".into(), 0, None));

    // `retry --kind mail.send` retries 102 and skips 105 (unique_key conflict with running 104).
    let (ok, out, err) = run_io(&pool, &["jobs", "retry", "--kind", "mail.send"]).await;
    assert!(ok, "{err}");
    assert!(
        out.contains("retried 1 dead job(s)") && out.contains("1 skipped"),
        "{out}"
    );

    // `forget` refuses a running job, deletes one dead job (`103`), and deletes remaining dead (`105`).
    let (ok, _, err) = run_io(&pool, &["jobs", "forget", "104"]).await;
    assert!(!ok);
    assert!(err.contains("currently running"), "{err}");
    let (ok, out, err) = run_io(&pool, &["jobs", "forget", "103"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("forgot job 103"), "{out}");
    let (ok, out, err) = run_io(&pool, &["jobs", "forget", "--all-dead"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("forgot 1 dead job(s)"), "{out}");

    // `pause` rejects unknown kinds, persists valid kinds, and surfaces in `list`.
    let (ok, _, err) = run_io(&pool, &["jobs", "pause", "no.such_kind"]).await;
    assert!(!ok);
    assert!(err.contains("unknown job kind"), "{err}");
    let (ok, out, err) = run_io(&pool, &["jobs", "pause", "mail.send"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("paused mail.send"), "{out}");
    let (ok, out, err) = run_io(&pool, &["jobs", "pause", "mail.send"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("already paused"), "{out}");
    let (ok, out, err) = run_io(&pool, &["jobs", "list"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("paused kinds: mail.send"), "{out}");

    // `resume` unpauses and removes the row.
    let (ok, out, err) = run_io(&pool, &["jobs", "resume", "mail.send"]).await;
    assert!(ok, "{err}");
    assert!(out.contains("resumed mail.send"), "{out}");

    // Every mutating command recorded an audit row with `"by": "cli"`, and
    // the duplicate `pause` recorded nothing extra.
    let actions: Vec<(String, String, serde_json::Value)> =
        sqlx::query_as("SELECT action, target, details FROM admin_audit ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        actions
            .iter()
            .map(|(a, t, _)| (a.as_str(), t.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("jobs.retry", "101"),
            ("jobs.retry", "mail.send"),
            ("jobs.forget", "103"),
            ("jobs.forget", "all_dead"),
            ("jobs.pause", "mail.send"),
            ("jobs.resume", "mail.send"),
        ]
    );
    assert!(
        actions.iter().all(|(_, _, d)| d["by"] == "cli"),
        "{actions:?}"
    );
    assert_eq!(held_and_released(&pool).await.0, 0);
}

/// `una upgrade --check` exits 0 when no manual steps are needed (including
/// over non-manual pending migrations, reporting locked tables and row
/// estimates), and exits non-zero when config issues or manual upgrade steps
/// are present.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn una_upgrade_check_reports_locks_notes_config_issues_and_exit_codes(pool: PgPool) {
    // 1. Up-to-date DB, no config issues -> exit 0.
    let (ok, out, err) = run_io(&pool, &["upgrade", "--check", "--json"]).await;
    assert!(ok, "{err}\n{out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["has_manual_steps"], false);
    assert_eq!(report["pending"].as_array().unwrap().len(), 0);

    // 2. Removed/renamed config keys -> exit non-zero with exact keys listed.
    let cfg = std::env::temp_dir().join(format!("una-upgrade-check-{}.toml", std::process::id()));
    std::fs::write(
        &cfg,
        "[admin]\nrequire_two_factor = true\n[http]\nremoved_key = true\n[web]\nmember_routes = [\"/profiles/{id}\"]\n",
    )
    .unwrap();
    let cfg_str = cfg.to_str().unwrap();
    let (ok, out, _err) = run_io(
        &pool,
        &["--config", cfg_str, "upgrade", "--check", "--json"],
    )
    .await;
    let _ = std::fs::remove_file(&cfg);
    assert!(!ok, "config issues must fail `una upgrade --check`: {out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["has_manual_steps"], true);
    let issue_keys: Vec<&str> = report["config_issues"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["key"].as_str().unwrap())
        .collect();
    assert!(issue_keys.contains(&"admin"), "{issue_keys:?}");
    assert!(issue_keys.contains(&"http.removed_key"), "{issue_keys:?}");
    assert!(issue_keys.contains(&"web.member_routes"), "{issue_keys:?}");

    // 3. Pending non-manual migrations -> exit 0, reporting locked `jobs` table and live row estimate.
    sqlx::query(
        "INSERT INTO jobs (id, kind, status) VALUES (1, 'mail.send', 'queued'), (2, 'mail.send', 'queued'), (3, 'mail.send', 'queued')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("ANALYZE jobs").execute(&pool).await.unwrap();
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version IN (20261205000100, 20261205000101)")
        .execute(&pool)
        .await
        .unwrap();

    let (ok, out, err) = run_io(&pool, &["upgrade", "--check", "--json"]).await;
    assert!(ok, "{err}\n{out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["has_manual_steps"], false);
    assert_eq!(report["pending"].as_array().unwrap().len(), 2);
    let jobs_lock = report["locked_tables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["table"] == "jobs")
        .expect("jobs table lock reported");
    assert_eq!(jobs_lock["lock"], "access_exclusive");
    assert!(
        jobs_lock["estimated_rows"].as_i64().unwrap() >= 3,
        "{jobs_lock}"
    );

    // 4. Pending manual migration (`20261121000375` sensitive permissions split) -> exit non-zero with docs/upgrade.md section.
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 20261121000375")
        .execute(&pool)
        .await
        .unwrap();
    let (ok, out, _err) = run_io(&pool, &["upgrade", "--check", "--json"]).await;
    assert!(!ok, "manual migration step must exit non-zero: {out}");
    let report: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(report["has_manual_steps"], true);
    assert!(
        report["upgrade_notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["heading"].as_str().unwrap().contains("append-only audit")),
        "{report}"
    );
    assert!(
        report["manual_steps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s.as_str().unwrap().contains("20261121000375")),
        "{report}"
    );
}
