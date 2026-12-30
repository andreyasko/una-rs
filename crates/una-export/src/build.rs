//! The build of one export (`export.build`): each source's part, written to
//! storage and recorded as it is made, then the archive put together from
//! the parts and the files they name, stored, and the account told.
//!
//! A build that stops (a worker gone, storage down) carries on from the
//! parts recorded; a build that has already finished does nothing, so the
//! job may run any number of times. Its third failed run marks the export
//! failed, and its parts go.

use std::time::Instant;

use anyhow::Context;
use chrono::{DateTime, Utc};
use futures::{StreamExt, TryStreamExt};
use object_store::ObjectStoreExt;
use object_store::path::Path as StorePath;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use una_core::Id;
use una_identity::export::{ExportPart, ExportSources};
use una_kernel::{AppState, Job};
use una_media::Storage;

use crate::Exports;
use crate::archive::Writer;

/// Runs of one build before it's marked failed.
const TRIES: i32 = 3;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Build {
    pub(crate) export: Id,
}

impl Job for Build {
    const KIND: &'static str = "export.build";
    // More than `TRIES`, so the run that finds them spent marks it failed.
    const MAX_ATTEMPTS: i32 = TRIES + 2;
    const HEAVY: bool = true;

    async fn run(self, state: AppState) -> anyhow::Result<()> {
        let Some(row) = sqlx::query!(
            r#"UPDATE exports SET attempts = attempts + 1
               WHERE id = $1 AND state = 'building'
               RETURNING account_id AS "account_id: Id", attempts, parts_done, requested_at"#,
            self.export.get(),
        )
        .fetch_optional(state.db().rw())
        .await?
        else {
            // Built, failed or gone: nothing to do.
            return Ok(());
        };
        if row.attempts > TRIES {
            return fail(&state, self.export).await;
        }
        let started = Instant::now();
        match build(
            &state,
            self.export,
            row.account_id,
            row.parts_done,
            row.requested_at,
        )
        .await
        {
            Ok(()) => {
                metrics::histogram!("una_export_build_duration_seconds")
                    .record(started.elapsed().as_secs_f64());
                Ok(())
            }
            Err(e) if row.attempts >= TRIES => {
                tracing::warn!(export = %self.export, error = %e, "an export failed");
                fail(&state, self.export).await
            }
            Err(e) => Err(e),
        }
    }
}

async fn build(
    state: &AppState,
    export: Id,
    account: Id,
    mut done: Vec<String>,
    requested_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    if !account_active(state, account).await? {
        return forget_one(state, export).await;
    }
    let store = state.ext::<Storage>().objects().clone();
    let scope = una_identity::export::scope(state, account).await?;
    let sources = state.ext::<ExportSources>().all();
    for source in &sources {
        let name = source.name();
        if done.iter().any(|d| d == name) {
            continue;
        }
        let part = source
            .export(state, &scope)
            .await
            .with_context(|| format!("export source `{name}`"))?;
        store
            .put(&part_path(export, name), serde_json::to_vec(&part)?.into())
            .await?;
        sqlx::query!(
            "UPDATE exports SET parts_done = array_append(parts_done, $2)
             WHERE id = $1 AND state = 'building' AND NOT ($2 = ANY(parts_done))",
            export.get(),
            name,
        )
        .execute(state.db().rw())
        .await?;
        done.push(name.to_owned());
    }

    // The archive, from the parts as stored: the same whichever run made
    // them.
    let mut parts = Vec::with_capacity(sources.len());
    for source in &sources {
        let name = source.name();
        let bytes = store.get(&part_path(export, name)).await?.bytes().await?;
        let part: ExportPart = serde_json::from_slice(&bytes)?;
        parts.push((name, part));
    }
    let config = &state.ext::<Exports>().config;
    let writer = Writer::start(config.work_dir.clone().map(Into::into), Utc::now());
    let filled = fill(state, &writer, &store, &scope, &parts, requested_at).await;
    let file = writer.finish().await;
    filled?;
    let file = file?;
    let size = file.metadata()?.len();

    let key = format!("{}/data.zip", crate::prefix(export));
    let mut upload =
        object_store::buffered::BufWriter::new(store.clone(), StorePath::from(key.as_str()));
    let mut file = tokio::fs::File::from_std(file);
    tokio::io::copy(&mut file, &mut upload).await?;
    upload.shutdown().await?;

    let keep = state.ext::<Exports>().keep().as_secs_f64();
    let mut tx = state.db().rw().begin().await?;
    let ready = sqlx::query!(
        r#"UPDATE exports SET state = 'ready', storage_key = $2, size = $3, ready_at = now(),
                  expires_at = now() + make_interval(secs => $4)
           WHERE id = $1 AND state = 'building'
           RETURNING expires_at AS "expires_at!""#,
        export.get(),
        key,
        size as i64,
        keep,
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(ready) = ready {
        tell(state, &mut tx, export, account, ready.expires_at).await?;
    }
    tx.commit().await?;
    for source in &sources {
        // Best effort: the prune deletes whatever is left with the export.
        let _ = store.delete(&part_path(export, source.name())).await;
    }
    metrics::counter!("una_export_builds_total", "outcome" => "ready").increment(1);
    // An account deleted while this ran: its deletion's cleanup may have
    // looked before the archive was there.
    if !account_active(state, account).await? {
        forget_one(state, export).await?;
    }
    Ok(())
}

/// Writes the archive: the manifest, each part, the people they name, then
/// the files, newest first, until `max_files_mb`.
async fn fill(
    state: &AppState,
    writer: &Writer,
    store: &std::sync::Arc<dyn object_store::ObjectStore>,
    scope: &una_identity::export::ExportScope,
    parts: &[(&'static str, ExportPart)],
    requested_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let config = &state.ext::<Exports>().config;
    let budget = config.max_files_mb.saturating_mul(1024 * 1024);
    let mut files: Vec<&una_identity::export::ExportFile> =
        parts.iter().flat_map(|(_, part)| &part.files).collect();
    // Paths are made of ids, which are time-ordered: the newest first.
    files.sort_by(|a, b| b.path.cmp(&a.path));
    let mut used: u64 = 0;
    let mut carried = Vec::new();
    let mut left_out = Vec::new();
    for file in files {
        let size = file.size.max(0) as u64;
        if used.saturating_add(size) <= budget {
            used += size;
            carried.push(file);
        } else {
            left_out.push(
                serde_json::json!({ "file": file.path, "size": file.size, "why": "too_large" }),
            );
        }
    }
    let mut people: Vec<Id> = parts
        .iter()
        .flat_map(|(_, part)| part.people.iter().copied())
        .filter(|id| !scope.profiles.contains(id))
        .collect();
    people.sort();
    people.dedup();

    let mut missing = Vec::new();
    // The files first, so the manifest can say which storage no longer had.
    for file in &carried {
        let object = match store.get(&StorePath::from(file.storage_key.as_str())).await {
            Ok(object) => object,
            Err(object_store::Error::NotFound { .. }) => {
                missing.push(serde_json::json!({ "file": file.path, "why": "missing" }));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        writer.start_file(&file.path, object.meta.size).await?;
        let mut stream = object.into_stream().map_err(anyhow::Error::from).boxed();
        while let Some(chunk) = stream.next().await {
            writer.data(chunk?).await?;
        }
    }
    for (name, part) in parts {
        writer.json(&format!("{name}.json"), &part.data).await?;
    }
    writer
        .json(
            "people.json",
            &una_identity::export::people(state, scope, &people).await?,
        )
        .await?;
    let site = state
        .settings()
        .get::<una_kernel::SiteSettings>()
        .name
        .clone();
    writer
        .json(
            "manifest.json",
            &serde_json::json!({
                "site": site,
                "account": scope.account,
                "profiles": scope.profiles,
                "requested_at": requested_at,
                "made_at": Utc::now(),
                "parts": parts.iter().map(|(name, _)| format!("{name}.json")).collect::<Vec<_>>(),
                "files": carried.iter().map(|f| &f.path).collect::<Vec<_>>(),
                "left_out": left_out.into_iter().chain(missing).collect::<Vec<_>>(),
            }),
        )
        .await?;
    Ok(())
}

fn part_path(export: Id, name: &str) -> StorePath {
    StorePath::from(format!("{}/parts/{name}.json", crate::prefix(export)))
}

async fn account_active(state: &AppState, account: Id) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar!(
        r#"SELECT status::text <> 'deleted' AS "active!" FROM accounts WHERE id = $1"#,
        account.get(),
    )
    .fetch_optional(state.db().rw())
    .await?
    .unwrap_or(false))
}

/// Marks a build failed and deletes what it had made.
async fn fail(state: &AppState, export: Id) -> anyhow::Result<()> {
    let keep = state.ext::<Exports>().keep().as_secs_f64();
    let failed = sqlx::query!(
        "UPDATE exports SET state = 'failed', failed_at = now(),
                expires_at = now() + make_interval(secs => $2)
         WHERE id = $1 AND state = 'building'",
        export.get(),
        keep,
    )
    .execute(state.db().rw())
    .await?;
    // Only the run that failed it cleans up: another may have finished it.
    if failed.rows_affected() == 0 {
        return Ok(());
    }
    metrics::counter!("una_export_builds_total", "outcome" => "failed").increment(1);
    delete_objects(state, export).await
}

async fn forget_one(state: &AppState, export: Id) -> anyhow::Result<()> {
    delete_objects(state, export).await?;
    sqlx::query!("DELETE FROM exports WHERE id = $1", export.get())
        .execute(state.db().rw())
        .await?;
    Ok(())
}

/// Deletes every object of `export`: its parts and its archive.
pub(crate) async fn delete_objects(state: &AppState, export: Id) -> anyhow::Result<()> {
    let store = state.ext::<Storage>().objects().clone();
    let prefix = StorePath::from(crate::prefix(export));
    let keys: Vec<StorePath> = store
        .list(Some(&prefix))
        .map_ok(|meta| meta.location)
        .try_collect()
        .await?;
    for key in keys {
        match store.delete(&key).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Mails the account that its export is ready, once whatever runs it: the
/// mail is keyed by the export.
async fn tell(
    state: &AppState,
    conn: &mut sqlx::PgConnection,
    export: Id,
    account: Id,
    expires_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let to = sqlx::query!(
        r#"SELECT a.email::text AS "email!", a.locale,
                  a.status = 'active' AND a.email_verified_at IS NOT NULL AS "reachable!",
                  (SELECT p.display_name FROM profiles p
                   WHERE p.account_id = a.id AND p.kind = 'person' AND p.status <> 'deleted'
                   ORDER BY p.id LIMIT 1) AS name
           FROM accounts a WHERE a.id = $1"#,
        account.get(),
    )
    .fetch_one(&mut *conn)
    .await?;
    una_mail::SendEmail {
        to: to.email,
        locale: to.locale,
        template: "export.email.ready".into(),
        args: std::collections::BTreeMap::from([
            ("name".into(), to.name.unwrap_or_default()),
            (
                "link".into(),
                format!("{}/settings/data", state.config().http.app_url()),
            ),
            ("until".into(), expires_at.format("%Y-%m-%d").to_string()),
        ]),
        account: to.reachable.then_some(account),
        ..Default::default()
    }
    .queue_once(conn, state.ids(), export)
    .await?;
    Ok(())
}
