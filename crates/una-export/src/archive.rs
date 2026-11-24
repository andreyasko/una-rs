//! Puts an archive together in a temporary file, on a blocking thread: the
//! build sends it each entry's name and then its bytes as storage gives
//! them, so no file is ever held in memory whole.

use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;

use anyhow::Context;
use bytes::Bytes;
use tokio::sync::mpsc;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Chunks in flight between the build and the writer.
const QUEUE: usize = 16;

enum Entry {
    /// A new entry; JSON is deflated, uploads are stored as they are (most
    /// are compressed already). `large` when it may pass 4 GiB.
    Start {
        path: String,
        deflate: bool,
        large: bool,
    },
    Data(Bytes),
}

/// The archive being written.
pub(crate) struct Writer {
    sender: Option<mpsc::Sender<Entry>>,
    thread: tokio::task::JoinHandle<anyhow::Result<std::fs::File>>,
}

impl Writer {
    /// Starts an archive in `dir` (the system's temporary directory when
    /// `None`), its entries dated `at`. The file has no name and goes when
    /// it's closed.
    pub(crate) fn start(dir: Option<PathBuf>, at: chrono::DateTime<chrono::Utc>) -> Self {
        let (sender, mut receiver) = mpsc::channel::<Entry>(QUEUE);
        let thread = tokio::task::spawn_blocking(move || -> anyhow::Result<std::fs::File> {
            let file = match dir {
                Some(dir) => tempfile::tempfile_in(dir),
                None => tempfile::tempfile(),
            }
            .context("making the archive's file")?;
            let mut zip = ZipWriter::new(file);
            let time = zip_time(at);
            while let Some(entry) = receiver.blocking_recv() {
                match entry {
                    Entry::Start {
                        path,
                        deflate,
                        large,
                    } => {
                        let options = SimpleFileOptions::default()
                            .compression_method(if deflate {
                                CompressionMethod::Deflated
                            } else {
                                CompressionMethod::Stored
                            })
                            .last_modified_time(time)
                            .unix_permissions(0o644)
                            .large_file(large);
                        zip.start_file(path, options)?;
                    }
                    Entry::Data(bytes) => zip.write_all(&bytes)?,
                }
            }
            let mut file = zip.finish()?;
            file.flush()?;
            file.seek(SeekFrom::Start(0))?;
            Ok(file)
        });
        Self {
            sender: Some(sender),
            thread,
        }
    }

    async fn send(&self, entry: Entry) -> anyhow::Result<()> {
        let sender = self.sender.as_ref().context("the archive is finished")?;
        if sender.send(entry).await.is_err() {
            // The writer stopped: its error says why.
            anyhow::bail!("the archive's writer stopped");
        }
        Ok(())
    }

    /// Adds a JSON entry, deflated.
    pub(crate) async fn json(&self, path: &str, value: &serde_json::Value) -> anyhow::Result<()> {
        let bytes = serde_json::to_vec_pretty(value)?;
        self.send(Entry::Start {
            path: path.to_owned(),
            deflate: true,
            large: false,
        })
        .await?;
        self.send(Entry::Data(bytes.into())).await
    }

    /// Starts an entry stored as it is, of about `size` bytes.
    pub(crate) async fn start_file(&self, path: &str, size: u64) -> anyhow::Result<()> {
        self.send(Entry::Start {
            path: path.to_owned(),
            deflate: false,
            large: size >= u64::from(u32::MAX),
        })
        .await
    }

    /// More of the entry started last.
    pub(crate) async fn data(&self, bytes: Bytes) -> anyhow::Result<()> {
        self.send(Entry::Data(bytes)).await
    }

    /// Finishes the archive: its file, read from the start.
    pub(crate) async fn finish(mut self) -> anyhow::Result<std::fs::File> {
        self.sender = None;
        self.thread.await.context("the archive's writer panicked")?
    }
}

fn zip_time(at: chrono::DateTime<chrono::Utc>) -> zip::DateTime {
    use chrono::{Datelike, Timelike};
    zip::DateTime::from_date_and_time(
        at.year().clamp(1980, 2107) as u16,
        at.month() as u8,
        at.day() as u8,
        at.hour() as u8,
        at.minute() as u8,
        at.second() as u8,
    )
    .unwrap_or_default()
}
