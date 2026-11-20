# Solid 2 web spike

A throwaway spike for [docs/web-solid-evaluation.md](../../docs/web-solid-evaluation.md). Not part of the workspace or CI.

- `web/`: the Solid 2 app (TanStack Router 2 RC, Vite 8). `npm install && npx vite build`.
- `server/`: axum serving `web/dist`, rendering `/posts/{id}` with minijinja, forwarding `/api` to `una serve`.
  `cp ../../../Cargo.lock . && CARGO_TARGET_DIR=../../../target cargo build`, then run it from `server/`
  (`UNA_API`, default `http://127.0.0.1:8130`; `BIND`, default `127.0.0.1:8140`).
- `measure.mjs`: drives headless Chrome over CDP on port 9333. `POST=<feed post id> node measure.mjs timing`, `node measure.mjs offline`.

una-rs ran against its own database: `una migrate` and `una seed --people 50 --follows 10 --posts 4 --groups 3`
with `http.bind = 127.0.0.1:8130` and `public_url = http://localhost:8140`. Seeded people sign in as `seedN@example.test` / `password`.
