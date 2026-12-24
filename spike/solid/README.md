# Solid 2 web spike

A throwaway spike for [docs/history/web-solid-evaluation.md](../../docs/history/web-solid-evaluation.md). Not part of the workspace or CI.

- `web/`: the Solid 2 app (TanStack Router 2 RC, Vite 8). `npm install && npx vite build`.
- `server/`: axum serving `web/dist`, rendering `/posts/{id}` with minijinja, forwarding `/api` to `una serve`.
  `cp ../../../Cargo.lock . && CARGO_TARGET_DIR=../../../target cargo build`, then run it from `server/`
  (`UNA_API`, default `http://127.0.0.1:8130`; `BIND`, default `127.0.0.1:8140`).
- `measure.mjs`: drives headless Chrome over CDP on port 9333. `POST=<feed post id> node measure.mjs timing`, `node measure.mjs offline`.
- `web-router/`: the same app on Solid Router 2.0.0. Its `/ui` route is the UI SDK check ([docs/web-ui-sdk.md](../../docs/web-ui-sdk.md)):
  `npm ci && npx vite build && npx vite preview --port 8150`, then `node a11y.mjs [--json out.json]` with Chrome started as
  `--headless=new --remote-debugging-port=9333 --disable-renderer-backgrounding --disable-background-timer-throttling --disable-backgrounding-occluded-windows`.
  It answers `/api/v1/search/profiles` from fixtures, so no una-rs is needed. `node sizes.mjs [--json sizes-results.json]`
  builds each variant of the size table (no `/ui` route, eager, lazy, one wrapper alone) and prints `gzip -9` bytes.

una-rs ran against its own database: `una migrate` and `una seed --people 50 --follows 10 --posts 4 --groups 3`
with `http.bind = 127.0.0.1:8130` and `public_url = http://localhost:8140`. Seeded people sign in as `seedN@example.test` / `password`.
