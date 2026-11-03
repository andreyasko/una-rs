# Studio

The admin app for una-rs: settings, modules, permissions, pages, menus, moderation and the audit log. It is web only and runs on its own origin, apart from NEO.

## Run it

From `neo/`, with una-rs running:

```bash
yarn install
```

```bash
UNA_RS_URL=http://127.0.0.1:8080 yarn workspace studio dev
```

Studio listens on port 3020. una-rs must trust its origin for unsafe requests: add it to `http.cors_origins` (for example `UNA_HTTP__CORS_ORIGINS='["http://localhost:3020"]'`).

The first administrator comes from the CLI. Register an account, then:

```bash
una admin grant-role you@example.com admin --verify-email
```

Sign in to Studio and turn on two-factor authentication under Security: una-rs refuses admin changes without it (the `admin` settings group's `require_two_factor`).

## How it works

- Every page is a client component calling una-rs through the generated client (`una-rs-client`). `next.config.ts` rewrites `/api/v1/*` to `UNA_RS_URL`, so una-rs's session and CSRF cookies are first-party; `lib/api.ts` sends the CSRF token on every change.
- `proxy.ts` sets a nonce-based Content Security Policy and refuses framing. Nothing else runs on the server.
- Admin changes go through `useConfirmed()` (`lib/confirm.tsx`). When una-rs answers `confirmation_required`, it asks for the password (and a code with two-factor on), calls `POST /me/confirm` and retries once. A confirmation lasts ten minutes.
- Settings and block parameters render from the JSON Schema una-rs serves (`components/schema-form.tsx`). Shapes the form doesn't know get a JSON editor, so new module settings need no Studio change.
- Errors arrive as problem documents. Field errors show next to their field by path (`blocks[0].params.limit`); Studio shows its own English text by `code` rather than server prose.

## Checks

```bash
yarn workspace studio typecheck
```
