//! Download your data: asking, building, the mail, the link and the
//! download, and who may do which.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use una_testkit::{Auth, Member, TestApp};

async fn app(pool: &PgPool) -> TestApp {
    TestApp::new(
        pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_export::ExportModule),
        ],
    )
    .await
}

const PDF: &[u8] = b"%PDF-1.7\n1 0 obj << >> endobj\ntrailer << >>\n%%EOF";

/// Asks for an export with a fresh confirmation and builds it.
async fn built(app: &TestApp, member: &Member) -> Value {
    app.confirm(member).await;
    let asked = app.post("/api/v1/me/export", &member.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    app.kernel.run_pending().await.unwrap();
    let mine = app.get("/api/v1/me/export", &member.auth).await;
    assert_eq!(mine.status, StatusCode::OK);
    assert_eq!(mine.body["export"]["state"], "ready", "{}", mine.body);
    mine.body["export"].clone()
}

fn unzip(bytes: &[u8]) -> zip::ZipArchive<Cursor<Vec<u8>>> {
    zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap()
}

fn entry(archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Vec<u8> {
    let mut file = archive
        .by_name(name)
        .unwrap_or_else(|_| panic!("no {name}"));
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    bytes
}

fn json_entry(archive: &mut zip::ZipArchive<Cursor<Vec<u8>>>, name: &str) -> Value {
    serde_json::from_slice(&entry(archive, name)).unwrap()
}

async fn exports_of(pool: &PgPool, member: &Member) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM exports WHERE account_id = $1")
        .bind(member.account_id.get())
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn an_export_is_built_mailed_and_downloaded(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let upload = app.upload(&ana.auth, "../../notes.pdf", PDF).await;
    assert_eq!(upload.status, StatusCode::CREATED, "{}", upload.body);
    let media = upload.body["id"].as_str().unwrap().to_owned();

    app.confirm(&ana).await;
    let asked = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
    assert_eq!(asked.body["state"], "building");
    assert_eq!(asked.body["download_url"], Value::Null);
    assert_eq!(asked.body["expires_at"], Value::Null);
    let waiting = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(waiting.body["export"]["state"], "building");
    assert!(
        waiting.body["next_request_at"].is_string(),
        "{}",
        waiting.body
    );

    // Delivered twice, as at least once may: built and mailed once.
    app.kernel.run_pending().await.unwrap();
    let mails: Vec<_> = app
        .emails()
        .await
        .into_iter()
        .filter(|m| m.subject.contains("ready to download"))
        .collect();
    assert_eq!(mails.len(), 1, "one mail");
    assert_eq!(mails[0].to, "ana@example.com");
    assert!(
        mails[0].body.contains("https://app.example/settings/data"),
        "{}",
        mails[0].body
    );
    assert!(
        !mails[0].body.contains("signature"),
        "the mail carries no link to the file"
    );

    let ready = app.get("/api/v1/me/export", &ana.auth).await.body["export"].clone();
    assert_eq!(ready["state"], "ready");
    assert!(ready["size"].as_i64().unwrap() > 0);
    assert!(ready["expires_at"].is_string());
    let link = ready["download_url"].as_str().unwrap().to_owned();
    let (status, headers, bytes) = app.raw_as(&link, &ana.auth).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/zip");
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment;")
    );
    assert_eq!(bytes.len() as i64, ready["size"].as_i64().unwrap());

    let mut archive = unzip(&bytes);
    let manifest = json_entry(&mut archive, "manifest.json");
    assert_eq!(manifest["account"], json!(ana.account_id));
    for part in ["account.json", "audit.json", "graph.json", "media.json"] {
        assert!(
            manifest["parts"].as_array().unwrap().contains(&json!(part)),
            "{manifest}"
        );
    }
    let account = json_entry(&mut archive, "account.json");
    assert_eq!(account["account"]["email"], "ana@example.com");
    assert_eq!(account["account"]["has_password"], true);
    assert_eq!(account["profiles"][0]["handle"], "ana");
    assert!(!account["sessions"].as_array().unwrap().is_empty());
    // Uploads go in as uploaded, named by id; the name typed is listed.
    let listed = json_entry(&mut archive, "media.json");
    assert_eq!(listed["uploads"][0]["id"], json!(media));
    assert_eq!(listed["uploads"][0]["uploaded_as"], "notes.pdf");
    let path = format!("files/{media}.pdf");
    assert_eq!(listed["uploads"][0]["file"], json!(path));
    assert_eq!(entry(&mut archive, &path), PDF);
    // Asking is recorded about the account, and so is the download.
    let audit = json_entry(&mut archive, "audit.json");
    let asked_row = audit["about_you"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["action"] == "account.export")
        .expect("the request is in the log");
    assert_eq!(asked_row["by"], "you");
    let downloads: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM admin_audit WHERE action = 'account.export_download' AND subject_account_id = $1",
    )
    .bind(ana.account_id.get())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(downloads, 1);

    // The parts made on the way are gone; the archive alone is kept.
    let dir = std::path::Path::new(
        &app.state()
            .config()
            .section::<una_media::MediaConfig>("media")
            .unwrap()
            .local_path,
    )
    .join("exports")
    .join(ready["id"].as_str().unwrap());
    let kept: Vec<String> = walk(&dir);
    assert_eq!(kept, vec!["data.zip".to_owned()], "{kept:?}");
}

fn walk(dir: &std::path::Path) -> Vec<String> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            all.extend(walk(&path));
        } else {
            all.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    all.sort();
    all
}

/// The mail goes to the address the account has when it's sent, and to no one
/// once the account is deleted; one not confirmed yet gets it as well.
#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_mail_goes_to_the_address_the_account_has_then(pool: PgPool) {
    let app = app(&pool).await;
    for (name, confirmed, change, told) in [
        (
            "ana",
            true,
            "UPDATE accounts SET email = 'ana@new.example' WHERE id = $1",
            Some("ana@new.example"),
        ),
        (
            "bob",
            true,
            "UPDATE accounts SET status = 'deleted' WHERE id = $1",
            None,
        ),
        (
            "cyd",
            false,
            "UPDATE accounts SET locale = locale WHERE id = $1",
            Some("cyd@example.com"),
        ),
    ] {
        let member = app.member(name).await;
        app.confirm(&member).await;
        app.post("/api/v1/me/export", &member.auth, json!({}))
            .await
            .assert_status(StatusCode::ACCEPTED);
        let sent = app.state().ext::<una_mail::Mailer>().captured().len();
        sqlx::query("INSERT INTO paused_job_kinds (kind) VALUES ('mail.send')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE accounts SET email_verified_at = CASE WHEN $2 THEN now() END WHERE id = $1",
        )
        .bind(member.account_id.get())
        .bind(confirmed)
        .execute(&pool)
        .await
        .unwrap();
        app.kernel.run_pending().await.unwrap();
        sqlx::query(change)
            .bind(member.account_id.get())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("DELETE FROM paused_job_kinds")
            .execute(&pool)
            .await
            .unwrap();
        let mails = app.emails().await;
        let ready: Vec<&str> = mails[sent..]
            .iter()
            .filter(|m| m.subject.contains("ready to download"))
            .map(|m| m.to.as_str())
            .collect();
        assert_eq!(ready, Vec::from_iter(told), "{name}");
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn asking_takes_a_session_and_a_recent_confirmation(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    for (method, uri) in [
        ("POST", "/api/v1/me/export"),
        ("GET", "/api/v1/me/export"),
        (
            "GET",
            "/api/v1/me/export/download?id=1&expires=1&signature=x",
        ),
    ] {
        let reply = app
            .call(method.parse().unwrap(), uri, &Auth::None, None)
            .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    let unconfirmed = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    unconfirmed.assert_problem(StatusCode::FORBIDDEN, "confirmation_required");
    assert_eq!(exports_of(&pool, &ana).await, 0);
    let none = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(
        none.body,
        json!({ "export": null, "next_request_at": null })
    );
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn once_a_day_but_a_failed_one_doesnt_count(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let first = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(first.status, StatusCode::ACCEPTED);
    let (again, headers) = app
        .call_with(
            "POST".parse().unwrap(),
            "/api/v1/me/export",
            &ana.auth,
            Some(json!({})),
            &[],
        )
        .await;
    assert_eq!(again.status, StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = headers["retry-after"].to_str().unwrap().parse().unwrap();
    assert!((86_000..=86_400).contains(&wait), "{wait}");

    // Built, it still counts for the day.
    app.kernel.run_pending().await.unwrap();
    let ready = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(ready.status, StatusCode::TOO_MANY_REQUESTS);

    // A failed one leaves the way open at once.
    sqlx::query(
        "UPDATE exports SET state = 'failed', storage_key = NULL, ready_at = NULL, failed_at = now()",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let open = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(open.body["export"]["state"], "failed");
    assert_eq!(open.body["next_request_at"], Value::Null);
    let retried = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(retried.status, StatusCode::ACCEPTED, "{}", retried.body);

    // And a day after the last, another may be asked for.
    app.kernel.run_pending().await.unwrap();
    sqlx::query("UPDATE exports SET requested_at = now() - interval '25 hours'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let tomorrow = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(tomorrow.status, StatusCode::ACCEPTED, "{}", tomorrow.body);
    assert_eq!(exports_of(&pool, &ana).await, 3);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn the_link_is_the_accounts_own_and_short_lived(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    let export = built(&app, &ana).await;
    let link = export["download_url"].as_str().unwrap().to_owned();

    // Another account's session can't use it, nor a guest.
    assert_eq!(app.raw_as(&link, &bea.auth).await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        app.raw_as(&link, &Auth::None).await.0,
        StatusCode::UNAUTHORIZED
    );
    // Nor another export's id, a changed time or a signature made up.
    let other = link.replace(export["id"].as_str().unwrap(), "123");
    assert_eq!(app.raw_as(&other, &ana.auth).await.0, StatusCode::NOT_FOUND);
    let (base, signature) = link.split_once("&signature=").unwrap();
    let longer = format!(
        "{}&signature={signature}",
        base.replace("expires=", "expires=9")
    );
    assert_eq!(
        app.raw_as(&longer, &ana.auth).await.0,
        StatusCode::NOT_FOUND
    );
    // Bea's own export answers nothing of Ana's.
    let beas = built(&app, &bea).await;
    let crossed = beas["download_url"]
        .as_str()
        .unwrap()
        .replace(beas["id"].as_str().unwrap(), export["id"].as_str().unwrap());
    assert_eq!(
        app.raw_as(&crossed, &bea.auth).await.0,
        StatusCode::NOT_FOUND
    );

    // A link stops working after ten minutes; a new one is asked for.
    assert_eq!(app.raw_as(&link, &ana.auth).await.0, StatusCode::OK);
    app.clock.advance(chrono::Duration::minutes(11));
    assert_eq!(app.raw_as(&link, &ana.auth).await.0, StatusCode::NOT_FOUND);
    let fresh = app.get("/api/v1/me/export", &ana.auth).await.body["export"]["download_url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(app.raw_as(&fresh, &ana.auth).await.0, StatusCode::OK);

    // Past its days the export is gone, link or not.
    sqlx::query(
        "UPDATE exports SET expires_at = now() - interval '1 minute' WHERE account_id = $1",
    )
    .bind(ana.account_id.get())
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    assert_eq!(app.raw_as(&fresh, &ana.auth).await.0, StatusCode::NOT_FOUND);
    let gone = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(gone.body["export"], Value::Null);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn expired_exports_are_pruned_with_their_files(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let export = built(&app, &ana).await;
    let dir = std::path::Path::new(
        &app.state()
            .config()
            .section::<una_media::MediaConfig>("media")
            .unwrap()
            .local_path,
    )
    .join("exports")
    .join(export["id"].as_str().unwrap());
    assert!(dir.join("data.zip").exists());
    // A build that never finishes is marked failed after a day.
    sqlx::query("INSERT INTO exports (id, account_id) VALUES (5, $1)")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let left = async || -> Vec<(i64, String)> {
        app.kernel.run_pending().await.unwrap();
        sqlx::query_as("SELECT id, state::text FROM exports ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap()
    };
    let stuck = (5, "failed".to_owned());
    let ready = export["id"].as_str().unwrap().parse().unwrap();
    // The prune runs hourly.
    app.travel(Duration::from_hours(25)).await;
    assert_eq!(left().await, [stuck.clone(), (ready, "ready".to_owned())]);
    assert!(dir.join("data.zip").exists());

    app.travel(Duration::from_hours(24 * 6)).await;
    assert_eq!(left().await, [stuck]);
    assert!(!dir.join("data.zip").exists(), "the archive went with it");
}

fn export_dir(app: &TestApp, id: &str) -> std::path::PathBuf {
    std::path::Path::new(
        &app.state()
            .config()
            .section::<una_media::MediaConfig>("media")
            .unwrap()
            .local_path,
    )
    .join("exports")
    .join(id)
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_member_deletes_their_copy_early(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let bea = app.member("bea").await;
    let cy = app.member("cyril").await;

    // A guest can't; with nothing kept there's nothing to delete.
    let guest = app.delete("/api/v1/me/export", &Auth::None).await;
    assert_eq!(guest.status, StatusCode::UNAUTHORIZED);
    let nothing = app.delete("/api/v1/me/export", &ana.auth).await;
    assert_eq!(nothing.status, StatusCode::NOT_FOUND, "{}", nothing.body);

    // Two of Ana's copies kept: one from three days ago and today's.
    let older = built(&app, &ana).await;
    sqlx::query("UPDATE exports SET requested_at = now() - interval '3 days' WHERE id = $1")
        .bind(older["id"].as_str().unwrap().parse::<i64>().unwrap())
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let export = built(&app, &ana).await;
    let link = export["download_url"].as_str().unwrap().to_owned();
    assert_eq!(exports_of(&pool, &ana).await, 2);

    // Another account's delete is about its own, and leaves Ana's be.
    let theirs = app.delete("/api/v1/me/export", &bea.auth).await;
    assert_eq!(theirs.status, StatusCode::NOT_FOUND);
    assert_eq!(app.raw_as(&link, &ana.auth).await.0, StatusCode::OK);

    // One being built can't go yet.
    app.confirm(&cy).await;
    let asked = app.post("/api/v1/me/export", &cy.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED);
    let building = app.delete("/api/v1/me/export", &cy.auth).await;
    building.assert_problem(StatusCode::CONFLICT, "export_in_progress");
    assert_eq!(exports_of(&pool, &cy).await, 1);

    // Ana's: every copy goes, the files first, the link with them, and no
    // older one shows instead. No confirmation is asked for.
    let deleted = app.delete("/api/v1/me/export", &ana.auth).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    assert_eq!(exports_of(&pool, &ana).await, 0);
    for id in [&older["id"], &export["id"]] {
        let dir = export_dir(&app, id.as_str().unwrap());
        assert!(walk(&dir).is_empty(), "{:?}", walk(&dir));
    }
    assert_eq!(app.raw_as(&link, &ana.auth).await.0, StatusCode::NOT_FOUND);
    let after = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(after.body["export"], Value::Null, "{}", after.body);
    // The day still counts: no Delete and Ask again around it.
    assert!(after.body["next_request_at"].is_string(), "{}", after.body);
    app.confirm(&ana).await;
    let again = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(
        again.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        again.body
    );
    // A second delete finds nothing.
    let twice = app.delete("/api/v1/me/export", &ana.auth).await;
    assert_eq!(twice.status, StatusCode::NOT_FOUND);
    // Recorded about the account, naming both.
    let recorded: Vec<Value> = sqlx::query_scalar(
        "SELECT details FROM admin_audit WHERE action = 'account.export_delete' AND subject_account_id = $1",
    )
    .bind(ana.account_id.get())
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0]["exports"].as_array().unwrap().len(), 2);

    // A day after the one deleted, another may be asked for.
    sqlx::query("UPDATE export_deleted SET requested_at = now() - interval '25 hours'")
        .execute(&pool)
        .await
        .unwrap();
    app.sync().await;
    let open = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(open.body["next_request_at"], Value::Null, "{}", open.body);
    let tomorrow = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(tomorrow.status, StatusCode::ACCEPTED, "{}", tomorrow.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn deleting_a_failed_copy_leaves_the_day_open(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    built(&app, &ana).await;
    sqlx::query(
        "UPDATE exports SET state = 'failed', storage_key = NULL, ready_at = NULL, failed_at = now()",
    )
    .execute(&pool)
    .await
    .unwrap();
    app.sync().await;
    let deleted = app.delete("/api/v1/me/export", &ana.auth).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    let open = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(
        open.body,
        json!({ "export": null, "next_request_at": null })
    );
    app.confirm(&ana).await;
    let asked = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED, "{}", asked.body);
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_deleted_account_takes_its_exports(pool: PgPool) {
    let app = app(&pool).await;
    let ana = app.member("ana").await;
    let export = built(&app, &ana).await;
    let link = export["download_url"].as_str().unwrap().to_owned();
    // An earlier copy she deleted herself, still counting toward its day.
    sqlx::query("INSERT INTO export_deleted (account_id, requested_at) VALUES ($1, now())")
        .bind(ana.account_id.get())
        .execute(&pool)
        .await
        .unwrap();
    let deleted = app
        .post(
            "/api/v1/me/delete",
            &ana.auth,
            json!({ "current_password": "a long passphrase" }),
        )
        .await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{}", deleted.body);
    app.kernel.run_pending().await.unwrap();
    assert_eq!(exports_of(&pool, &ana).await, 0);
    let remembered: i64 =
        sqlx::query_scalar("SELECT count(*) FROM export_deleted WHERE account_id = $1")
            .bind(ana.account_id.get())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(remembered, 0, "when it last asked goes with the account");
    let dir = std::path::Path::new(
        &app.state()
            .config()
            .section::<una_media::MediaConfig>("media")
            .unwrap()
            .local_path,
    )
    .join("exports")
    .join(export["id"].as_str().unwrap());
    assert!(walk(&dir).is_empty(), "no file of it is left");
    assert_eq!(
        app.raw_as(&link, &ana.auth).await.0,
        StatusCode::UNAUTHORIZED
    );
}

/// A source that always fails, as storage or a module might.
struct Broken;

impl una_identity::export::ExportSource for Broken {
    fn name(&self) -> &'static str {
        "broken"
    }

    fn export<'a>(
        &'a self,
        _state: &'a una_kernel::AppState,
        _scope: &'a una_identity::export::ExportScope,
    ) -> futures::future::BoxFuture<'a, una_core::Result<una_identity::export::ExportPart>> {
        Box::pin(async { Err(una_core::Error::Internal(anyhow::anyhow!("broken"))) })
    }
}

struct BrokenModule;

impl una_kernel::Module for BrokenModule {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "broken",
            version: "0",
            core: true,
            depends_on: &["export"],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.install(|state: una_kernel::AppState| async move {
            state
                .ext::<una_identity::export::ExportSources>()
                .install(Arc::new(Broken))
        });
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_build_that_keeps_failing_ends_failed(pool: PgPool) {
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_export::ExportModule),
            Arc::new(BrokenModule),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let asked = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED);
    for _ in 0..3 {
        let _ = app.kernel.run_pending().await;
        // Its retries wait; these don't.
        sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'export.build'")
            .execute(&pool)
            .await
            .unwrap();
    }
    app.kernel.run_pending().await.unwrap();
    let failed = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(failed.body["export"]["state"], "failed", "{}", failed.body);
    assert_eq!(failed.body["export"]["download_url"], Value::Null);
    assert_eq!(failed.body["next_request_at"], Value::Null);
    // The parts it made are gone with it.
    let dir = std::path::Path::new(
        &app.state()
            .config()
            .section::<una_media::MediaConfig>("media")
            .unwrap()
            .local_path,
    )
    .join("exports")
    .join(failed.body["export"]["id"].as_str().unwrap());
    assert!(walk(&dir).is_empty());
}

static COUNTED: AtomicUsize = AtomicUsize::new(0);
static FLAKY: AtomicUsize = AtomicUsize::new(0);

/// A source that counts how often it is asked; it sorts before `flaky`.
struct Counted;

impl una_identity::export::ExportSource for Counted {
    fn name(&self) -> &'static str {
        "aaa_counted"
    }

    fn export<'a>(
        &'a self,
        _state: &'a una_kernel::AppState,
        _scope: &'a una_identity::export::ExportScope,
    ) -> futures::future::BoxFuture<'a, una_core::Result<una_identity::export::ExportPart>> {
        COUNTED.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(una_identity::export::ExportPart::default()) })
    }
}

/// A source that fails the first time, as storage down for a moment would.
struct Flaky;

impl una_identity::export::ExportSource for Flaky {
    fn name(&self) -> &'static str {
        "flaky"
    }

    fn export<'a>(
        &'a self,
        _state: &'a una_kernel::AppState,
        _scope: &'a una_identity::export::ExportScope,
    ) -> futures::future::BoxFuture<'a, una_core::Result<una_identity::export::ExportPart>> {
        let first = FLAKY.fetch_add(1, Ordering::SeqCst) == 0;
        Box::pin(async move {
            if first {
                Err(una_core::Error::Internal(anyhow::anyhow!("not now")))
            } else {
                Ok(una_identity::export::ExportPart::default())
            }
        })
    }
}

struct FlakyModule;

impl una_kernel::Module for FlakyModule {
    fn manifest(&self) -> una_kernel::Manifest {
        una_kernel::Manifest {
            name: "flaky",
            version: "0",
            core: true,
            depends_on: &["export"],
        }
    }

    fn register(&self, r: &mut una_kernel::Registrar<'_>) {
        r.install(|state: una_kernel::AppState| async move {
            let sources = state.ext::<una_identity::export::ExportSources>();
            sources.install(Arc::new(Counted))?;
            sources.install(Arc::new(Flaky))
        });
    }
}

#[sqlx::test(migrator = "una_db::MIGRATOR")]
async fn a_build_that_stopped_carries_on_with_the_parts_left(pool: PgPool) {
    let app = TestApp::new(
        &pool,
        vec![
            Arc::new(una_graph::GraphModule),
            Arc::new(una_content::ContentModule),
            Arc::new(una_media::MediaModule),
            Arc::new(una_export::ExportModule),
            Arc::new(FlakyModule),
        ],
    )
    .await;
    let ana = app.member("ana").await;
    app.confirm(&ana).await;
    let asked = app.post("/api/v1/me/export", &ana.auth, json!({})).await;
    assert_eq!(asked.status, StatusCode::ACCEPTED);
    let _ = app.kernel.run_pending().await;
    let parts: Vec<String> = sqlx::query_scalar("SELECT unnest(parts_done) FROM exports")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(parts.contains(&"aaa_counted".to_owned()), "{parts:?}");
    assert!(!parts.contains(&"flaky".to_owned()), "{parts:?}");
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'export.build'")
        .execute(&pool)
        .await
        .unwrap();
    app.kernel.run_pending().await.unwrap();
    let ready = app.get("/api/v1/me/export", &ana.auth).await;
    assert_eq!(ready.body["export"]["state"], "ready", "{}", ready.body);
    assert_eq!(
        COUNTED.load(Ordering::SeqCst),
        1,
        "the part made before the stop isn't made again"
    );
    let mails = app
        .emails()
        .await
        .into_iter()
        .filter(|m| m.subject.contains("ready to download"))
        .count();
    assert_eq!(mails, 1);
}
