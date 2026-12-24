# The desktop app

A Tauri 2 app that shows a una-rs server's own web app, with the sync core
running natively. It is a Cargo workspace of its own, so the server's builds
never compile it.

- `src-tauri/`: the app.
- `ui/`: its one page of its own, which asks for a server.
- `drive.mjs`, `serve-e2e.sh`: the automated run and the server it uses.
- `icons.py`: draws the icons.

```bash
cd desktop/src-tauri && cargo run -- --server http://localhost:8093
```

[docs/desktop.md](../docs/desktop.md) says how to set up that server and how
the app works.
