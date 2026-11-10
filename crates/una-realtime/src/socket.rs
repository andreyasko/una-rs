//! One WebSocket connection: the messages a client sends and the rounds
//! that answer what changed for it.

use super::*;

/// Opens a WebSocket that receives the acting profile's messages, as JSON
/// text frames `{"type": ..., "data": ...}`. Reconnect after switching
/// profiles.
///
/// To receive the change stream, send `{"type": "hello", "cursor": ...,
/// "holds": [...], "heads": {...}}` (as `POST /sync` takes them). The answer
/// is a `sync` frame shaped like `POST /sync`'s, and more follow as things
/// change. Then `{"type": "hold", "holds": [...], "heads": {...}}` adds
/// entities and lists,
/// `{"type": "release", "holds": [...]}` drops them (versions ignored) and
/// `{"type": "sync"}` asks for a round now, such as when the app returns to
/// the foreground. A refused message is answered with an `error` frame.
///
/// `{"type": "subscribe", "topics": [...]}` subscribes to topics such as
/// `admin.dashboard`, each checked against the viewer's permissions when
/// asked and again every half minute; the answer is a `subscribed` frame
/// listing what was accepted and refused. Topic messages arrive as
/// `{"type": <topic>, "data": ...}`. `unsubscribe` takes the same shape.
#[utoipa::path(
    get, path = "/realtime", tag = "realtime", operation_id = "connectRealtime",
    responses((status = 101, description = "Switched to the WebSocket protocol.")),
)]
pub(crate) async fn connect(
    State(state): State<AppState>,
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
    viewer.require_profile()?;
    Ok(upgrade
        .max_message_size(MAX_MESSAGE)
        // Frames are small and written as they're made: the library's
        // 128 KiB buffers would cost each connection a quarter megabyte.
        .read_buffer_size(READ_BUFFER)
        .write_buffer_size(0)
        .on_upgrade(move |socket| session(state, viewer, socket)))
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
const MAX_TOPICS: usize = 16;

/// A connection's side of the change stream, once it said hello.
#[derive(Default)]
struct Stream {
    cursor: Option<String>,
    holds: HashMap<(String, Id), Held>,
    heads: BTreeMap<String, Id>,
    /// Which held entities each watched item concerns.
    concerns: HashMap<Id, HashSet<(String, Id)>>,
    badges: BTreeMap<String, i64>,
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

async fn session(state: AppState, mut viewer: Viewer, mut socket: WebSocket) {
    let Some(profile) = viewer.profile_id else {
        return;
    };
    let hub = state.ext::<Hub>();
    let (id, mut signals, changed) = hub.join(profile);
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut stream: Option<Stream> = None;
    let mut due = Due::default();
    let mut rewatch = false;
    let mut topics: HashSet<String> = HashSet::new();
    let mut unchecked = 0;
    loop {
        let wake = due.at;
        let outgoing: Option<String> = tokio::select! {
            signal = signals.recv() => match signal {
                Some(Signal::Hint(text)) => {
                    if stream.is_some() {
                        due.lists = true;
                        due.mark();
                    }
                    Some(text)
                }
                None => break,
            },
            () = changed.notify.notified() => {
                let items = changed.take();
                if stream.is_some() && !items.is_empty() {
                    due.items.extend(items);
                    due.mark();
                }
                None
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(Message::Text(text))) => {
                    match serde_json::from_str::<ClientMessage>(&text) {
                        Ok(ClientMessage::Subscribe { topics: asked }) => {
                            let mut accepted = Vec::new();
                            let mut refused = Vec::new();
                            for topic in asked {
                                let allowed = topics.len() < MAX_TOPICS
                                    && state.ext::<Topics>().authorize(&state, &viewer, &topic).await;
                                if allowed {
                                    hub.subscribe(id, &topic);
                                    topics.insert(topic.clone());
                                    accepted.push(topic);
                                } else {
                                    refused.push(topic);
                                }
                            }
                            Some(serde_json::json!({
                                "type": "subscribed",
                                "data": { "topics": accepted, "refused": refused },
                            }).to_string())
                        }
                        Ok(ClientMessage::Unsubscribe { topics: dropped }) => {
                            for topic in dropped {
                                hub.unsubscribe(id, &topic);
                                topics.remove(&topic);
                            }
                            None
                        }
                        Ok(message) => {
                            let s = stream.get_or_insert_with(Stream::default);
                            match message {
                                ClientMessage::Hello { cursor, holds, heads } => {
                                    *s = Stream { cursor, heads, ..Stream::default() };
                                    hold(s, holds);
                                    due.lists = true;
                                    due.all_holds = true;
                                    due.at = Some(Instant::now());
                                    None
                                }
                                ClientMessage::Hold { holds, heads } => {
                                    due.held.extend(holds.iter().map(|h| (h.kind.clone(), h.id)));
                                    hold(s, holds);
                                    if !heads.is_empty() {
                                        s.heads.extend(heads);
                                        due.lists = true;
                                    }
                                    due.mark();
                                    None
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
                                    rewatch = true;
                                    None
                                }
                                ClientMessage::Sync => {
                                    due.lists = true;
                                    due.all_holds = true;
                                    due.at = Some(Instant::now());
                                    None
                                }
                                // Answered above.
                                ClientMessage::Subscribe { .. } | ClientMessage::Unsubscribe { .. } => None,
                            }
                        }
                        Err(_) => Some(error_frame("invalid_message")),
                    }
                }
                Some(Ok(_)) => None,
            },
            () = sleep_until(wake), if wake.is_some() => {
                // Rounds over held items only go to the batcher, which takes
                // turns for its batches; others take a turn here. Waiting
                // for one gathers whatever else changed meanwhile.
                let batcher = (!due.lists && !due.all_holds).then(|| hub.batcher()).flatten();
                let _turn = match batcher {
                    Some(_) => None,
                    None => hub.rounds.acquire().await.ok(),
                };
                due.items.extend(changed.take());
                let round = std::mem::take(&mut due);
                match &mut stream {
                    Some(s) => {
                        rewatch = true;
                        match run_round(&state, &viewer, s, round, batcher).await {
                            Ok((text, more)) => {
                                if more {
                                    due.lists = true;
                                    due.at = Some(Instant::now());
                                }
                                text
                            }
                            Err(code) => Some(error_frame(&code)),
                        }
                    }
                    None => None,
                }
            },
            _ = ping.tick() => {
                // A signed-out or suspended session stops receiving, and the
                // viewer's roles and profile are read again: they can change
                // while the connection stays open. One failed check is let
                // pass; a second in a row closes, so the client reconnects.
                match una_identity::viewer_for_session(&state, viewer.session_id).await {
                    Ok(Some(now)) if now.profile_id == viewer.profile_id => {
                        viewer = now;
                        unchecked = 0;
                    }
                    Err(_) if unchecked == 0 => unchecked = 1,
                    _ => {
                        let _ = socket.send(Message::Close(None)).await;
                        break;
                    }
                }
                // Permissions can be taken away while a topic stays open.
                let mut lost = Vec::new();
                for topic in &topics {
                    if !state.ext::<Topics>().authorize(&state, &viewer, topic).await {
                        lost.push(topic.clone());
                    }
                }
                for topic in &lost {
                    hub.unsubscribe(id, topic);
                    topics.remove(topic);
                }
                if !lost.is_empty() {
                    let frame = serde_json::json!({ "type": "unsubscribed", "data": { "topics": lost } });
                    if socket.send(Message::Text(frame.to_string().into())).await.is_err() { break }
                }
                if socket.send(Message::Ping(Default::default())).await.is_err() { break }
                None
            },
        };
        if rewatch && let Some(stream) = &stream {
            hub.watch(id, stream.concerns.keys().copied().collect());
            rewatch = false;
        }
        if let Some(text) = outgoing
            && socket.send(Message::Text(text.into())).await.is_err()
        {
            break;
        }
    }
    hub.leave(profile, id);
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

/// Runs one round for an open connection and updates what it holds.
/// Returns the frame to send, if anything changed, and whether more is
/// waiting.
async fn run_round(
    state: &AppState,
    viewer: &Viewer,
    stream: &mut Stream,
    due: Due,
    batcher: Option<mpsc::UnboundedSender<Job>>,
) -> std::result::Result<(Option<String>, bool), String> {
    let holds: Vec<Held> = if due.all_holds {
        stream.holds.values().cloned().collect()
    } else {
        let mut keys = due.held.clone();
        for item in &due.items {
            keys.extend(stream.concerns.get(item).into_iter().flatten().cloned());
        }
        keys.iter()
            .filter_map(|k| stream.holds.get(k).cloned())
            .collect()
    };
    if !due.lists && holds.is_empty() {
        return Ok((None, false));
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
    let (response, watch) = match batcher {
        Some(batcher) => {
            let (reply, answer) = tokio::sync::oneshot::channel();
            batcher
                .send(Job {
                    viewer: viewer.clone(),
                    holds: request.holds.clone(),
                    reply,
                })
                .map_err(|_| "unavailable".to_owned())?;
            let (changes, watch) = answer.await.map_err(|_| "unavailable".to_owned())??;
            // Nothing but held items: the cursor, lists and badges stay.
            let response = SyncResponse {
                cursor: stream.cursor.clone().unwrap_or_default(),
                changes,
                badges: stream.badges.clone(),
                ..SyncResponse::default()
            };
            (response, watch)
        }
        None => {
            let (response, watch) = sync::round(state, viewer, &request, due.lists)
                .await
                .map_err(|e| una_kernel::http::ApiError::from(e).code().to_owned())?;
            stream.cursor = Some(response.cursor.clone());
            (response, watch)
        }
    };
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
    let badges_changed = response.badges != stream.badges;
    stream.badges.clone_from(&response.badges);
    let lists_changed = response
        .lists
        .values()
        .any(|l| !l.entries.is_empty() || l.gap);
    let more = response.more;
    if response.changes.is_empty() && !lists_changed && !badges_changed && !response.reset && !more
    {
        return Ok((None, false));
    }
    Ok((
        Some(serde_json::json!({ "type": "sync", "data": response }).to_string()),
        more,
    ))
}
