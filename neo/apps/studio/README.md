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

The first owner comes from the CLI. Register an account, then:

```bash
una admin grant-studio-role you@example.com owner --verify-email
```

Studio opens to accounts with a Studio role (`owner`, `operator` or one the site makes), each app to the parts of Studio its role holds; the member role `admin` opens none of it. An owner handles requests for an invitation in the Invitations app (its part is `studio.extensions`); member staff with `invites.manage` may handle them too, through the same routes. Sign in to Studio and turn on two-factor authentication under Security: una-rs refuses Studio without it (the `studio` settings group's `require_two_factor`, which only owners change).

## How it works

- The home page is a launcher, as in UNA Studio: a grid of apps in sections (Configuration, Structure, Oversight, Apps), with search and badges (open reports on Moderation, a warning on Security while an admin has no two-factor). Each app opens with a header that leads back to the launcher.
- Studio's own apps are listed in `lib/apps.ts`. Every optional module gets an app too, built from what the server says the module owns: its settings groups, permissions and block types (each carries a `module`). Known modules have a title, an icon and extras in `lib/apps.ts` (Posts and Discussions add Categories); any other module still gets an app with the generic icon. Core modules' settings are sections of the Settings app.
- App icons are SVGs in `icons/`, named by app. Their hover animations need the SVG inline, so `yarn workspace studio icons` turns them into `lib/icons.ts`; run it after adding or changing one. Most glyphs come from Lucide (license in `icons/LICENSE-lucide`).
- Every page is a client component calling una-rs through the generated client (`una-rs-client`). `next.config.ts` rewrites `/api/v1/*` to `UNA_RS_URL`, so una-rs's session and CSRF cookies are first-party; `lib/api.ts` sends the CSRF token on every change.
- `proxy.ts` sets a nonce-based Content Security Policy and refuses framing. Nothing else runs on the server.
- Admin changes go through `useConfirmed()` (`lib/confirm.tsx`). When una-rs answers `confirmation_required`, it asks for the password (and a code with two-factor on), calls `POST /me/confirm` and retries once. A confirmation lasts ten minutes.
- Settings and block parameters render from the JSON Schema una-rs serves (`components/schema-form.tsx`). Shapes the form doesn't know get a JSON editor, so new module settings need no Studio change.
- Languages (`app/(studio)/languages`) lists the site's languages and, for each, its messages a page at a time. A row changes in place when it's saved, so a long list doesn't load again. What is typed and not saved is kept by the page, by key, so it outlives a search, another tab or an import; rows whose unsaved text the list no longer shows stay in an "Unsaved" group, and leaving the page asks first (`lib/unsaved.ts`). The rules for rows and drafts are in `lib/key-rows.ts`. What Studio checks about tags and arguments before una-rs does is in `lib/messages.ts`, by una-rs's rules, with tests beside it. A message that follows a number is written with a plural, `{count, plural, one {…} other {…}}`: for an argument English counts by, the editor inserts one with the forms una-rs lists for the language (`plural_forms` of its row, the server's rules), and says which of those a plural lacks. The preview under a plural is how a browser words it for a number of each form, read by `una-rs-client`'s `message.ts`, the code NEO shows messages with, and by the browser's own plural rules; emails and pushes follow the server's rules, which differ from a browser's for a few languages.
- Errors arrive as problem documents. Field errors show next to their field by path (`blocks[0].params.limit`); Studio shows its own English text by `code` rather than server prose.

## Checks

```bash
yarn workspace studio typecheck
```
