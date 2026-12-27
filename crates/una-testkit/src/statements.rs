//! The statements a piece of a test sends, for query budgets.
//!
//! They are read off the event sqlx logs for each one, on the test's own
//! thread. `pg_stat_statements` can't count them: it keeps a fixed number
//! of statements for the whole Postgres server and drops the least used
//! when it is full, so tests migrating their databases beside this one
//! could push out what it had just sent, and a page would seem to cost
//! less than it does.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::sync::{Arc, LazyLock, Mutex};

use tracing::field::{Field, Visit};
use tracing::subscriber::DefaultGuard;
use tracing::{Dispatch, Event, Metadata, Subscriber, span};

/// What sqlx logs each statement under once it has ended.
const TARGET: &str = "sqlx::query";

/// With one subscriber in the process, tracing asks whichever thread first
/// reaches a log line for its own, and remembers the answer for all of
/// them; the tests beside this one have none. With two it asks them all.
static SECOND: LazyLock<Dispatch> = LazyLock::new(|| Dispatch::new(Recorder::default()));

/// Statements by their text, with how many times each ran.
#[derive(Clone, Default)]
pub(crate) struct Recorder(Arc<Mutex<BTreeMap<String, i64>>>);

impl Recorder {
    /// Records what this thread sends until the guard is dropped: all of
    /// it, spawned tasks too, on the one-threaded runtime
    /// `#[sqlx::test]` gives a test.
    pub(crate) fn start() -> (Self, DefaultGuard) {
        assert_eq!(
            tokio::runtime::Handle::current().runtime_flavor(),
            tokio::runtime::RuntimeFlavor::CurrentThread,
            "statements are counted on the test's thread, so its runtime can have only one"
        );
        LazyLock::force(&SECOND);
        let recorder = Self::default();
        let guard = tracing::subscriber::set_default(recorder.clone());
        (recorder, guard)
    }

    /// What was recorded since the last call.
    pub(crate) fn take(&self) -> BTreeMap<String, i64> {
        std::mem::take(&mut self.0.lock().unwrap())
    }

    fn add(&self, statement: &str) {
        *self
            .0
            .lock()
            .unwrap()
            .entry(statement.to_owned())
            .or_default() += 1;
    }
}

impl Subscriber for Recorder {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == TARGET
    }

    fn event(&self, event: &Event<'_>) {
        let mut statement = Statement::default();
        event.record(&mut statement);
        let text = statement.text();
        // sqlx logs how a transaction ends, not how it starts.
        match text {
            "COMMIT" | "ROLLBACK" => self.add("BEGIN"),
            _ if text.starts_with("RELEASE SAVEPOINT")
                || text.starts_with("ROLLBACK TO SAVEPOINT") =>
            {
                self.add("SAVEPOINT");
            }
            _ => {}
        }
        self.add(text);
    }

    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }

    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}

    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

    fn enter(&self, _: &span::Id) {}

    fn exit(&self, _: &span::Id) {}
}

/// sqlx's words for a statement: its first four, and the whole of it when
/// there is more.
#[derive(Default)]
struct Statement {
    summary: String,
    whole: String,
}

impl Statement {
    fn text(&self) -> &str {
        match self.whole.trim() {
            "" => &self.summary,
            whole => whole,
        }
    }
}

impl Visit for Statement {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "summary" => value.clone_into(&mut self.summary),
            "db.statement" => value.clone_into(&mut self.whole),
            _ => {}
        }
    }

    fn record_debug(&mut self, _: &Field, _: &dyn Debug) {}
}
