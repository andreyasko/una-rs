//! The Leptos spike: the same app as `spike/solid`, written once in Rust. The
//! server (feature `ssr`) renders every route inside axum; the browser
//! (feature `hydrate`, compiled to WebAssembly) hydrates that HTML and takes
//! over navigation. One component tree, so no template is written twice.

pub mod app;
pub mod outbox;

#[cfg(all(feature = "hydrate", not(feature = "floor")))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn hydrate() {
    console_error_panic_hook::set_once();
    let document = leptos::prelude::document();
    // `/app-shell` (the offline fallback) has no server markup to adopt.
    let shell = document.body().is_some_and(|b| b.has_attribute("data-shell"));
    if shell {
        leptos::mount::mount_to_body(app::App);
    } else {
        leptos::mount::hydrate_body(app::App);
    }
    let window = leptos::prelude::window();
    if let Some(p) = window.performance() {
        let _ = p.mark("una-interactive");
    }
    let _ = window.navigator().service_worker().register("/sw.js");
}

/// `--features hydrate,floor`: the framework's floor, for measuring what the
/// app itself adds (a router, one resource, one signal).
#[cfg(all(feature = "hydrate", feature = "floor"))]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn floor() {
    use leptos::prelude::*;
    use leptos_router::{components::{Route, Router, Routes}, path};
    #[component]
    fn Home() -> impl IntoView {
        let n = RwSignal::new(0);
        let r = Resource::new(|| (), |_| async { String::from("x") });
        view! { <button on:click=move |_| n.update(|n| *n += 1)>{n}</button><Suspense>{move || r.get()}</Suspense> }
    }
    leptos::mount::hydrate_body(|| view! { <Router><Routes fallback=|| "404"><Route path=path!("/") view=Home/></Routes></Router> });
}
