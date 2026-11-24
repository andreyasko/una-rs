//! `media.json` and `files/` in a member's export: everything the account
//! uploaded, each file as it was uploaded (not the variants made of it),
//! named in the archive by its id. The name it was uploaded with is in the
//! listing, never a path.

use chrono::{DateTime, Utc};
use futures::future::BoxFuture;
use una_core::{Id, Result};
use una_identity::export::{ExportFile, ExportPart, ExportScope, ExportSource};
use una_kernel::AppState;

use crate::{MediaKind, MediaState};

pub(crate) struct MediaExport;

impl ExportSource for MediaExport {
    fn name(&self) -> &'static str {
        "media"
    }

    fn export<'a>(
        &'a self,
        state: &'a AppState,
        scope: &'a ExportScope,
    ) -> BoxFuture<'a, Result<ExportPart>> {
        Box::pin(async move {
            let rows = sqlx::query!(
                r#"SELECT id AS "id: Id", owner_id AS "owner_id: Id", kind AS "kind: MediaKind",
                          mime, size, width, height, duration_ms, original_name, storage_key,
                          state AS "state: MediaState", content_id AS "content_id: Id", created_at
                   FROM media WHERE account_id = $1 ORDER BY id"#,
                scope.account.get(),
            )
            .fetch_all(state.db().rw())
            .await?;
            let mut files = Vec::new();
            let mut listed = Vec::with_capacity(rows.len());
            for row in rows {
                // A file still being processed or that failed is in storage
                // as uploaded all the same.
                let path = format!("files/{}.{}", row.id, extension(&row.mime));
                files.push(ExportFile {
                    path: path.clone(),
                    storage_key: row.storage_key,
                    size: row.size,
                });
                let created_at: DateTime<Utc> = row.created_at;
                listed.push(serde_json::json!({
                    "id": row.id,
                    "file": path,
                    "uploaded_as": row.original_name,
                    "kind": row.kind,
                    "type": row.mime,
                    "size": row.size,
                    "width": row.width,
                    "height": row.height,
                    "duration_ms": row.duration_ms,
                    "state": row.state,
                    "profile": row.owner_id,
                    "attached_to": row.content_id,
                    "uploaded_at": created_at,
                }));
            }
            Ok(ExportPart {
                data: serde_json::json!({ "uploads": listed }),
                people: Vec::new(),
                files,
            })
        })
    }
}

/// The extension of a stored type; `bin` for one with none known.
fn extension(mime: &str) -> &'static str {
    match mime {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "audio/mpeg" => "mp3",
        "audio/ogg" => "ogg",
        "audio/x-wav" | "audio/wav" => "wav",
        "audio/m4a" => "m4a",
        "audio/x-flac" => "flac",
        "audio/aac" => "aac",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "application/gzip" => "gz",
        "application/epub+zip" => "epub",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document" => "docx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => "xlsx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation" => "pptx",
        "application/vnd.oasis.opendocument.text" => "odt",
        "application/vnd.oasis.opendocument.spreadsheet" => "ods",
        "image/svg+xml" => "svg",
        _ => "bin",
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_classified_type_has_its_extension() {
        for mime in [
            "image/jpeg",
            "video/mp4",
            "audio/x-flac",
            "application/pdf",
            "application/vnd.oasis.opendocument.spreadsheet",
        ] {
            assert!(crate::classify(mime).is_some());
            assert_ne!(super::extension(mime), "bin", "{mime}");
        }
        assert_eq!(super::extension("text/plain"), "bin");
    }
}
