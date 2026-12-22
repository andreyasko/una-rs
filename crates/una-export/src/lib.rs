//! Download your data (docs/web-member-settings.md, S3): a member asks for
//! a copy of what the site holds about their account (`POST /me/export`,
//! once a day, with this session's recent confirmation), a heavy job builds
//! it in the background, a mail says when it's ready, and the account's own
//! sessions download it for `export.keep_days` through a short-lived signed
//! link (`GET /me/export`), after which it is deleted (or sooner, when they
//! delete it themselves with `DELETE /me/export`).
//!
//! What goes in is each module's to say: the sources installed in
//! [`una_identity::export::ExportSources`], each a part of the archive
//! (`<name>.json`), with the files the parts name (the account's uploads)
//! under `files/`, `people.json` for the others they name, and
//! `manifest.json`. The build writes each part to storage as it is made and
//! records it, so a build that stops carries on with the parts left.

mod api;
mod archive;
mod build;

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use una_core::Id;
use una_kernel::{AppState, Envelope, Job, Manifest, Module, Registrar};

pub use api::{DataExport, ExportState, MyExport};

pub struct ExportModule;

impl Module for ExportModule {
    fn manifest(&self) -> Manifest {
        Manifest {
            name: "export",
            version: env!("CARGO_PKG_VERSION"),
            core: true,
            depends_on: &["identity", "media", "mail"],
        }
    }

    fn register(&self, r: &mut Registrar<'_>) {
        r.requires::<una_identity::export::ExportSources>();
        r.requires::<una_media::Storage>();
        r.config::<ExportConfig>("export");
        r.extension(|state: AppState| async move { Exports::new(&state) });
        r.job::<build::Build>();
        r.job::<Prune>();
        r.cron("export.prune", "0 23 * * * *", Prune);
        // An account that goes takes its exports with it, files and all.
        r.on(
            "forget_account",
            |state: AppState, e: Envelope<una_identity::events::ProfileDeleted>| async move {
                if e.event.account_deleted {
                    forget_account(&state, e.event.account_id).await?;
                }
                Ok(())
            },
        );
        r.routes(api::routes());
        r.translations("en", include_str!("../i18n/en.json"));
        r.translations("ru", include_str!("../i18n/ru.json"));
    }
}

/// The `[export]` configuration section.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportConfig {
    /// Days an export is kept once ready (or failed), 1 to 90.
    pub keep_days: u32,
    /// How long a download link from `GET /me/export` works, in seconds.
    pub link_ttl_secs: u64,
    /// The most of the account's uploads one archive carries, in megabytes;
    /// the newest go in first, and the manifest names those left out.
    pub max_files_mb: u64,
    /// Where the archive is put together before it goes to storage; the
    /// system's temporary directory when unset.
    pub work_dir: Option<String>,
}

impl Default for ExportConfig {
    fn default() -> Self {
        Self {
            keep_days: 7,
            link_ttl_secs: 600,
            max_files_mb: 10_240,
            work_dir: None,
        }
    }
}

/// The configuration and the key that signs download links.
pub(crate) struct Exports {
    pub(crate) config: ExportConfig,
    key: [u8; 32],
    public_url: String,
}

impl Exports {
    fn new(state: &AppState) -> anyhow::Result<Self> {
        let config: ExportConfig = state.config().section("export")?;
        anyhow::ensure!(
            (1..=90).contains(&config.keep_days),
            "export.keep_days must be 1 to 90"
        );
        anyhow::ensure!(
            (30..=86_400).contains(&config.link_ttl_secs),
            "export.link_ttl_secs must be 30 to 86400"
        );
        anyhow::ensure!(
            config.max_files_mb >= 1,
            "export.max_files_mb must be 1 or more"
        );
        let mut hasher = Sha256::new();
        hasher.update(b"una.export.v1\0");
        hasher.update(state.config().secret_key.as_bytes());
        Ok(Self {
            config,
            key: hasher.finalize().into(),
            public_url: state
                .config()
                .http
                .public_url
                .trim_end_matches('/')
                .to_owned(),
        })
    }

    pub(crate) fn keep(&self) -> Duration {
        Duration::from_secs(u64::from(self.config.keep_days) * 86_400)
    }

    /// A link to download `export` of `account`, working until `expires`
    /// (Unix seconds), and only for that account's sessions.
    pub(crate) fn link(&self, export: Id, account: Id, expires: i64) -> String {
        format!(
            "{}/api/v1/me/export/download?id={export}&expires={expires}&signature={}",
            self.public_url,
            self.sign(export, account, expires),
        )
    }

    /// Whether a link's signature is this account's for this export, and
    /// it still works at `now` (Unix seconds, the app's clock).
    pub(crate) fn verify(
        &self,
        export: Id,
        account: Id,
        expires: i64,
        signature: &str,
        now: i64,
    ) -> bool {
        expires >= now
            && bool::from(
                self.sign(export, account, expires)
                    .as_bytes()
                    .ct_eq(signature.as_bytes()),
            )
    }

    fn sign(&self, export: Id, account: Id, expires: i64) -> String {
        let mut mac =
            <Hmac<Sha256> as KeyInit>::new_from_slice(&self.key).unwrap_or_else(|_| unreachable!());
        mac.update(format!("download\n{export}\n{account}\n{expires}").as_bytes());
        URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
    }
}

/// Where an export's objects are kept in media's storage.
pub(crate) fn prefix(export: Id) -> String {
    format!("exports/{export}")
}

/// Exports pruned per statement.
const PRUNE_BATCH: u64 = 100;

/// Deletes exports past their time, with their files, and marks failed a
/// build that has not finished in a day (its job gave up). Hourly.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
struct Prune;

impl Job for Prune {
    const KIND: &'static str = "export.prune";

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let db = state.db().rw();
        let keep = state.ext::<Exports>().keep().as_secs_f64();
        let stuck = sqlx::query_scalar!(
            r#"UPDATE exports SET state = 'failed', failed_at = now(),
                      expires_at = now() + make_interval(secs => $1)
               WHERE state = 'building' AND requested_at < now() - interval '1 day'
               RETURNING id AS "id: Id""#,
            keep,
        )
        .fetch_all(db)
        .await?;
        for id in &stuck {
            build::delete_objects(&state, *id).await?;
            metrics::counter!("una_export_builds_total", "outcome" => "failed").increment(1);
        }
        una_kernel::jobs::in_batches(PRUNE_BATCH, Duration::from_mins(1), || async {
            let due = sqlx::query_scalar!(
                r#"SELECT id AS "id: Id" FROM exports
                   WHERE expires_at < now() ORDER BY expires_at LIMIT $1"#,
                PRUNE_BATCH as i64,
            )
            .fetch_all(db)
            .await?;
            forget(&state, &due).await
        })
        .await?;
        Ok(())
    }
}

/// Deletes the exports of an account that was deleted, files first. Its
/// profiles' events each ask, so the second asks for nothing.
async fn forget_account(state: &AppState, account: Id) -> anyhow::Result<()> {
    let all = sqlx::query_scalar!(
        r#"SELECT id AS "id: Id" FROM exports WHERE account_id = $1"#,
        account.get(),
    )
    .fetch_all(state.db().rw())
    .await?;
    let gone = forget(state, &all).await?;
    // The account's row stays, marked deleted: when it last asked goes too.
    sqlx::query!(
        "DELETE FROM export_deleted WHERE account_id = $1",
        account.get()
    )
    .execute(state.db().rw())
    .await?;
    anyhow::ensure!(
        gone as usize == all.len(),
        "some of an account's exports kept their files"
    );
    Ok(())
}

/// Deletes each export's objects and then its row; one whose objects
/// couldn't be deleted keeps its row, so the next run tries again. The
/// count is of the rows deleted.
async fn forget(state: &AppState, exports: &[Id]) -> sqlx::Result<u64> {
    let mut gone = Vec::with_capacity(exports.len());
    for id in exports {
        match build::delete_objects(state, *id).await {
            Ok(()) => gone.push(id.get()),
            Err(e) => tracing::warn!(export = %id, error = %e, "couldn't delete an export's files"),
        }
    }
    let done = sqlx::query!("DELETE FROM exports WHERE id = ANY($1)", &gone)
        .execute(state.db().rw())
        .await?;
    Ok(done.rows_affected())
}
