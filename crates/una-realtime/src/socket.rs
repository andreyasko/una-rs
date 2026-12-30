//! One WebSocket connection: the messages a client sends and the rounds
//! that answer what changed for it.

use super::*;

/// Opens a WebSocket that receives the acting profile's messages, as JSON
/// text frames `{"type": ..., "data": ...}`. Reconnect after switching
/// profiles.
///
/// To receive the change stream, send `{"type": "hello", "protocol": 1,
/// "cursor": ..., "holds": [...], "heads": {...}}` (as `POST /sync` takes
/// them). The answer is always a `sync` frame shaped like `POST /sync`'s,
/// and more follow as things change. `protocol` is the frames' version the
/// client speaks, 1 when left out; that first `sync` frame says the version
/// the connection uses in its own `protocol`, beside `data`, and in `rights`
/// what the account may do by now; a later one says `rights` again once that
/// is another. Where `getMe` answered another, ask it again. A version the
/// server no longer speaks is answered with an `error` frame,
/// `unsupported_protocol`, and the socket closes with 4400.
///
/// Then `{"type": "hold", "holds": [...], "heads": {...}}` adds entities and
/// lists, `{"type": "release", "holds": [...]}` drops them (versions ignored) and
/// `{"type": "sync"}` asks for a round now, such as when the app returns to
/// the foreground. A refused message is answered with an `error` frame.
///
/// `{"type": "subscribe", "topics": [...]}` subscribes to topics such as
/// `admin.dashboard`, each checked against the viewer's permissions when
/// asked and again every half minute; the answer is a `subscribed` frame
/// listing what was accepted and refused. Topic messages arrive as
/// `{"type": <topic>, "data": ...}`. `unsubscribe` takes the same shape.
///
/// When what the account may do changes (its email is confirmed, a
/// moderator approves or suspends it or its profile, a role is granted or
/// taken), the socket sends `{"type": "me", "data": ...}`, `getMe`'s answer
/// without `csrf_token`, at once on every server holding one of the
/// account's sockets, and checks what it holds again.
///
/// The server closes with 4401 once the session ended (signed out or
/// expired: ask who is signed in before reconnecting) and with 4403 once
/// the session acts as another profile (reconnect at once). A suspended
/// account's session stays connected with the roles it has left, as the
/// handshake would admit it.
///
/// A server holding as many connections as it may (`[realtime]
/// max_connections`) answers the handshake `503 overloaded` with
/// `Retry-After`. A profile that already has as many as one profile may
/// (discovery's `max_connections_per_profile`) is upgraded and closed at
/// once with 1013: a browser can't read a refused handshake's status, and
/// this refusal is one its client must tell from a server that is down. A
/// server that is stopping closes every socket with 1012.
#[utoipa::path(
    get, path = "/realtime", tag = "realtime", operation_id = "connectRealtime",
    responses((status = 101, description = "Switched to the WebSocket protocol.")),
)]
pub(crate) async fn connect(
    State(state): State<AppState>,
    Ext(hub): Ext<Hub>,
    viewer: Viewer,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> ApiResult<Response> {
    // Browsers send cookies with cross-site WebSocket handshakes; refuse
    // origins we don't trust so other sites can't read a member's stream.
    if let Some(origin) = headers.get(ORIGIN)
        && !origin
            .to_str()
            .is_ok_and(|o| state.config().http.is_trusted_origin(o))
    {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "origin_not_allowed"));
    }
    let profile = viewer.require_profile()?;
    // The place is taken now, not after the upgrade: handshakes arriving
    // together are counted one by one, and none is admitted here to be
    // turned away a moment later.
    let seat = match hub.join(profile, viewer.account_id) {
        Ok(seat) => Ok(seat),
        Err(Full::Node) => {
            return Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "overloaded")
                .with_detail("This server has as many connections open as it takes.")
                .retry_after(FULL_RETRY_SECS));
        }
        Err(Full::Profile) => Err(()),
    };
    let upgrade = upgrade
        .max_message_size(MAX_MESSAGE)
        // Frames are small and written as they're made: the library's
        // 128 KiB buffers would cost each connection a quarter megabyte.
        .read_buffer_size(READ_BUFFER)
        .write_buffer_size(0);
    Ok(match seat {
        Ok(seat) => upgrade.on_upgrade(move |socket| session(state, viewer, seat, socket)),
        Err(()) => {
            upgrade.on_upgrade(|socket| close(socket, CLOSE_TRY_LATER, TOO_MANY_CONNECTIONS))
        }
    })
}

/// Seconds a client refused by a full server is asked to wait: places come
/// free as others disconnect, which is slower than a request finishing.
const FULL_RETRY_SECS: u64 = 5;

async fn close(mut socket: WebSocket, code: u16, reason: &'static str) {
    let frame = CloseFrame {
        code,
        reason: reason.into(),
    };
    let _ = socket.send(Message::Close(Some(frame))).await;
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum ClientMessage {
    Hello {
        cursor: Option<String>,
        #[serde(default)]
        holds: Vec<Held>,
        #[serde(default)]
        heads: BTreeMap<String, Id>,
        /// The frames' version the client speaks; 1 when left out.
        protocol: Option<u32>,
    },
    Hold {
        #[serde(default)]
        holds: Vec<Held>,
        /// Lists the client started showing since `hello`.
        #[serde(default)]
        heads: BTreeMap<String, Id>,
    },
    Release {
        holds: Vec<Held>,
    },
    Sync,
    Subscribe {
        topics: Vec<String>,
    },
    Unsubscribe {
        topics: Vec<String>,
    },
}

/// Topics one connection may subscribe to at once.
pub const MAX_TOPICS: usize = 16;

/// A connection's side of the change stream, once it said hello.
#[derive(Default)]
struct Stream {
    cursor: Option<String>,
    holds: HashMap<(String, Id), Held>,
    heads: BTreeMap<String, Id>,
    /// Which held entities each watched item concerns.
    concerns: HashMap<Id, HashSet<(String, Id)>>,
    badges: BTreeMap<String, i64>,
    /// The version to say on the next `sync` frame: set by `hello`, taken
    /// when that frame is sent.
    announce: Option<u32>,
    /// What the account may do as a frame last said it (`Me.rights`).
    rights: Option<String>,
}

/// What the next round covers.
#[derive(Default)]
struct Due {
    at: Option<Instant>,
    lists: bool,
    all_holds: bool,
    /// Items that changed: the holds they concern are checked.
    items: HashSet<Id>,
    /// Holds to check by key, such as ones just added.
    held: HashSet<(String, Id)>,
}

impl Due {
    fn mark(&mut self) {
        if self.at.is_none() {
            self.at = Some(Instant::now() + DEBOUNCE);
        }
    }
}

/// What a connection keeps from one turn to the next.
struct Conn {
    viewer: Viewer,
    stream: Option<Stream>,
    due: Due,
    /// The items the stream concerns changed: the hub's watch is set again.
    rewatch: bool,
    topics: HashSet<String>,
    /// Session checks failed in a row.
    unchecked: u8,
}

async fn session(state: AppState, viewer: Viewer, mut seat: Seat, mut socket: WebSocket) {
    let hub = state.ext::<Hub>();
    let id = seat.id;
    let changed = seat.changed.clone();
    let signals = &mut seat.signals;
    let mut ping = tokio::time::interval(ping_every(&state));
    ping.tick().await;
    let mut conn = Conn {
        viewer,
        stream: None,
        due: Due::default(),
        rewatch: false,
        topics: HashSet::new(),
        unchecked: 0,
    };
    loop {
        let wake = conn.due.at;
        // Set to close the socket once this turn's frame is sent.
        let mut closing: Option<(u16, &'static str)> = None;
        let outgoing: Option<String> = tokio::select! {
            () = hub.closing() => {
                closing = Some((CLOSE_RESTARTING, "restarting"));
                None
            },
            signal = signals.recv() => match signal {
                Some(Signal::Viewer) => conn.reread(&state).await,
                Some(signal) => conn.signal(signal),
                None => break,
            },
            () = changed.notify.notified() => {
                let items = changed.take();
                if conn.stream.is_some() && !items.is_empty() {
                    conn.due.items.extend(items);
                    conn.due.mark();
                }
                None
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(Message::Text(text))) => {
                    conn.receive(&state, &hub, id, &text, &mut closing).await
                }
                Some(Ok(_)) => None,
            },
            () = sleep_until(wake), if wake.is_some() => conn.round(&state, &hub, &changed).await,
            _ = ping.tick() => {
                let Ok(close) = conn.check(&state, &hub, id, &mut socket).await else { break };
                closing = close;
                None
            },
        };
        if conn.rewatch
            && let Some(stream) = &conn.stream
        {
            hub.watch(id, stream.concerns.keys().copied().collect());
            conn.rewatch = false;
        }
        if let Some(text) = outgoing
            && socket.send(Message::Text(text.into())).await.is_err()
        {
            break;
        }
        if let Some((code, reason)) = closing {
            close(socket, code, reason).await;
            break;
        }
    }
}

impl Conn {
    fn signal(&mut self, signal: Signal) -> Option<String> {
        match signal {
            Signal::Hint(text) => {
                if self.stream.is_some() {
                    self.due.lists = true;
                    self.due.mark();
                }
                Some(text)
            }
            Signal::Recheck => {
                self.recheck();
                None
            }
            // Read in `reread`, which needs the database.
            Signal::Viewer => None,
        }
    }

    fn recheck(&mut self) {
        if self.stream.is_some() {
            self.due.lists = true;
            self.due.all_holds = true;
            self.due.mark();
        }
    }

    /// Reads the viewer again after its account changed. A session that
    /// ended or acts as another profile is left to the periodic check,
    /// which closes the socket with the code that says which.
    async fn reread(&mut self, state: &AppState) -> Option<String> {
        match una_identity::viewer_for_session(state, self.viewer.session_id).await {
            Ok(Some(now)) if now.profile_id == self.viewer.profile_id => {
                self.adopt(state, now).await
            }
            _ => None,
        }
    }

    /// Takes the viewer as it is now, and answers a `me` frame (`getMe`'s
    /// answer) when what it may do changed: its standing, its roles, its
    /// confirmed email. What it holds is checked again too, as what it may
    /// see can have changed with them.
    async fn adopt(&mut self, state: &AppState, now: Viewer) -> Option<String> {
        let changed = now.roles != self.viewer.roles
            || now.studio_roles != self.viewer.studio_roles
            || now.email_verified != self.viewer.email_verified;
        self.viewer = now;
        if !changed {
            // What its roles allow may have changed all the same: the next
            // round says so.
            let said = self.stream.as_ref().and_then(|s| s.rights.as_deref());
            if said.is_some_and(|said| said != una_identity::rights_of(state, &self.viewer)) {
                self.recheck();
            }
            return None;
        }
        self.recheck();
        let mut me = una_identity::me_of(state, self.viewer.clone()).await.ok()?;
        // The token is the session cookie's to give; frames are kept by the
        // web app's store.
        me.csrf_token = None;
        // It says the rights too: no `sync` frame repeats them.
        if let Some(stream) = &mut self.stream {
            stream.rights = Some(me.rights.clone());
        }
        Some(serde_json::json!({ "type": "me", "data": me }).to_string())
    }

    /// Answers a message the client sent; `closing` is set when the socket
    /// closes after the answer.
    async fn receive(
        &mut self,
        state: &AppState,
        hub: &Hub,
        id: u64,
        text: &str,
        closing: &mut Option<(u16, &'static str)>,
    ) -> Option<String> {
        match serde_json::from_str::<ClientMessage>(text) {
            Ok(ClientMessage::Subscribe { topics: asked }) => {
                Some(self.subscribe(state, hub, id, asked).await)
            }
            Ok(ClientMessage::Unsubscribe { topics: dropped }) => {
                for topic in dropped {
                    hub.unsubscribe(id, &topic);
                    self.topics.remove(&topic);
                }
                None
            }
            Ok(ClientMessage::Hello { protocol, .. })
                if protocol.unwrap_or(PROTOCOL_UNSAID) < PROTOCOL_MIN =>
            {
                *closing = Some((CLOSE_UNSUPPORTED_PROTOCOL, UNSUPPORTED_PROTOCOL));
                Some(error_frame(UNSUPPORTED_PROTOCOL))
            }
            Ok(message) => {
                self.stream_message(message);
                None
            }
            Err(_) => Some(error_frame(INVALID_MESSAGE)),
        }
    }

    /// Subscribes to the topics the viewer may have, and answers which.
    async fn subscribe(
        &mut self,
        state: &AppState,
        hub: &Hub,
        id: u64,
        asked: Vec<String>,
    ) -> String {
        let mut accepted = Vec::new();
        let mut refused = Vec::new();
        for topic in asked {
            let allowed = self.topics.len() < MAX_TOPICS
                && state
                    .ext::<Topics>()
                    .authorize(state, &self.viewer, &topic)
                    .await;
            if allowed {
                hub.subscribe(id, &topic);
                self.topics.insert(topic.clone());
                accepted.push(topic);
            } else {
                refused.push(topic);
            }
        }
        serde_json::json!({
            "type": "subscribed",
            "data": { "topics": accepted, "refused": refused },
        })
        .to_string()
    }

    /// A message about the change stream, which starts it if need be.
    fn stream_message(&mut self, message: ClientMessage) {
        let due = &mut self.due;
        let s = self.stream.get_or_insert_with(Stream::default);
        match message {
            ClientMessage::Hello {
                cursor,
                holds,
                heads,
                protocol,
            } => {
                // A newer client is spoken to in the
                // newest version this server has.
                let spoken = protocol.unwrap_or(PROTOCOL_UNSAID).min(PROTOCOL);
                *s = Stream {
                    cursor,
                    heads,
                    announce: Some(spoken),
                    ..Stream::default()
                };
                hold(s, holds);
                due.lists = true;
                due.all_holds = true;
                due.at = Some(Instant::now());
            }
            ClientMessage::Hold { holds, heads } => {
                due.held
                    .extend(holds.iter().map(|h| (h.kind.clone(), h.id)));
                hold(s, holds);
                if !heads.is_empty() {
                    s.heads.extend(heads);
                    due.lists = true;
                }
                due.mark();
            }
            ClientMessage::Release { holds } => {
                for h in holds {
                    let key = (h.kind, h.id);
                    s.holds.remove(&key);
                    for concerned in s.concerns.values_mut() {
                        concerned.remove(&key);
                    }
                }
                s.concerns.retain(|_, held| !held.is_empty());
                self.rewatch = true;
            }
            ClientMessage::Sync => {
                due.lists = true;
                due.all_holds = true;
                due.at = Some(Instant::now());
            }
            // Answered in `receive`.
            ClientMessage::Subscribe { .. } | ClientMessage::Unsubscribe { .. } => {}
        }
    }

    /// Runs the round that is due, and answers its frame.
    async fn round(
        &mut self,
        state: &AppState,
        hub: &Hub,
        changed: &hub::Changed,
    ) -> Option<String> {
        // Rounds over held items only go to the batcher, which takes
        // turns for its batches; others take a turn here. Waiting
        // for one gathers whatever else changed meanwhile.
        let batcher = (!self.due.lists && !self.due.all_holds)
            .then(|| hub.batcher())
            .flatten();
        let _turn = match batcher {
            Some(_) => None,
            None => hub.rounds.acquire().await.ok(),
        };
        self.due.items.extend(changed.take());
        let round = std::mem::take(&mut self.due);
        let s = self.stream.as_mut()?;
        self.rewatch = true;
        match run_round(state, &self.viewer, s, round, batcher).await {
            Ok(Answered {
                frame,
                more,
                settle,
            }) => {
                let due = &mut self.due;
                if more {
                    due.lists = true;
                    due.at = Some(Instant::now());
                }
                // Entities whose items weren't watched while the round
                // read them: what changed since went to no connection.
                // Read once more, now that the watch (set below, before
                // the next turn) catches what comes after.
                if !settle.is_empty() {
                    due.held.extend(settle);
                    due.at = Some(
                        due.at
                            .map_or_else(Instant::now, |at| at.min(Instant::now())),
                    );
                }
                frame
            }
            Err(code) => Some(error_frame(&code)),
        }
    }

    /// The periodic check: the session and the topics it may still have,
    /// then a ping. Answers how the socket is to close, if it is; `Err`
    /// when the socket can't be written to.
    async fn check(
        &mut self,
        state: &AppState,
        hub: &Hub,
        id: u64,
        socket: &mut WebSocket,
    ) -> std::result::Result<Option<(u16, &'static str)>, ()> {
        // A signed-out or expired session stops receiving, and the
        // viewer's roles and profile are read again: they can change
        // while the connection stays open (a suspended account keeps
        // its socket with the roles it has left, since the handshake
        // would let it straight back in). The close code says which
        // happened, so the client knows whether to come back. One
        // failed check is let pass; a second in a row closes, so the
        // client reconnects.
        let mut closing = None;
        let mut me = None;
        match una_identity::viewer_for_session(state, self.viewer.session_id).await {
            Ok(Some(now)) if now.profile_id == self.viewer.profile_id => {
                me = self.adopt(state, now).await;
                self.unchecked = 0;
            }
            Ok(Some(_)) => closing = Some((CLOSE_PROFILE_CHANGED, "profile_changed")),
            Ok(None) => closing = Some((CLOSE_SESSION_ENDED, "session_ended")),
            Err(_) if self.unchecked == 0 => self.unchecked = 1,
            Err(_) => closing = Some((CLOSE_UNAVAILABLE, UNAVAILABLE)),
        }
        if let Some(frame) = me
            && socket.send(Message::Text(frame.into())).await.is_err()
        {
            return Err(());
        }
        if closing.is_none() {
            // Permissions can be taken away while a topic stays open.
            let mut lost = Vec::new();
            for topic in &self.topics {
                if !state
                    .ext::<Topics>()
                    .authorize(state, &self.viewer, topic)
                    .await
                {
                    lost.push(topic.clone());
                }
            }
            for topic in &lost {
                hub.unsubscribe(id, topic);
                self.topics.remove(topic);
            }
            if !lost.is_empty() {
                let frame =
                    serde_json::json!({ "type": "unsubscribed", "data": { "topics": lost } });
                if socket
                    .send(Message::Text(frame.to_string().into()))
                    .await
                    .is_err()
                {
                    return Err(());
                }
            }
            if socket
                .send(Message::Ping(Default::default()))
                .await
                .is_err()
            {
                return Err(());
            }
        }
        Ok(closing)
    }
}

async fn sleep_until(at: Option<Instant>) {
    if let Some(at) = at {
        tokio::time::sleep_until(at).await;
    }
}

fn hold(stream: &mut Stream, holds: Vec<Held>) {
    for h in holds {
        if stream.holds.len() >= sync::MAX_HOLDS
            && !stream.holds.contains_key(&(h.kind.clone(), h.id))
        {
            break;
        }
        stream.holds.insert((h.kind.clone(), h.id), h);
    }
}

fn error_frame(code: &str) -> String {
    serde_json::json!({ "type": "error", "data": { "code": code } }).to_string()
}

/// What one round answered.
struct Answered {
    /// The frame to send, if anything changed or it answers `hello`.
    frame: Option<String>,
    /// More is waiting: another round over the lists at once.
    more: bool,
    /// Held entities the round read while no item they concern was watched
    /// ([`newly_watched`]): to read again once the watch is set.
    settle: HashSet<(String, Id)>,
}

/// The holds of `watch` (what a round read, with the items each concerns)
/// that concern an item `watched` didn't have when the round began.
///
/// A connection hears that an item changed only once it watches the item,
/// and it watches what a round answered only after the round. A change
/// committed between the round's read and the watch reached nobody, so
/// these are read once more after the watch is set: a hold just taken
/// (`hello` and `hold`) is checked twice, and a change can't fall between
/// the two. Holds whose items were already watched need nothing.
fn newly_watched(watched: &HashSet<Id>, watch: &[(Held, Vec<Id>)]) -> HashSet<(String, Id)> {
    watch
        .iter()
        .filter(|(_, items)| items.iter().any(|item| !watched.contains(item)))
        .map(|(held, _)| (held.kind.clone(), held.id))
        .collect()
}

/// The holds a round checks: all of them, or those named and those the
/// changed items concern.
fn due_holds(stream: &Stream, due: &Due) -> Vec<Held> {
    if due.all_holds {
        stream.holds.values().cloned().collect()
    } else {
        let mut keys = due.held.clone();
        for item in &due.items {
            keys.extend(stream.concerns.get(item).into_iter().flatten().cloned());
        }
        keys.iter()
            .filter_map(|k| stream.holds.get(k).cloned())
            .collect()
    }
}

/// The round's answer and what each checked hold's items are, from the
/// batcher when it takes the round.
async fn ask(
    state: &AppState,
    viewer: &Viewer,
    stream: &mut Stream,
    request: &SyncRequest,
    lists: bool,
    batcher: Option<mpsc::UnboundedSender<Job>>,
) -> std::result::Result<(SyncResponse, Vec<(Held, Vec<Id>)>), String> {
    match batcher {
        Some(batcher) => {
            let (reply, answer) = tokio::sync::oneshot::channel();
            batcher
                .send(Job {
                    viewer: viewer.clone(),
                    holds: request.holds.clone(),
                    reply,
                })
                .map_err(|_| UNAVAILABLE.to_owned())?;
            let (changes, watch) = answer.await.map_err(|_| UNAVAILABLE.to_owned())??;
            // Nothing but held items: the cursor, lists and badges stay.
            let response = SyncResponse {
                cursor: stream.cursor.clone().unwrap_or_default(),
                changes,
                badges: stream.badges.clone(),
                ..SyncResponse::default()
            };
            Ok((response, watch))
        }
        None => {
            let (mut response, watch) = sync::round(state, viewer, request, lists)
                .await
                .map_err(|e| una_kernel::http::ApiError::from(e).code().to_owned())?;
            // Over held items alone the badges stay, as the batcher answers them: a
            // round that read no lists has no count to say (the second read of
            // what a `hello` holds, a server without the batcher).
            if !lists {
                response.badges.clone_from(&stream.badges);
            }
            stream.cursor = Some(response.cursor.clone());
            Ok((response, watch))
        }
    }
}

/// Keeps what an answer says the connection now holds: the items each
/// hold concerns, the versions held, and the newest entry of each list.
fn keep_answer(
    stream: &mut Stream,
    request: &SyncRequest,
    watch: Vec<(Held, Vec<Id>)>,
    response: &SyncResponse,
) {
    let checked: HashSet<(String, Id)> = request
        .holds
        .iter()
        .map(|h| (h.kind.clone(), h.id))
        .collect();
    for concerned in stream.concerns.values_mut() {
        concerned.retain(|k| !checked.contains(k));
    }
    for (held, items) in watch {
        let key = (held.kind.clone(), held.id);
        for item in items {
            stream.concerns.entry(item).or_default().insert(key.clone());
        }
    }
    stream.concerns.retain(|_, held| !held.is_empty());
    for change in &response.changes {
        let key = (change.kind.clone(), change.id);
        match &change.version {
            Some(version) if !change.gone => {
                if let Some(h) = stream.holds.get_mut(&key) {
                    h.version.clone_from(version);
                }
            }
            _ => {
                stream.holds.remove(&key);
            }
        }
    }
    for (list, update) in &response.lists {
        if let Some(newest) = update.entries.first() {
            stream.heads.insert(list.clone(), newest.id);
        }
    }
}

/// Runs one round for an open connection and updates what it holds.
async fn run_round(
    state: &AppState,
    viewer: &Viewer,
    stream: &mut Stream,
    due: Due,
    batcher: Option<mpsc::UnboundedSender<Job>>,
) -> std::result::Result<Answered, String> {
    let holds = due_holds(stream, &due);
    if !due.lists && holds.is_empty() {
        return Ok(Answered {
            frame: None,
            more: false,
            settle: HashSet::new(),
        });
    }
    let request = SyncRequest {
        cursor: stream.cursor.clone(),
        holds,
        heads: if due.lists {
            stream.heads.clone()
        } else {
            BTreeMap::new()
        },
    };
    let (response, watch) = ask(state, viewer, stream, &request, due.lists, batcher).await?;
    let watched: HashSet<Id> = stream.concerns.keys().copied().collect();
    let settle = newly_watched(&watched, &watch);
    keep_answer(stream, &request, watch, &response);
    let badges_changed = response.badges != stream.badges;
    stream.badges.clone_from(&response.badges);
    let lists_changed = response
        .lists
        .values()
        .any(|l| !l.entries.is_empty() || l.gap);
    let more = response.more;
    // Said again only once it is another, and looked at in whole rounds: a
    // `hello`, a `sync`, the periodic check finding it changed. The frame
    // that answers `hello` says it whichever round sends it: the first may
    // have failed.
    let rights = (due.all_holds || stream.announce.is_some())
        .then(|| una_identity::rights_of(state, viewer))
        .filter(|now| stream.rights.as_ref() != Some(now));
    // The frame that answers `hello` is sent even when nothing changed: it
    // says the version.
    if stream.announce.is_none()
        && rights.is_none()
        && response.changes.is_empty()
        && !lists_changed
        && !badges_changed
        && !response.reset
        && !more
    {
        return Ok(Answered {
            frame: None,
            more,
            settle,
        });
    }
    // `protocol` goes after `type` and `data`: clients may look for the
    // frame's type at its start.
    let mut frame = serde_json::json!({ "type": "sync", "data": response });
    if let Some(protocol) = stream.announce.take() {
        frame["protocol"] = protocol.into();
    }
    if let Some(rights) = rights {
        frame["rights"] = rights.clone().into();
        stream.rights = Some(rights);
    }
    Ok(Answered {
        frame: Some(frame.to_string()),
        more,
        settle,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(id: i64) -> Held {
        Held {
            kind: "conversation".to_owned(),
            id: Id::from_raw(id),
            version: "v".to_owned(),
        }
    }

    #[test]
    fn holds_read_before_their_items_were_watched_are_read_again() {
        let (one, two, three) = (Id::from_raw(1), Id::from_raw(2), Id::from_raw(3));
        // `hello`: nothing watched yet, so everything it read is read again.
        let watch = vec![(held(1), vec![one]), (held(2), vec![two, three])];
        let again = newly_watched(&HashSet::new(), &watch);
        assert_eq!(again.len(), 2);
        // A later round over the same holds: watched all along, nothing to settle,
        // so the settling round itself asks for no other.
        let watched: HashSet<Id> = [one, two, three].into();
        assert!(newly_watched(&watched, &watch).is_empty());
        // A hold whose answer now concerns one more item: read again.
        let grown = vec![(held(1), vec![one]), (held(2), vec![two, Id::from_raw(4)])];
        let again = newly_watched(&watched, &grown);
        assert_eq!(
            again.into_iter().collect::<Vec<_>>(),
            [("conversation".to_owned(), two)]
        );
    }

    /// `ERROR_CODES` is what the AsyncAPI document publishes, so a code
    /// written here as a literal would go unlisted.
    #[test]
    fn error_codes_are_named() {
        let source = include_str!("socket.rs");
        // Written in two halves so this line isn't itself one.
        let literal = ["error_", "frame(\""].concat();
        assert!(
            !source.contains(&literal),
            "an error frame's code is a constant listed in ERROR_CODES"
        );
        for code in ERROR_CODES {
            assert!(error_frame(code).contains(code));
        }
    }
}
