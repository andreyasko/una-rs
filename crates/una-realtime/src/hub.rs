//! The hub: this server's open connections, what each holds, and the
//! listeners that turn the database's notifications into signals for them.

use super::*;

/// What the hub hands a connection.
pub(crate) enum Signal {
    /// A hint for its profile, as a JSON text frame.
    Hint(String),
}

/// Items that may look different to one connection, gathered until its
/// next round. A set rather than queued messages, so a connection whose
/// rounds fall behind covers everything at once and never misses a change.
#[derive(Default)]
pub(crate) struct Changed {
    pub(crate) items: Mutex<HashSet<Id>>,
    pub(crate) notify: tokio::sync::Notify,
}

impl Changed {
    pub(crate) fn take(&self) -> HashSet<Id> {
        std::mem::take(&mut *self.items.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[derive(Default)]
pub(crate) struct Connections {
    senders: HashMap<u64, mpsc::Sender<Signal>>,
    changed: HashMap<u64, Arc<Changed>>,
    by_profile: HashMap<Id, HashSet<u64>>,
    /// Who holds something concerning each item.
    by_item: HashMap<Id, HashSet<u64>>,
    watching: HashMap<u64, HashSet<Id>>,
    by_topic: HashMap<String, HashSet<u64>>,
}

/// This node's open connections, by profile and by the items they hold.
pub struct Hub {
    next: AtomicU64,
    connections: Mutex<Connections>,
    /// Rounds running at once on this node. They share the database pool
    /// with requests: past this many, rounds wait (and cover more when they
    /// run) rather than make writes wait.
    pub(crate) rounds: Arc<tokio::sync::Semaphore>,
    /// Where connections send item rounds to be answered in batches, while
    /// the batcher runs ([`batch_rounds`]).
    batcher: Mutex<Option<mpsc::UnboundedSender<Job>>>,
}

/// An item round for the batcher: what one connection holds that changed.
pub(crate) struct Job {
    pub(crate) viewer: Viewer,
    pub(crate) holds: Vec<Held>,
    pub(crate) reply: tokio::sync::oneshot::Sender<std::result::Result<sync::Answer, String>>,
}

impl Default for Hub {
    fn default() -> Self {
        Self::new(8)
    }
}

impl Hub {
    pub(crate) fn new(rounds: usize) -> Self {
        Self {
            next: AtomicU64::new(0),
            connections: Mutex::new(Connections::default()),
            rounds: Arc::new(tokio::sync::Semaphore::new(rounds.max(1))),
            batcher: Mutex::new(None),
        }
    }

    pub(crate) fn join(&self, profile: Id) -> (u64, mpsc::Receiver<Signal>, Arc<Changed>) {
        let (sender, receiver) = mpsc::channel(QUEUE);
        let changed = Arc::new(Changed::default());
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut c = self.lock();
        c.senders.insert(id, sender);
        c.changed.insert(id, changed.clone());
        c.by_profile.entry(profile).or_default().insert(id);
        (id, receiver, changed)
    }

    pub(crate) fn leave(&self, profile: Id, id: u64) {
        let mut c = self.lock();
        c.senders.remove(&id);
        c.changed.remove(&id);
        if let Some(of_profile) = c.by_profile.get_mut(&profile) {
            of_profile.remove(&id);
            if of_profile.is_empty() {
                c.by_profile.remove(&profile);
            }
        }
        Self::unwatch_all(&mut c, id);
        c.by_topic.retain(|_, subscribers| {
            subscribers.remove(&id);
            !subscribers.is_empty()
        });
    }

    pub(crate) fn subscribe(&self, id: u64, topic: &str) {
        self.lock()
            .by_topic
            .entry(topic.to_owned())
            .or_default()
            .insert(id);
    }

    pub(crate) fn unsubscribe(&self, id: u64, topic: &str) {
        let mut c = self.lock();
        if let Some(subscribers) = c.by_topic.get_mut(topic) {
            subscribers.remove(&id);
            if subscribers.is_empty() {
                c.by_topic.remove(topic);
            }
        }
    }

    /// Whether a connection on this node is subscribed to `topic`, for
    /// work done only while someone watches.
    pub fn listening(&self, topic: &str) -> bool {
        self.lock().by_topic.contains_key(topic)
    }

    /// Hands `{"type": topic, "data": data}` to this node's subscribers of
    /// `topic`, for what each node computes for itself.
    pub fn deliver_topic(&self, topic: &str, data: &Value) {
        let text = serde_json::json!({ "type": topic, "data": data }).to_string();
        let c = self.lock();
        for id in c.by_topic.get(topic).into_iter().flatten() {
            if let Some(sender) = c.senders.get(id) {
                let _ = sender.try_send(Signal::Hint(text.clone()));
            }
        }
    }

    /// Replaces what connection `id` listens for.
    pub(crate) fn watch(&self, id: u64, items: HashSet<Id>) {
        let mut c = self.lock();
        Self::unwatch_all(&mut c, id);
        for item in &items {
            c.by_item.entry(*item).or_default().insert(id);
        }
        if !items.is_empty() {
            c.watching.insert(id, items);
        }
    }

    fn unwatch_all(c: &mut Connections, id: u64) {
        for item in c.watching.remove(&id).unwrap_or_default() {
            if let Some(holders) = c.by_item.get_mut(&item) {
                holders.remove(&id);
                if holders.is_empty() {
                    c.by_item.remove(&item);
                }
            }
        }
    }

    /// Hands a message to each connection; a full queue means the client
    /// isn't reading, and it misses the message rather than slowing others.
    fn deliver(&self, profile: Id, text: &str) {
        let c = self.lock();
        for id in c.by_profile.get(&profile).into_iter().flatten() {
            if let Some(sender) = c.senders.get(id) {
                let _ = sender.try_send(Signal::Hint(text.to_owned()));
            }
        }
    }

    fn items_changed(&self, items: &[Id]) {
        let c = self.lock();
        let mut by_connection: HashMap<u64, Vec<Id>> = HashMap::new();
        for item in items {
            for id in c.by_item.get(item).into_iter().flatten() {
                by_connection.entry(*id).or_default().push(*item);
            }
        }
        for (id, items) in by_connection {
            if let Some(changed) = c.changed.get(&id) {
                changed
                    .items
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend(items);
                changed.notify.notify_one();
            }
        }
    }

    pub(crate) fn batcher(&self) -> Option<mpsc::UnboundedSender<Job>> {
        self.batcher
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_batcher(&self, sender: Option<mpsc::UnboundedSender<Job>>) {
        *self.batcher.lock().unwrap_or_else(|e| e.into_inner()) = sender;
    }

    /// Open connections on this node.
    pub fn connections(&self) -> usize {
        self.lock().senders.len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Connections> {
        self.connections.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) async fn listen(state: AppState, shutdown: CancellationToken) {
    let config = state
        .config()
        .section::<RealtimeConfig>("realtime")
        .unwrap_or_default();
    // Postgres is listened to either way: connections without the outbox
    // setting (psql, scripts) still NOTIFY.
    let valkey = config
        .valkey_url
        .map(|url| tokio::spawn(valkey::run(state.clone(), shutdown.clone(), url)));
    while !shutdown.is_cancelled() {
        if let Err(e) = relay(&state, &shutdown).await {
            tracing::warn!(error = %e, "realtime listener failed; reconnecting");
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(1)) => {}
            () = shutdown.cancelled() => {}
        }
    }
    if let Some(valkey) = valkey {
        let _ = valkey.await;
    }
}

/// How long the batcher waits after a round arrives for others to join it.
/// Connections that saw the same change are due at nearly the same time.
const BATCH_WINDOW: Duration = Duration::from_millis(3);
/// Connections answered in one batch at most.
const MAX_BATCH: usize = 64;

/// Answers item rounds a batch at a time ([`SyncSource::held_many`]), each
/// batch taking one of the node's turns: a change to an item many
/// connections hold costs a few queries, not a few per connection.
pub(crate) async fn batch_rounds(state: AppState, shutdown: CancellationToken) {
    let hub = state.ext::<Hub>();
    let (sender, mut jobs) = mpsc::unbounded_channel::<Job>();
    hub.set_batcher(Some(sender));
    loop {
        let first = tokio::select! {
            job = jobs.recv() => match job {
                Some(job) => job,
                None => break,
            },
            () = shutdown.cancelled() => break,
        };
        tokio::time::sleep(BATCH_WINDOW).await;
        // Waiting for a turn lets the batch grow.
        let Ok(turn) = hub.rounds.clone().acquire_owned().await else {
            break;
        };
        let mut batch = vec![first];
        while batch.len() < MAX_BATCH {
            match jobs.try_recv() {
                Ok(job) => batch.push(job),
                Err(_) => break,
            }
        }
        let state = state.clone();
        tokio::spawn(async move {
            let _turn = turn;
            let (asks, replies): (Vec<_>, Vec<_>) = batch
                .into_iter()
                .map(|job| ((job.viewer, job.holds), job.reply))
                .unzip();
            match sync::held_many(&state, &asks).await {
                Ok(answers) => {
                    for (reply, answer) in replies.into_iter().zip(answers) {
                        let _ = reply.send(Ok(answer));
                    }
                }
                Err(e) => {
                    let code = una_kernel::http::ApiError::from(e).code().to_owned();
                    for reply in replies {
                        let _ = reply.send(Err(code.clone()));
                    }
                }
            }
        });
    }
    hub.set_batcher(None);
}

async fn relay(state: &AppState, shutdown: &CancellationToken) -> sqlx::Result<()> {
    let mut listener = PgListener::connect_with(&state.db().listener_pool()).await?;
    listener.listen_all([CHANNEL, ITEMS_CHANNEL]).await?;
    let hub = state.ext::<Hub>();
    loop {
        let notification = tokio::select! {
            n = listener.recv() => n?,
            () = shutdown.cancelled() => return Ok(()),
        };
        if notification.channel() == ITEMS_CHANNEL {
            dispatch_items(&hub, notification.payload());
        } else {
            dispatch_envelope(&hub, notification.payload());
        }
    }
}

/// Item ids, comma-separated, to the connections holding them.
pub(crate) fn dispatch_items(hub: &Hub, payload: &str) {
    let items: Vec<Id> = payload
        .split(',')
        .filter_map(|id| id.parse::<i64>().ok())
        .map(Id::from_raw)
        .collect();
    hub.items_changed(&items);
}

/// One [`Envelope`] to its profiles' or topic's connections.
pub(crate) fn dispatch_envelope(hub: &Hub, payload: &str) {
    match serde_json::from_str::<Envelope>(payload) {
        Ok(envelope) => {
            if let Some(topic) = &envelope.topic {
                hub.deliver_topic(topic, &envelope.data);
                return;
            }
            let text =
                serde_json::json!({ "type": envelope.kind, "data": envelope.data }).to_string();
            for profile in envelope.profile.iter().chain(&envelope.profiles) {
                hub.deliver(*profile, &text);
            }
        }
        Err(e) => tracing::warn!(error = %e, "ignoring a malformed realtime message"),
    }
}
