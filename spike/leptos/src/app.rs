use leptos::prelude::*;
use leptos_router::{
    SsrMode,
    components::{Route, Router, Routes},
    hooks::{use_location, use_params_map},
    path,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};

use crate::outbox::Outbox;

// The parts of una-rs's answers this spike reads.

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Author {
    pub id: String,
    #[serde(default)]
    pub handle: String,
    #[serde(default)]
    pub display_name: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Card {
    #[serde(default)]
    pub body_html: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Stats {
    #[serde(default)]
    pub reactions: i64,
    #[serde(default)]
    pub comments: i64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct ItemViewer {
    #[serde(default)]
    pub reaction: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Item {
    pub id: String,
    #[serde(default)]
    pub author: Option<Author>,
    #[serde(default)]
    pub card: Option<Card>,
    #[serde(default)]
    pub stats: Stats,
    #[serde(default)]
    pub viewer: Option<ItemViewer>,
    #[serde(default)]
    pub published_at: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Activity {
    pub id: String,
    pub version: String,
    pub object: Item,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsGroup {
    pub key: String,
    pub module: String,
    pub schema: Value,
    pub value: Value,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_key: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub name: String,
    pub blocks: Vec<Block>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedPage {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_key: Option<String>,
    pub cells: Vec<Cell>,
}

/// The request's cookie on the server; the browser sends its own.
pub fn cookie_header() -> Option<String> {
    #[cfg(feature = "ssr")]
    {
        use_context::<axum::http::request::Parts>()
            .and_then(|p| p.headers.get(axum::http::header::COOKIE).and_then(|v| v.to_str().ok()).map(String::from))
    }
    #[cfg(not(feature = "ssr"))]
    {
        csrf().map(|c| format!("una_csrf={c}"))
    }
}

fn has_session(cookie: &Option<String>) -> bool {
    cookie.as_deref().is_some_and(|c| c.contains("una_session=") || c.contains("una_csrf="))
}

#[cfg(feature = "hydrate")]
pub fn csrf() -> Option<String> {
    use wasm_bindgen::JsCast;
    let doc = document().dyn_into::<web_sys::HtmlDocument>().ok()?;
    let cookies = doc.cookie().ok()?;
    cookies.split("; ").find_map(|p| p.strip_prefix("una_csrf=").map(String::from))
}
#[cfg(not(feature = "hydrate"))]
pub fn csrf() -> Option<String> {
    None
}

/// A GET of una-rs's API. On the server it's a call to `una serve` (in una-rs
/// itself it would be a service call); in the browser, a fetch.
pub async fn api<T: DeserializeOwned>(path: String, cookie: Option<String>) -> Result<T, String> {
    #[cfg(feature = "ssr")]
    {
        static HTTP: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(reqwest::Client::new);
        let base = std::env::var("UNA_API").unwrap_or_else(|_| "http://127.0.0.1:8130".into());
        let mut req = HTTP.get(format!("{base}/api/v1{path}"));
        if let Some(c) = cookie {
            req = req.header("cookie", c);
        }
        let res = req.send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("http_{}", res.status().as_u16()));
        }
        let bytes = res.bytes().await.map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }
    #[cfg(all(feature = "hydrate", not(feature = "ssr")))]
    {
        let _ = cookie;
        let res = gloo_net::http::Request::get(&format!("/api/v1{path}")).send().await.map_err(|e| e.to_string())?;
        if !res.ok() {
            let status = res.status();
            let code = res.json::<Value>().await.ok().and_then(|v| v["code"].as_str().map(String::from));
            return Err(code.unwrap_or_else(|| format!("http_{status}")));
        }
        res.json::<T>().await.map_err(|e| e.to_string())
    }
    #[cfg(not(any(feature = "ssr", feature = "hydrate")))]
    {
        let _ = (path, cookie);
        Err("no runtime".into())
    }
}

#[cfg(feature = "ssr")]
fn sendable<F: std::future::Future + Send + 'static>(f: F) -> F {
    f
}
#[cfg(not(feature = "ssr"))]
fn sendable<F: std::future::Future + 'static>(f: F) -> send_wrapper::SendWrapper<F> {
    send_wrapper::SendWrapper::new(f)
}

/// A write, with the Idempotency-Key chosen when it was made.
#[cfg(feature = "hydrate")]
pub async fn send(method: &str, path: &str, body: Option<Value>, key: &str) -> Result<u16, String> {
    use gloo_net::http::{Method, RequestBuilder};
    let method = match method {
        "PUT" => Method::PUT,
        "DELETE" => Method::DELETE,
        _ => Method::POST,
    };
    let mut req = RequestBuilder::new(&format!("/api/v1{path}"))
        .method(method)
        .header("idempotency-key", key)
        .header("accept", "application/json");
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

#[derive(Clone, Copy)]
pub struct SignedIn(pub RwSignal<bool>);

pub fn shell(options: LeptosOptions) -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"una"</title>
                <link rel="stylesheet" href="/pkg/app.css"/>
                <HydrationScripts options/>
            </head>
            <body>
                <App/>
            </body>
        </html>
    }
}

/// The offline fallback: no markup, so the client mounts instead of hydrating.
pub fn app_shell(options: LeptosOptions) -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8"/>
                <meta name="viewport" content="width=device-width, initial-scale=1"/>
                <title>"una"</title>
                <link rel="stylesheet" href="/pkg/app.css"/>
                <HydrationScripts options/>
            </head>
            <body data-shell=""></body>
        </html>
    }
}

#[component]
pub fn App() -> impl IntoView {
    let outbox = Outbox::provide();
    let signed = RwSignal::new(false);
    provide_context(SignedIn(signed));
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| signed.set(csrf().is_some()));
    let net = move || {
        let n = outbox.pending.with(|p| p.len());
        format!(
            "{}{}",
            if outbox.online.get() { "online" } else { "offline" },
            if n > 0 { format!(" · {n} to send") } else { String::new() }
        )
    };
    view! {
        <Router>
            <nav class="top">
                <a href="/">"una"</a>
                <a href="/studio">"Studio"</a>
                <span class="grow"></span>
                <span class="net">{net}</span>
                <Show when=move || !signed.get()>
                    <a href="/login">"Sign in"</a>
                </Show>
            </nav>
            <Routes fallback=|| view! { <Resolved/> }>
                <Route path=path!("/") view=Feed/>
                <Route path=path!("/posts/:id") view=Post ssr=SsrMode::Async/>
                <Route path=path!("/login") view=Login/>
                <Route path=path!("/studio") view=StudioIndex/>
                <Route path=path!("/studio/settings/:key") view=StudioSettings/>
            </Routes>
        </Router>
    }
}

#[component]
fn PostCard(activity: Activity, #[prop(optional)] link: bool) -> impl IntoView {
    let outbox = expect_context::<Outbox>();
    let signed = expect_context::<SignedIn>().0;
    let item = activity.object;
    let id = item.id.clone();
    let server_mine = item.viewer.as_ref().and_then(|v| v.reaction.clone()).is_some();
    let base = item.stats.reactions;
    let override_mine = RwSignal::new(None::<bool>);
    let target = format!("reaction:{id}");
    let queued = {
        let target = target.clone();
        Memo::new(move |_| outbox.pending.with(|p| p.iter().find(|w| w.target == target).map(|w| w.method == "PUT")))
    };
    let mine = Memo::new(move |_| queued.get().or(override_mine.get()).unwrap_or(server_mine));
    let toggle = {
        let id = id.clone();
        move |_| {
            let next = !mine.get_untracked();
            override_mine.set(Some(next));
            outbox.enqueue(
                if next { "PUT" } else { "DELETE" },
                format!("/content/{id}/reaction"),
                next.then(|| serde_json::json!({ "kind": "like" })),
                target.clone(),
            );
        }
    };
    let author = item.author.unwrap_or_default();
    // The same text on the server and in the browser, so hydration matches.
    let published = item.published_at.unwrap_or_default();
    let body = item.card.and_then(|c| c.body_html).unwrap_or_default();
    let comments = item.stats.comments;
    view! {
        <article class="post" data-id=id.clone()>
            <header>
                <a href=format!("/@{}", author.handle)>{author.display_name}</a>
                <time datetime=published.clone()>{published.clone()}</time>
            </header>
            <div class="body" inner_html=body></div>
            <footer>
                <button
                    type="button"
                    class:pending=move || queued.get().is_some()
                    aria-pressed=move || if mine.get() { "true" } else { "false" }
                    disabled=move || !signed.get()
                    on:click=toggle
                >
                    "♥ "
                    <span>{move || base + mine.get() as i64 - server_mine as i64}</span>
                </button>
                {link.then(|| view! { <a class="open" href=format!("/posts/{id}")>{comments} " comments"</a> })}
            </footer>
        </article>
    }
}

fn error_view(e: String) -> AnyView {
    view! { <p class="error">{e}</p> }.into_any()
}

#[component]
fn Feed() -> impl IntoView {
    let cookie = cookie_header();
    let personal = has_session(&cookie);
    let path = if personal { "/feeds/home?limit=20" } else { "/feeds/public?limit=20" };
    let page = Resource::new(|| (), move |_| sendable(api::<Page<Activity>>(path.to_string(), cookie.clone())));
    view! {
        <main>
            <h1>{if personal { "Home" } else { "Public" }}</h1>
            <Suspense fallback=|| view! { <p>"Loading…"</p> }>
                {move || Suspend::new(async move {
                    match page.await {
                        Ok(p) => p.items.into_iter().map(|a| view! { <PostCard activity=a link=true/> }).collect_view().into_any(),
                        Err(e) => error_view(e),
                    }
                })}
            </Suspense>
        </main>
    }
}

#[component]
fn Post() -> impl IntoView {
    let params = use_params_map();
    let id = move || params.read().get("id").unwrap_or_default();
    // Rendered as a guest whoever asks, so the HTML is the same for everyone
    // and a CDN may keep it; the viewer's own state is read after hydration.
    #[cfg(feature = "ssr")]
    if let Some(res) = use_context::<leptos_axum::ResponseOptions>() {
        res.insert_header(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("public, max-age=0, s-maxage=60, stale-while-revalidate=600"),
        );
    }
    let public = Resource::new(id, |id| sendable(api::<Activity>(format!("/feed-posts/{id}"), None)));
    // Read only in the browser, after hydration, outside what <Suspense> waits for.
    let mine = RwSignal::new(None::<Activity>);
    #[cfg(feature = "hydrate")]
    Effect::new(move |_| {
        let id = id();
        if csrf().is_some() {
            leptos::task::spawn_local(async move {
                if let Ok(a) = api::<Activity>(format!("/feed-posts/{id}"), None).await {
                    mine.set(Some(a));
                }
            });
        }
    });
    view! {
        <main>
            <Suspense fallback=|| view! { <p>"Loading…"</p> }>
                {move || Suspend::new(async move {
                    match public.await {
                        Ok(a) => (move || {
                            let a = mine.get().unwrap_or_else(|| a.clone());
                            view! { <PostCard activity=a/> }
                        }).into_any(),
                        Err(e) => error_view(e),
                    }
                })}
            </Suspense>
        </main>
    }
}

#[component]
fn Login() -> impl IntoView {
    let error = RwSignal::new(String::new());
    let submit = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        #[cfg(feature = "hydrate")]
        {
            use wasm_bindgen::JsCast;
            let form = ev.target().unwrap().unchecked_into::<web_sys::HtmlFormElement>();
            let field = |name: &str| {
                form.elements().named_item(name).map(|e| e.unchecked_into::<web_sys::HtmlInputElement>().value()).unwrap_or_default()
            };
            let body = serde_json::json!({ "email": field("email"), "password": field("password"), "client": "web" });
            let key = window().crypto().map(|c| c.random_uuid()).unwrap_or_default();
            leptos::task::spawn_local(async move {
                match send("POST", "/auth/login", Some(body), &key).await {
                    Ok(200) => {
                        let _ = window().location().assign("/");
                    }
                    Ok(s) => error.set(format!("http_{s}")),
                    Err(e) => error.set(e),
                }
            });
        }
    };
    view! {
        <main>
            <h1>"Sign in"</h1>
            <form class="schema" on:submit=submit>
                <label>"Email " <input type="text" name="email" autocomplete="username"/></label>
                <label>"Password " <input type="text" name="password" autocomplete="current-password"/></label>
                <button type="submit">"Sign in"</button>
                <Show when=move || !error.get().is_empty()>
                    <p class="error">{move || error.get()}</p>
                </Show>
            </form>
        </main>
    }
}

/// Every other path: whatever una-rs's layout says is there.
#[component]
fn Resolved() -> impl IntoView {
    let location = use_location();
    let page = Resource::new(
        move || location.pathname.get(),
        |path| sendable(api::<ResolvedPage>(format!("/layout/resolve?platform=web&path={}", path), None)),
    );
    view! {
        <main>
            <Suspense fallback=|| view! { <p>"Loading…"</p> }>
                {move || Suspend::new(async move {
                    match page.await {
                        Ok(p) => view! {
                            <h1>{if p.title.is_empty() { p.title_key.unwrap_or_default() } else { p.title }}</h1>
                            {p.cells.into_iter().map(|c| view! {
                                <section>
                                    <h2>{c.name}</h2>
                                    <ul>
                                        {c.blocks.into_iter().map(|b| view! {
                                            <li><code>{b.kind}</code> " " {if b.title.is_empty() { b.title_key.unwrap_or_default() } else { b.title }}</li>
                                        }).collect_view()}
                                    </ul>
                                </section>
                            }).collect_view()}
                        }.into_any(),
                        Err(e) => error_view(format!("Not found ({e})")),
                    }
                })}
            </Suspense>
        </main>
    }
}

fn settings_resource() -> Resource<Result<Vec<SettingsGroup>, String>> {
    let cookie = cookie_header();
    Resource::new(|| (), move |_| sendable(api::<Vec<SettingsGroup>>("/admin/settings".into(), cookie.clone())))
}

#[component]
fn StudioIndex() -> impl IntoView {
    let groups = settings_resource();
    view! {
        <main>
            <h1>"Studio · Settings"</h1>
            <Suspense fallback=|| view! { <p>"Loading…"</p> }>
                {move || Suspend::new(async move {
                    match groups.await {
                        Ok(g) => view! {
                            <ul>
                                {g.into_iter().map(|g| view! {
                                    <li><a href=format!("/studio/settings/{}", g.key)>{g.key.clone()}</a> " " <small>{g.module}</small></li>
                                }).collect_view()}
                            </ul>
                        }.into_any(),
                        Err(e) => error_view(format!("{e} (sign in as an administrator)")),
                    }
                })}
            </Suspense>
        </main>
    }
}

#[component]
fn StudioSettings() -> impl IntoView {
    let params = use_params_map();
    let groups = settings_resource();
    view! {
        <main>
            <p><a href="/studio">"← Settings"</a></p>
            <Suspense fallback=|| view! { <p>"Loading…"</p> }>
                {move || Suspend::new(async move {
                    let key = params.read().get("key").unwrap_or_default();
                    match groups.await.map(|g| g.into_iter().find(|g| g.key == key)) {
                        Ok(Some(g)) => view! { <SchemaForm group=g/> }.into_any(),
                        Ok(None) => error_view("not_found".into()),
                        Err(e) => error_view(e),
                    }
                })}
            </Suspense>
        </main>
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
fn SchemaForm(group: SettingsGroup) -> impl IntoView {
    let mut defs = group.schema.get("definitions").and_then(|d| d.as_object()).cloned().unwrap_or_default();
    if let Some(d) = group.schema.get("$defs").and_then(|d| d.as_object()) {
        defs.extend(d.clone());
    }
    let root = resolve(group.schema.clone(), &defs);
    let value = RwSignal::new(group.value.as_object().cloned().unwrap_or_default());
    let status = RwSignal::new(String::new());
    let key = group.key.clone();
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        status.set("Saving…".into());
        #[cfg(feature = "hydrate")]
        {
            let key = key.clone();
            let body = Value::Object(value.get_untracked());
            let ikey = window().crypto().map(|c| c.random_uuid()).unwrap_or_default();
            leptos::task::spawn_local(async move {
                let s = send("PUT", &format!("/admin/settings/{key}"), Some(body), &ikey).await;
                status.set(match s {
                    Ok(200) => "Saved".into(),
                    Ok(s) => s.to_string(),
                    Err(e) => e,
                });
            });
        }
        #[cfg(not(feature = "hydrate"))]
        let _ = &key;
    };
    let fields = root.get("properties").and_then(|p| p.as_object()).cloned().unwrap_or_default();
    view! {
        <form class="schema" on:submit=save>
            <h1>{group.key.clone()}</h1>
            {fields.into_iter().map(|(name, raw)| {
                let s = resolve(raw, &defs);
                let kind = s.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string();
                let description = s.get("description").and_then(|d| d.as_str()).map(String::from);
                let current = { let name = name.clone(); move || value.with(|v| v.get(&name).cloned().unwrap_or(Value::Null)) };
                let set = { let name = name.clone(); move |v: Value| value.update(|m| { m.insert(name.clone(), v); }) };
                let input = if let Some(options) = s.get("enum").and_then(|e| e.as_array()).cloned() {
                    let current = current.clone();
                    view! {
                        <select on:change:target=move |e| set(Value::from(e.target().value()))>
                            {options.into_iter().map(|o| {
                                let o = o.as_str().map(String::from).unwrap_or_else(|| o.to_string());
                                let selected = { let o = o.clone(); let current = current.clone(); move || current().as_str() == Some(o.as_str()) };
                                view! { <option value=o.clone() selected=selected>{o.clone()}</option> }
                            }).collect_view()}
                        </select>
                    }.into_any()
                } else if kind == "boolean" {
                    view! { <input type="checkbox" prop:checked=move || current().as_bool().unwrap_or(false) on:change:target=move |e| set(Value::from(e.target().checked()))/> }.into_any()
                } else if kind == "integer" || kind == "number" {
                    view! { <input type="number" prop:value=move || current().to_string() on:input:target=move |e| set(serde_json::from_str(&e.target().value()).unwrap_or(Value::Null))/> }.into_any()
                } else if kind == "string" {
                    view! { <input type="text" prop:value=move || current().as_str().unwrap_or("").to_string() on:input:target=move |e| set(Value::from(e.target().value()))/> }.into_any()
                } else {
                    view! { <textarea rows="3" prop:value=move || current().to_string() on:change:target=move |e| set(serde_json::from_str(&e.target().value()).unwrap_or(Value::Null))></textarea> }.into_any()
                };
                view! {
                    <label>
                        {name.clone()}
                        {input}
                        {description.map(|d| view! { <small>{d}</small> })}
                    </label>
                }
            }).collect_view()}
            <button type="submit">"Save"</button>
            " "
            <span>{move || status.get()}</span>
        </form>
    }
}
