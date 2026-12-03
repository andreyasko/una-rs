//! The sync core as a native app keeps it for a web page (docs/desktop.md): the same calls as the browser worker's
//! `SyncStore` (crates/una-sync-wasm), by name, with their arguments and answers as JSON, over a SQLite file per
//! account in the app's data directory rather than a pool on OPFS.
//!
//! The desktop app runs the web app's own sync worker (web/src/sync/worker.ts) with this store underneath: the
//! worker's calls go to its page, which hands them to the app (a Tauri command), which answers them here. So the
//! worker's logic (the socket, the hub, the outbox's sender, the catch-up) is written once, in TypeScript, and the
//! core once, in Rust; only where the store lives differs.
//!
//! - **One directory per account**, `<root>/<account>/una-sync.db`, as the browser keeps one OPFS directory per
//!   account (docs/web-offline.md, "One store per account"): wiping an account's store is removing its directory,
//!   and opening one for another profile of the account wipes it, as the core does for another owner.
//! - **Answers as the worker reads them.** What the wasm store answers as a JSON string is answered here as that
//!   same string (a JSON string value), a number as a number, nothing as `null`; the page hands the worker
//!   `undefined` for `null`, as wasm-bindgen does for `None`.
//! - **A page that goes leaves its store open**: a worker ended with `terminate()` never says `free`. Each store
//!   is opened for a tag (the app's web view), and [`Stores::close_tagged`] closes what a page that reloaded or
//!   went left open; opening an account's store again closes the handle a page that went left.
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;
use una_sync_core::{Config, NewWrite, Outcome, SyncCore};
use una_sync_sqlite::SqliteStore;

/// The database in an account's directory, as the browser names it in its pool.
pub const DATABASE: &str = "una-sync.db";

/// The calls the worker makes of its store (web/src/sync/worker.ts's `Store` and sync/pump.ts's `OutboxStore`),
/// every one of which [`Stores::call`] answers. A test reads the two types and checks the lists agree.
pub const CALLS: &[&str] = &[
    "cursor",
    "applyFrameWith",
    "applyWith",
    "requestFrom",
    "setCursor",
    "keep",
    "keepView",
    "view",
    "putDoc",
    "doc",
    "badges",
    "list",
    "prune",
    "info",
    "free",
    "enqueueThenNext",
    "nextWrite",
    "settleThenNext",
    "nextDue",
    "signedIn",
    "online",
    "writes",
    "dismiss",
    "resend",
];

#[derive(Debug)]
pub enum Error {
    /// Not an account id the server gives (digits, letters, `_` and `-`, at most 64).
    Account(String),
    /// No store open by that id (closed, or a page that went).
    Closed(u64),
    /// A call the worker never makes.
    Call(String),
    /// An argument missing or of the wrong type.
    Argument {
        call: String,
        at: usize,
    },
    Core(una_sync_core::Error),
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Account(a) => write!(f, "{a:?} is not an account id"),
            Self::Closed(id) => write!(f, "no store {id} is open"),
            Self::Call(c) => write!(f, "no call {c:?}"),
            Self::Argument { call, at } => {
                write!(f, "{call}: argument {at} is missing or of the wrong type")
            }
            Self::Core(e) => write!(f, "{e}"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<una_sync_core::Error> for Error {
    fn from(e: una_sync_core::Error) -> Self {
        Self::Core(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Core(e.into())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Whether `account` is an id the server gives, and so a directory name that stays inside the root.
pub fn plain_account(account: &str) -> bool {
    !account.is_empty()
        && account.len() <= 64
        && account
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

struct Opened {
    account: String,
    tag: String,
    core: SyncCore<SqliteStore>,
}

/// The stores of one app: every account's directory under `root`, and the ones open now, by id.
pub struct Stores {
    root: PathBuf,
    open: BTreeMap<u64, Opened>,
    next: u64,
}

impl Stores {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            open: BTreeMap::new(),
            next: 1,
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn dir(&self, account: &str) -> Result<PathBuf> {
        if !plain_account(account) {
            return Err(Error::Account(account.to_owned()));
        }
        Ok(self.root.join(account))
    }

    /// Opens `account`'s store for `owner` (the profile the session acts as), for the page `tag` names; answers its
    /// id. A store of the same account still open was a page's that went (one page leads at a time): it is closed
    /// first. With `max_list`, each list keeps at most that many entries, as the web app's worker asks (60).
    pub fn open(
        &mut self,
        account: &str,
        owner: &str,
        max_list: Option<usize>,
        tag: &str,
    ) -> Result<u64> {
        let dir = self.dir(account)?;
        self.open.retain(|_, o| o.account != account);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(DATABASE);
        let store = SqliteStore::open(&path.to_string_lossy())?;
        let mut config = Config::default();
        if let Some(max) = max_list {
            config.max_list = max;
        }
        let core = SyncCore::open(store, owner, config)?;
        let id = self.next;
        self.next += 1;
        self.open.insert(
            id,
            Opened {
                account: account.to_owned(),
                tag: tag.to_owned(),
                core,
            },
        );
        Ok(id)
    }

    /// Closes a store; false when none was open by that id.
    pub fn close(&mut self, id: u64) -> bool {
        self.open.remove(&id).is_some()
    }

    /// Closes every store opened for `tag`: its page reloaded or went, its worker with it. Answers how many.
    pub fn close_tagged(&mut self, tag: &str) -> usize {
        let before = self.open.len();
        self.open.retain(|_, o| o.tag != tag);
        before - self.open.len()
    }

    /// The stores open now: each one's id and the page it was opened for. The desktop app's driven run reads it to
    /// see that every window shares one store, whichever leads.
    pub fn opened(&self) -> Vec<(u64, String)> {
        self.open
            .iter()
            .map(|(id, o)| (*id, o.tag.clone()))
            .collect()
    }

    /// Whether `account`'s store is open now.
    pub fn is_open(&self, account: &str) -> bool {
        self.open.values().any(|o| o.account == account)
    }

    /// The accounts whose stores are kept here.
    pub fn accounts(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut found: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| plain_account(name))
            .collect();
        found.sort();
        found
    }

    /// Whether `account`'s store is kept here.
    pub fn has(&self, account: &str) -> bool {
        self.dir(account)
            .is_ok_and(|dir| dir.join(DATABASE).is_file())
    }

    /// Removes `account`'s store, outbox and all. False while it is open: its worker lets a write out settle
    /// before it closes, and the page tries again for a while, as it does for a pool on OPFS a worker still holds.
    pub fn remove(&mut self, account: &str) -> Result<bool> {
        let dir = self.dir(account)?;
        if self.is_open(account) {
            return Ok(false);
        }
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(e.into()),
        }
    }

    /// The badges a store keeps, as JSON: what the app's tray and dock show.
    pub fn badges(&mut self, id: u64) -> Result<String> {
        Ok(self.core(id)?.badges()?)
    }

    fn core(&mut self, id: u64) -> Result<&mut SyncCore<SqliteStore>> {
        self.open
            .get_mut(&id)
            .map(|o| &mut o.core)
            .ok_or(Error::Closed(id))
    }

    /// Answers one of the worker's calls ([`CALLS`]) of store `id`, as the wasm store would.
    pub fn call(&mut self, id: u64, name: &str, args: &[Value]) -> Result<Value> {
        if name == "free" {
            self.close(id);
            return Ok(Value::Null);
        }
        let a = Args { call: name, args };
        let core = self.core(id)?;
        match outbox_call(core, name, &a)? {
            Some(answer) => Ok(answer),
            None => store_call(core, name, &a),
        }
    }
}

/// A call's arguments, read as the worker passes them.
struct Args<'a> {
    call: &'a str,
    args: &'a [Value],
}

impl Args<'_> {
    fn bad(&self, at: usize) -> Error {
        Error::Argument {
            call: self.call.to_owned(),
            at,
        }
    }

    fn str(&self, at: usize) -> Result<&str> {
        self.args
            .get(at)
            .and_then(Value::as_str)
            .ok_or_else(|| self.bad(at))
    }

    /// A string, or nothing (`null`, `undefined`).
    fn opt_str(&self, at: usize) -> Result<Option<&str>> {
        match self.args.get(at) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s)),
            Some(_) => Err(self.bad(at)),
        }
    }

    fn bool(&self, at: usize) -> Result<bool> {
        self.args
            .get(at)
            .and_then(Value::as_bool)
            .ok_or_else(|| self.bad(at))
    }

    /// A whole number the worker passes as a JS number: a time in milliseconds, a `seq`, a limit.
    fn int(&self, at: usize) -> Result<i64> {
        let n = self.args.get(at).ok_or_else(|| self.bad(at))?;
        n.as_i64()
            .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
            .ok_or_else(|| self.bad(at))
    }

    fn told(&self, at: usize) -> Result<BTreeMap<String, String>> {
        Ok(serde_json::from_str(self.str(at)?)?)
    }
}

fn text(s: String) -> Value {
    Value::String(s)
}

fn maybe(s: Option<String>) -> Value {
    s.map_or(Value::Null, Value::String)
}

/// The outbox's calls (sync/pump.ts); `None` for a call that isn't one.
fn outbox_call(core: &mut SyncCore<SqliteStore>, name: &str, a: &Args) -> Result<Option<Value>> {
    let answer = match name {
        "enqueueThenNext" => {
            let write: NewWrite = serde_json::from_str(a.str(0)?)?;
            let (kept, next) = core.enqueue_then_next(write, a.int(1)?, a.opt_str(2)?)?;
            text(format!(
                r#"{{"kept":{},"next":{}}}"#,
                serde_json::to_string(&kept)?,
                serde_json::to_string(&next)?
            ))
        }
        "nextWrite" => match core.next_write(a.int(0)?, a.str(1)?)? {
            Some(w) => text(serde_json::to_string(&w)?),
            None => Value::Null,
        },
        "settleThenNext" => {
            let outcome: Outcome = serde_json::from_str(a.str(1)?)?;
            let (settled, next) =
                core.settle_then_next(a.int(0)?, outcome, a.int(2)?, a.str(3)?)?;
            text(format!(
                r#"{{"settled":{},"next":{}}}"#,
                serde_json::to_string(&settled)?,
                serde_json::to_string(&next)?
            ))
        }
        "nextDue" => core.next_due()?.map_or(Value::Null, Value::from),
        "signedIn" => {
            core.signed_in(a.int(0)?)?;
            Value::Null
        }
        "online" => {
            core.online(a.int(0)?)?;
            Value::Null
        }
        "writes" => text(serde_json::to_string(&core.writes()?)?),
        "dismiss" => Value::Bool(core.dismiss(a.int(0)?)?),
        "resend" => Value::Bool(core.resend(a.int(0)?, a.int(1)?)?),
        _ => return Ok(None),
    };
    Ok(Some(answer))
}

/// The store's other calls (sync/worker.ts).
fn store_call(core: &mut SyncCore<SqliteStore>, name: &str, a: &Args) -> Result<Value> {
    Ok(match name {
        "cursor" => maybe(core.cursor()?),
        "applyFrameWith" => match core.apply_frame_with(a.str(0)?, &a.told(1)?, a.bool(2)?)? {
            Some(applied) => text(serde_json::to_string(&applied)?),
            None => Value::Null,
        },
        "applyWith" => {
            let applied = core.apply_with(a.str(0)?, &a.told(1)?, a.bool(2)?)?;
            text(serde_json::to_string(&applied)?)
        }
        "requestFrom" => {
            let request = core.request_from(a.opt_str(0)?.map(str::to_owned))?;
            text(serde_json::to_string(&request)?)
        }
        "setCursor" => {
            core.set_cursor(a.opt_str(0)?)?;
            Value::Null
        }
        "keep" => Value::from(core.keep(a.opt_str(0)?, a.str(1)?, a.bool(2)?)?),
        "keepView" => {
            core.keep_view(a.str(0)?, a.str(1)?, a.str(2)?, a.str(3)?)?;
            Value::Null
        }
        "view" => maybe(core.view(a.str(0)?, a.str(1)?)?),
        "putDoc" => {
            core.put_doc(a.str(0)?, a.str(1)?)?;
            Value::Null
        }
        "doc" => maybe(core.doc(a.str(0)?)?),
        "badges" => text(core.badges()?),
        "list" => {
            let limit = usize::try_from(a.int(1)?).map_err(|_| a.bad(1))?;
            text(core.list(a.str(0)?, limit)?)
        }
        "prune" => Value::from(core.prune()?),
        "info" => {
            let s = core.store().settings()?;
            text(format!(
                r#"{{"store":"sqlite","native":true,"sqlite":{},"synchronous":{},"journal_mode":{}}}"#,
                serde_json::to_string(&s.sqlite)?,
                s.synchronous,
                serde_json::to_string(&s.journal_mode)?,
            ))
        }
        other => return Err(Error::Call(other.to_owned())),
    })
}

#[cfg(test)]
mod tests;
