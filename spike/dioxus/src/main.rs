//! The Dioxus spike: the app of `spike/solid` and `spike/leptos`, once more.
//! `--features web` builds it for the browser (WebAssembly, rendered in the
//! client like the Solid app, public pages from una-rs's HTML); `--features
//! desktop` builds the same components as a desktop app, where they run as
//! native Rust and only the DOM lives in the system webview.

use dioxus::prelude::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
struct Author {
    id: String,
    #[serde(default)]
    handle: String,
    #[serde(default)]
    display_name: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
struct Card {
    #[serde(default)]
    body_html: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
struct Stats {
    #[serde(default)]
    reactions: i64,
    #[serde(default)]
    comments: i64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
struct ItemViewer {
    #[serde(default)]
    reaction: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
struct Item {
    id: String,
    #[serde(default)]
    author: Option<Author>,
    #[serde(default)]
    card: Option<Card>,
    #[serde(default)]
    stats: Stats,
    #[serde(default)]
    viewer: Option<ItemViewer>,
    #[serde(default)]
    published_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Activity {
    id: String,
    version: String,
    object: Item,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Page<T> {
    items: Vec<T>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct SettingsGroup {
    key: String,
    module: String,
    schema: Value,
    value: Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Block {
    kind: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    title_key: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Cell {
    name: String,
    blocks: Vec<Block>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ResolvedPage {
    #[serde(default)]
    title: String,
    #[serde(default)]
    title_key: Option<String>,
    cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Write {
    key: String,
    method: String,
    path: String,
    body: Option<Value>,
    target: String,
}

/// Writes waiting to be sent, and whether the device is online.
static PENDING: GlobalSignal<Vec<Write>> = Signal::global(Vec::new);
static ONLINE: GlobalSignal<bool> = Signal::global(|| true);

#[derive(Routable, Clone, PartialEq, Debug)]
#[rustfmt::skip]
enum Route {
    #[layout(Frame)]
        #[route("/")]
        Feed {},
        #[route("/posts/:id")]
        Post { id: String },
        #[route("/login")]
        Login {},
        #[route("/studio")]
        StudioIndex {},
        #[route("/studio/settings/:group")]
        StudioSettings { group: String },
        #[route("/:..segments")]
        Resolved { segments: Vec<String> },
}

/// When the process started, for timing the desktop app's first content.
#[cfg(feature = "desktop")]
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn main() {
    #[cfg(feature = "desktop")]
    STARTED.get_or_init(std::time::Instant::now);
    #[cfg(feature = "web")]
    {
        // una-rs's markup for a public page is replaced, as in the Solid spike.
        if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("app")) {
            el.set_inner_html("");
        }
    }
    #[cfg(feature = "floor")]
    dioxus::launch(Floor);
    #[cfg(not(feature = "floor"))]
    dioxus::launch(App);
}

/// `--features web,floor`: the framework's floor (router, one resource, one signal).
#[allow(dead_code, non_snake_case)]
fn Floor() -> Element {
    #[derive(Routable, Clone, PartialEq, Debug)]
    enum R {
        #[route("/")]
        Home {},
    }
    #[component]
    fn Home() -> Element {
        let mut n = use_signal(|| 0);
        let r = use_resource(|| async { String::from("x") });
        rsx! { button { onclick: move |_| n += 1, "{n}" } "{r.read().clone().unwrap_or_default()}" }
    }
    rsx! { Router::<R> {} }
}

#[allow(dead_code, non_snake_case)]
fn App() -> Element {
    use_hook(|| {
        #[cfg(feature = "web")]
        {
            *PENDING.write() = load();
            *ONLINE.write() = web_sys::window().map(|w| w.navigator().on_line()).unwrap_or(true);
            listen_online();
            flush();
            if let Some(p) = web_sys::window().and_then(|w| w.performance()) {
                let _ = p.mark("una-interactive");
            }
            let _ = web_sys::window().map(|w| w.navigator().service_worker().register("/sw.js"));
        }
    });
    rsx! { Router::<Route> {} }
}

#[component]
fn Frame() -> Element {
    let n = PENDING.read().len();
    let net = format!("{}{}", if ONLINE() { "online" } else { "offline" }, if n > 0 { format!(" · {n} to send") } else { String::new() });
    rsx! {
        nav { class: "top",
            Link { to: Route::Feed {}, "una" }
            Link { to: Route::StudioIndex {}, "Studio" }
            span { class: "grow" }
            span { class: "net", "{net}" }
            if !signed_in() {
                Link { to: Route::Login {}, "Sign in" }
            }
        }
        Outlet::<Route> {}
    }
}

#[component]
fn PostCard(activity: Activity, #[props(default)] link: bool) -> Element {
    let item = activity.object;
    let id = item.id.clone();
    let server_mine = item.viewer.as_ref().and_then(|v| v.reaction.clone()).is_some();
    let mut override_mine = use_signal(|| None::<bool>);
    let target = format!("reaction:{id}");
    let queued = PENDING.read().iter().find(|w| w.target == target).map(|w| w.method == "PUT");
    let mine = queued.or(override_mine()).unwrap_or(server_mine);
    let count = item.stats.reactions + mine as i64 - server_mine as i64;
    let author = item.author.clone().unwrap_or_default();
    let published = item.published_at.clone().unwrap_or_default();
    let body = item.card.clone().and_then(|c| c.body_html).unwrap_or_default();
    let toggle = {
        let id = id.clone();
        move |_| {
            let next = !mine;
            override_mine.set(Some(next));
            enqueue(
                if next { "PUT" } else { "DELETE" },
                format!("/content/{id}/reaction"),
                next.then(|| serde_json::json!({ "kind": "like" })),
                target.clone(),
            );
        }
    };
    rsx! {
        article { class: "post", "data-id": "{id}",
            header {
                a { href: "/@{author.handle}", "{author.display_name}" }
                time { datetime: "{published}", "{published}" }
            }
            div { class: "body", dangerous_inner_html: "{body}" }
            footer {
                button {
                    r#type: "button",
                    class: if queued.is_some() { "pending" },
                    "aria-pressed": if mine { "true" } else { "false" },
                    disabled: !signed_in(),
                    onclick: toggle,
                    "♥ "
                    span { "{count}" }
                }
                if link {
                    Link { class: "open", to: Route::Post { id: id.clone() }, "{item.stats.comments} comments" }
                }
            }
        }
    }
}

#[component]
fn Feed() -> Element {
    let path = if signed_in() { "/feeds/home?limit=20" } else { "/feeds/public?limit=20" };
    let page = use_resource(move || api::<Page<Activity>>(path.to_string()));
    rsx! {
        main {
            h1 { if signed_in() { "Home" } else { "Public" } }
            match &*page.read() {
                Some(Ok(p)) => {
                    #[cfg(feature = "desktop")]
                    if let Some(t) = STARTED.get() { eprintln!("feed content after {} ms", t.elapsed().as_millis()); }
                    rsx! { for a in p.items.iter() { PostCard { key: "{a.id}", activity: a.clone(), link: true } } }
                }
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                None => rsx! { p { "Loading…" } },
            }
        }
    }
}

#[component]
fn Post(id: ReadSignal<String>) -> Element {
    let activity = use_resource(move || api::<Activity>(format!("/feed-posts/{}", id())));
    rsx! {
        main {
            match &*activity.read() {
                Some(Ok(a)) => rsx! { PostCard { activity: a.clone() } },
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                None => rsx! { p { "Loading…" } },
            }
        }
    }
}

#[component]
fn Login() -> Element {
    let mut email = use_signal(String::new);
    let mut password = use_signal(String::new);
    let mut error = use_signal(String::new);
    rsx! {
        main {
            h1 { "Sign in" }
            form { class: "schema",
                onsubmit: move |ev| {
                    ev.prevent_default();
                    let body = serde_json::json!({ "email": email(), "password": password(), "client": "web" });
                    spawn(async move {
                        match send("POST", "/auth/login", Some(body), &new_key()).await {
                            Ok(200) => {
                                #[cfg(feature = "web")]
                                let _ = web_sys::window().map(|w| w.location().assign("/"));
                            }
                            Ok(s) => error.set(format!("http_{s}")),
                            Err(e) => error.set(e),
                        }
                    });
                },
                label { "Email " input { r#type: "text", name: "email", oninput: move |e| email.set(e.value()) } }
                label { "Password " input { r#type: "text", name: "password", oninput: move |e| password.set(e.value()) } }
                button { r#type: "submit", "Sign in" }
                if !error().is_empty() { p { class: "error", "{error}" } }
            }
        }
    }
}

#[component]
fn Resolved(segments: ReadSignal<Vec<String>>) -> Element {
    let page = use_resource(move || api::<ResolvedPage>(format!("/layout/resolve?platform=web&path=/{}", segments().join("/"))));
    rsx! {
        main {
            match &*page.read() {
                Some(Ok(p)) => rsx! {
                    h1 { if p.title.is_empty() { "{p.title_key.clone().unwrap_or_default()}" } else { "{p.title}" } }
                    for c in p.cells.iter() {
                        section {
                            h2 { "{c.name}" }
                            ul { for b in c.blocks.iter() { li { code { "{b.kind}" } " {b.title}" } } }
                        }
                    }
                },
                Some(Err(e)) => rsx! { p { class: "error", "Not found ({e})" } },
                None => rsx! { p { "Loading…" } },
            }
        }
    }
}

#[component]
fn StudioIndex() -> Element {
    let groups = use_resource(|| api::<Vec<SettingsGroup>>("/admin/settings".into()));
    rsx! {
        main {
            h1 { "Studio · Settings" }
            match &*groups.read() {
                Some(Ok(g)) => rsx! { ul { for g in g.iter() { li { Link { to: Route::StudioSettings { group: g.key.clone() }, "{g.key}" } " " small { "{g.module}" } } } } },
                Some(Err(e)) => rsx! { p { class: "error", "{e} (sign in as an administrator)" } },
                None => rsx! { p { "Loading…" } },
            }
        }
    }
}

#[component]
fn StudioSettings(group: ReadSignal<String>) -> Element {
    let groups = use_resource(|| api::<Vec<SettingsGroup>>("/admin/settings".into()));
    rsx! {
        main {
            p { Link { to: Route::StudioIndex {}, "← Settings" } }
            match &*groups.read() {
                Some(Ok(g)) => match g.iter().find(|g| g.key == group()) {
                    Some(g) => rsx! { SchemaForm { group: g.clone() } },
                    None => rsx! { p { class: "error", "not_found" } },
                },
                Some(Err(e)) => rsx! { p { class: "error", "{e}" } },
                None => rsx! { p { "Loading…" } },
            }
        }
    }
}

/// Follows `$ref`, merges a single `allOf` and drops a `null` alternative.
fn resolve(mut s: Value, defs: &Map<String, Value>) -> Value {
    for _ in 0..8 {
        if let Some(r) = s.get("$ref").and_then(|r| r.as_str()) {
            let name = r.rsplit('/').next().unwrap_or_default();
            s = defs.get(name).cloned().unwrap_or(Value::Null);
            continue;
        }
        if let Some(Value::Array(a)) = s.get("allOf")
            && a.len() == 1
        {
            s = a[0].clone();
            continue;
        }
        let alts = s.get("anyOf").or_else(|| s.get("oneOf")).and_then(|a| a.as_array()).cloned();
        if let Some(alts) = alts {
            let rest: Vec<_> = alts.into_iter().filter(|a| a.get("type") != Some(&Value::from("null"))).collect();
            if rest.len() == 1 {
                s = rest[0].clone();
                continue;
            }
        }
        if let Some(Value::Array(t)) = s.get("type").cloned() {
            let t: Vec<_> = t.into_iter().filter(|x| x != "null").collect();
            if t.len() == 1 {
                s["type"] = t[0].clone();
                continue;
            }
        }
        break;
    }
    s
}

#[component]
fn SchemaForm(group: SettingsGroup) -> Element {
    let mut defs = group.schema.get("definitions").and_then(|d| d.as_object()).cloned().unwrap_or_default();
    if let Some(d) = group.schema.get("$defs").and_then(|d| d.as_object()) {
        defs.extend(d.clone());
    }
    let root = resolve(group.schema.clone(), &defs);
    let initial = group.value.as_object().cloned().unwrap_or_default();
    let mut value = use_signal(move || initial);
    let mut status = use_signal(String::new);
    let fields: Vec<(String, Value)> = root
        .get("properties")
        .and_then(|p| p.as_object())
        .map(|p| p.iter().map(|(k, v)| (k.clone(), resolve(v.clone(), &defs))).collect())
        .unwrap_or_default();
    let key = group.key.clone();
    rsx! {
        form { class: "schema",
            onsubmit: move |ev| {
                ev.prevent_default();
                status.set("Saving…".into());
                let key = key.clone();
                let body = Value::Object(value());
                spawn(async move {
                    status.set(match send("PUT", &format!("/admin/settings/{key}"), Some(body), &new_key()).await {
                        Ok(200) => "Saved".into(),
                        Ok(s) => s.to_string(),
                        Err(e) => e,
                    });
                });
            },
            h1 { "{group.key}" }
            for (name, s) in fields.into_iter() {
                {
                    let kind = s.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string();
                    let description = s.get("description").and_then(|d| d.as_str()).map(String::from);
                    let current = value.read().get(&name).cloned().unwrap_or(Value::Null);
                    let n = name.clone();
                    let mut set = move |v: Value| { value.write().insert(n.clone(), v); };
                    let input = if let Some(options) = s.get("enum").and_then(|e| e.as_array()).cloned() {
                        rsx! {
                            select { onchange: move |e| set(Value::from(e.value())),
                                for o in options.iter().map(|o| o.as_str().map(String::from).unwrap_or_else(|| o.to_string())) {
                                    option { value: "{o}", selected: current.as_str() == Some(o.as_str()), "{o}" }
                                }
                            }
                        }
                    } else if kind == "boolean" {
                        rsx! { input { r#type: "checkbox", checked: current.as_bool().unwrap_or(false), onchange: move |e| set(Value::from(e.checked())) } }
                    } else if kind == "integer" || kind == "number" {
                        rsx! { input { r#type: "number", value: "{current}", oninput: move |e| set(serde_json::from_str(&e.value()).unwrap_or(Value::Null)) } }
                    } else if kind == "string" {
                        rsx! { input { r#type: "text", value: current.as_str().unwrap_or("").to_string(), oninput: move |e| set(Value::from(e.value())) } }
                    } else {
                        rsx! { textarea { rows: "3", value: "{current}", onchange: move |e| set(serde_json::from_str(&e.value()).unwrap_or(Value::Null)) } }
                    };
                    rsx! {
                        label { key: "{name}",
                            "{name}"
                            {input}
                            if let Some(d) = description { small { "{d}" } }
                        }
                    }
                }
            }
            button { r#type: "submit", "Save" }
            " "
            span { "{status}" }
        }
    }
}

// Talking to una-rs. In the browser: same-origin fetch. On the desktop: native
// HTTP from Rust (the webview only draws), so no CORS and no wasm.

fn new_key() -> String {
    #[cfg(feature = "web")]
    {
        web_sys::window().and_then(|w| w.crypto().ok()).map(|c| c.random_uuid()).unwrap_or_default()
    }
    #[cfg(not(feature = "web"))]
    {
        format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos())
    }
}

#[cfg(feature = "web")]
fn csrf() -> Option<String> {
    use wasm_bindgen::JsCast;
    let doc = web_sys::window()?.document()?.dyn_into::<web_sys::HtmlDocument>().ok()?;
    let cookies = doc.cookie().ok()?;
    cookies.split("; ").find_map(|p| p.strip_prefix("una_csrf=").map(String::from))
}

fn signed_in() -> bool {
    #[cfg(feature = "web")]
    {
        csrf().is_some()
    }
    #[cfg(not(feature = "web"))]
    {
        false
    }
}

#[cfg(feature = "desktop")]
fn base() -> String {
    std::env::var("UNA_API").unwrap_or_else(|_| "http://127.0.0.1:8130".into())
}

async fn api<T: DeserializeOwned>(path: String) -> Result<T, String> {
    #[cfg(feature = "web")]
    {
        // A page una-rs rendered carries its data: the first read needs no request.
        if let Some(el) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.get_element_by_id("una-data")) {
            if let Ok(seed) = serde_json::from_str::<Value>(&el.text_content().unwrap_or_default()) {
                if seed["path"] == path {
                    el.remove();
                    return serde_json::from_value(seed["value"].clone()).map_err(|e| e.to_string());
                }
            }
        }
        let res = gloo_net::http::Request::get(&format!("/api/v1{path}")).send().await.map_err(|e| e.to_string())?;
        if !res.ok() {
            let status = res.status();
            let code = res.json::<Value>().await.ok().and_then(|v| v["code"].as_str().map(String::from));
            return Err(code.unwrap_or_else(|| format!("http_{status}")));
        }
        res.json::<T>().await.map_err(|e| e.to_string())
    }
    #[cfg(feature = "desktop")]
    {
        let res = reqwest::get(format!("{}/api/v1{path}", base())).await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("http_{}", res.status().as_u16()));
        }
        let bytes = res.bytes().await.map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }
    #[cfg(not(any(feature = "web", feature = "desktop")))]
    {
        let _ = path;
        Err("no runtime".into())
    }
}

async fn send(method: &str, path: &str, body: Option<Value>, key: &str) -> Result<u16, String> {
    #[cfg(feature = "web")]
    {
        use gloo_net::http::{Method, RequestBuilder};
        let method = match method {
            "PUT" => Method::PUT,
            "DELETE" => Method::DELETE,
            _ => Method::POST,
        };
        let mut req = RequestBuilder::new(&format!("/api/v1{path}")).method(method).header("idempotency-key", key).header("accept", "application/json");
        if let Some(token) = csrf() {
            req = req.header("x-csrf-token", &token);
        }
        let res = match body {
            Some(v) => req.json(&v).map_err(|e| e.to_string())?.send().await,
            None => req.send().await,
        }
        .map_err(|e| e.to_string())?;
        Ok(res.status())
    }
    #[cfg(not(feature = "web"))]
    {
        let _ = (method, path, body, key);
        Err("signed-out spike: writes are web-only".into())
    }
}

// The outbox: writes made offline wait in localStorage with their key.

const STORE: &str = "una-outbox";

fn enqueue(method: &str, path: String, body: Option<Value>, target: String) {
    PENDING.write().retain(|w| w.target != target);
    PENDING.write().push(Write { key: new_key(), method: method.into(), path, body, target });
    save();
    flush();
}

fn flush() {
    spawn(async move {
        #[cfg(feature = "web")]
        if !web_sys::window().map(|w| w.navigator().on_line()).unwrap_or(true) {
            return;
        }
        loop {
            let Some(w) = PENDING.peek().first().cloned() else { break };
            let status = match send(&w.method, &w.path, w.body.clone(), &w.key).await {
                Ok(s) => s,
                Err(_) => break, // still offline: keep it, keep the order
            };
            if status >= 500 || status == 429 {
                break;
            }
            PENDING.write().retain(|x| x.key != w.key);
            save();
        }
    });
}

#[cfg(feature = "web")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

#[cfg(feature = "web")]
fn load() -> Vec<Write> {
    storage().and_then(|s| s.get_item(STORE).ok().flatten()).and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
}

fn save() {
    #[cfg(feature = "web")]
    if let Some(s) = storage() {
        let _ = s.set_item(STORE, &serde_json::to_string(&*PENDING.peek()).unwrap_or_default());
    }
    #[cfg(not(feature = "web"))]
    let _ = STORE;
}

#[cfg(feature = "web")]
fn listen_online() {
    use wasm_bindgen::{JsCast, closure::Closure};
    let Some(w) = web_sys::window() else { return };
    let on = Closure::<dyn FnMut()>::new(move || {
        *ONLINE.write() = true;
        flush();
    });
    let off = Closure::<dyn FnMut()>::new(move || *ONLINE.write() = false);
    let _ = w.add_event_listener_with_callback("online", on.as_ref().unchecked_ref());
    let _ = w.add_event_listener_with_callback("offline", off.as_ref().unchecked_ref());
    on.forget();
    off.forget();
}
