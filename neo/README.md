# NEO

NEO is the web and native client for [UNA CMS](https://unacms.com). One codebase in `packages/app` runs as a Next.js site (`apps/next`) and as an Expo app for iOS and Android (`apps/expo`). UNA describes the pages and their blocks through its API, and NEO renders them on every platform.

This is **una-rs NEO**, the copy of NEO that is the client for [una-rs](https://github.com/andreyasko/una-rs), the Rust rewrite of UNA's server. It was imported from UNA's `neo/` with its history and has been reshaped for una-rs's API since, so it is no longer the same code as NEO in UNA.

- **Contributing:** una-rs NEO is developed in the una-rs repository at `neo/`, the one place it is changed. Branch there and open a pull request against una-rs. Nothing from it goes to unacms/UNA or unacms/neo.
- **Building a client project:** fork the mirror of una-rs NEO, change only `packages/app/customization/`, and sync your fork from the mirror to take updates. See [Forks of una-rs NEO](#forks-of-una-rs-neo); the mirror doesn't exist yet.
- **NEO for PHP UNA** is a different repository: it is developed in [unacms/UNA](https://github.com/unacms/UNA) at `neo/`, and client projects on UNA fork [unacms/neo](https://github.com/unacms/neo).

[AGENTS.md](AGENTS.md) is the guide for people and coding agents: the rules for forks, every customization seam, the architecture and the code conventions. This README covers setup, forks and deployment.

## Repository layout

```
apps/next        Next.js web app
apps/expo        Expo app for iOS and Android
apps/studio      Studio, una-rs's admin app (Next.js)
packages/app     shared code (design system, components, UNA client, settings)
  customization/ the only folder a fork changes
  lib/una-rs/, components/una-rs/   the una-rs data layer and its block components
packages/una-rs-client   the una-rs API's generated types and fetch client
scripts/         typecheck, tests, customization merge, translation and standalone checks
patches/         patch-package patches, applied on install
```

Stack: Next.js 16 (webpack), React 19.2, Expo SDK 58 with React Native 0.88, TypeScript 6, Tailwind CSS 4 on web and Uniwind on native, Node 24 and Yarn 1 workspaces. `package.json` files hold the exact versions.

## Setup

Requirements:

- Node.js 24 and Yarn 1.22 (use Yarn, not npm).
- For iOS: macOS with Xcode. For Android: Android Studio with an emulator or a device. Use the Xcode and Android SDK versions that Expo SDK 58 supports.
- A UNA site. In UNA Studio → API, add an API key and the origins NEO uses (the web app URL, and `APP_ORIGIN` for the native app).

```bash
yarn            # from the NEO root (neo/ in the una-rs repository, or a fork's root)
```

`yarn.lock` is committed here (NEO in UNA leaves it out), and CI and the images install with `--frozen-lockfile`, so every install gets the versions CI tested. A change to a dependency range comes with the `yarn.lock` that `yarn` writes for it.

Create `.env.local` in the NEO root:

```env
UNA_URL=https://una.example.com
NEXT_PUBLIC_UNA_URL=https://una.example.com
UNA_API_KEY=key-from-una-studio
APP_URL=https://app.example.com
NEXT_PUBLIC_APP_URL=https://app.example.com
APP_ORIGIN=neo://app
```

| Variable | Used for |
|---|---|
| `UNA_URL`, `NEXT_PUBLIC_UNA_URL` | The UNA site. On web, `NEXT_PUBLIC_UNA_URL` wins. |
| `UNA_API_KEY` | UNA API key. Server only: the web proxy and page shell send it. Never ship it in the native app. |
| `APP_URL`, `NEXT_PUBLIC_APP_URL` | The NEO web app's own URL. |
| `APP_ORIGIN` | The `Origin` header the native app sends to UNA; UNA must allow it. |
| `UNA_PREVIEW_DOMAIN`, `NEXT_PUBLIC_UNA_PREVIEW_DOMAIN`, `UNA_PREVIEW_API_KEY` | Optional. Routes `pr-<n>.<domain>` to a preview UNA backend. |
| `GOOGLE_WEB_CLIENT_ID` | Optional. Google sign-in. Google sign-in doesn't work on `.localhost` URLs. |
| `GOOGLE_MAPS_API_KEY`, `NEXT_PUBLIC_GOOGLE_MAPS_API_KEY` | Optional. Maps. |
| `ONE_SIGNAL_API_KEY` | Optional. Push notifications. |
| `SOCKETS_HOST`, `SOCKETS_PORT`, `SOCKETS_KEY` | Optional. Real-time updates: the Soketi server and app key set in UNA Studio → Settings → Sockets (`SOCKETS_PORT` defaults to 443). Without a host and key, NEO doesn't connect. The key is public: the browser and the app send it. |
| `RNMAPBOX_MAPS_DOWNLOAD_TOKEN` | Optional. Downloads the Mapbox native SDK at build time. |
| `EAS_PROJECT_ID` | Optional. EAS builds and updates. |
| `REDIS_URL` | Multi-tenant mode only: the domain map. |
| `PORT`, `HOST`, `PROTO`, `HTTPS` | Self-hosted web server (`apps/next/pm2.config.js`). |
| `NEO_EDGE` | Optional. What sits in front of the web server, so the proxy passes UNA only the visitor address and location headers it set: `vercel` (the default on Vercel), `cloudflare`, `cloudfront`, `proxy` (the default: a reverse proxy or load balancer that appends to `X-Forwarded-For`, such as nginx with `$proxy_add_x_forwarded_for`, Caddy or Railway) or `none` (browsers reach `next start` directly). |
| `NEO_IMAGES_ALLOW_LOCAL_IP` | Local development only. `1` lets `next/image` load images from a UNA on your machine or network; see below. |
| `NEO_BACKEND`, `UNA_RS_URL` | Preview. `NEO_BACKEND=una-rs` takes pages and lists from a [una-rs](#una-rs-preview) server at `UNA_RS_URL` instead of UNA. |
| `NEXT_DIST_DIR` | Optional build folder for the web app (default `.next`), to run a second dev server from the same checkout. |

Next.js refuses to optimize an image whose host resolves to a private IP address (`127.0.0.1`, `::1`, `10.x`, `192.168.x`, ...). Against a local UNA (`UNA_URL=http://localhost:8088`), the dev server then logs "upstream image ... hostname resolved to private IP" and `/_next/image` answers 400 for every UNA image. Set `NEO_IMAGES_ALLOW_LOCAL_IP=1` in `.env.local` and restart the dev server; it turns on Next's `images.dangerouslyAllowLocalIP`.

Never set it on a deployed server. The check stops server-side request forgery (SSRF): `/_next/image` fetches any URL on the image allowlist, and the allowlist includes `localhost` on every port. With the flag on, anyone can make the server request its own internal services through the image optimizer.

The native app resizes images through the optimizer at `config.native_app_images_url`, a deployed NEO site by default. That site can't reach your local UNA, so the request fails and the app loads UNA's image URL directly. If you point `native_app_images_url` at your local web dev server, the same flag applies there.

### una-rs preview

[una-rs](https://github.com/andreyasko/una-rs) is the Rust rewrite of UNA's server. With `NEO_BACKEND=una-rs`, the web app renders its pages from una-rs's `/api/v1/layout/resolve`. NEO keeps its own chrome (header, tab bar, columns, the site menus from una-rs's `main` and `account` menus), and each block is drawn by the component for its kind from typed data (`packages/app/components/una-rs`), with lists paged by una-rs's cursors. The data layer is `packages/app/lib/una-rs`. The browser reaches una-rs through `/api/v1/*` on NEO's own origin; `proxy.js` forwards it with the viewer's cookies.

It covers pages, menus, feeds, lists of posts, discussions, groups, comments and notifications, post, discussion, profile and group pages, avatars, signing in and out, and the everyday actions: liking, saving, reposting, commenting and replying, posting to your timeline, following, joining groups and subscribing to discussions. Other forms, editing, uploads, messaging, realtime and the native app are next (see M11 in una-rs's `docs/rewrite-plan.md`). Other `api.php` calls return nothing in this mode.

To try it next to a NEO on UNA, give the una-rs server `UNA_HTTP__APP_URL` of this NEO so it accepts its requests, and run:

```bash
NEO_BACKEND=una-rs UNA_RS_URL=http://127.0.0.1:8092 APP_URL=http://localhost:3010 NEXT_PUBLIC_APP_URL=http://localhost:3010 NEXT_DIST_DIR=.next-una-rs yarn web2 -p 3010
```

Next rewrites `apps/next/next-env.d.ts`, `tsconfig.json` and `AGENTS.md` for the other build folder; don't commit those changes.

`packages/una-rs-client` holds the API's types, generated from its OpenAPI document (`yarn workspace una-rs-client generate`), including each block kind's data type (`BlockData`); its [README](packages/una-rs-client/README.md) covers regenerating and packing it.

The web build on Vercel goes through Turborepo, which hides variables that `turbo.json` `globalEnv` doesn't list. Add new variables there.

## Commands

Run every command from the NEO root. The scripts load `.env.local`; running `next` or `expo` directly doesn't.

| Command | What it does |
|---|---|
| `yarn web2` | Next.js dev server on port 3000 (`yarn web2 -p 3001` for another port). |
| `yarn web` | The same through [portless](https://github.com/vercel-labs/portless) at `neo.localhost` (needs the global `portless` CLI). |
| `yarn native` | Metro for the native app, with a cleared cache. |
| `yarn ios --device <udid or name>` | Builds the iOS app, installs it on a simulator and starts Metro. |
| `yarn ios:device <udid>` | The same on a physical iPhone. |
| `yarn android` | Builds and installs the Android app. Add `--no-bundler` when Metro already runs. |
| `yarn build` | Production build of the web app. |
| `yarn prod2`, `yarn prod`, `yarn prod:pm2` | Serve the production web build: plain, through portless, or with PM2. |
| `yarn analyze` | Web bundle analysis. |
| `yarn typecheck` | TypeScript check of web and native (`yarn typecheck web` for one platform). |
| `node scripts/test.js` | Every `node:test` file (`node scripts/test.js packages/app/lib` for those under a path). |
| `node scripts/check-translations.js` | Keys the code uses that `ru.json` lacks (name other languages to check those). |
| `yarn lint` | ESLint, including the React Compiler rules. |
| `yarn clean` | Deletes every `node_modules`. |

`apps/expo/ios` and `apps/expo/android` are generated (`expo prebuild`) and not committed. The first `yarn ios` or `yarn android` creates them. After you change `apps/expo/app.config.js`, a config plugin, fonts or a native dependency, run the build again so prebuild picks up the change. The debug app loads its JavaScript from Metro on port 8081.

## Forks of una-rs NEO

A client project on una-rs is a fork of a mirror of `neo/`, so it builds and deploys NEO with its own branding, settings and components without carrying the rest of una-rs.

- **The mirror:** `<mirror repository, not decided yet>`. It is a one-way copy, pushed from una-rs with `git subtree split --prefix=neo` and nothing else: never commit, merge or open pull requests there, because one commit on the mirror stops the next push. It carries the history of `neo/` in una-rs (UNA's NEO history before the import, then una-rs's own), Studio included, so it is as private as una-rs. Until it exists there is nothing to fork. `node scripts/check-standalone.mjs`, run from `neo/` in una-rs, shows that what would be pushed works as a repository root: it splits HEAD into a throwaway local branch, exports it to a temporary directory, and checks there that nothing reaches una-rs outside `neo/` and that the install, typecheck, tests and client checks behave as they do in una-rs. It pushes nothing and deletes the branch afterwards.
- **What a fork changes:** only `packages/app/customization/`, plus files the mirror doesn't have (`apps/expo/eas.json`, `.github/workflows/*`, `apps/next/public/.well-known/*`). The rules and every seam are in [AGENTS.md](AGENTS.md#forks-and-the-customization-layer). Everything else, `packages/una-rs-client` and `apps/studio` included, is una-rs's: a change there is made in una-rs and reaches the fork with the next sync.
- **The API client:** the fork uses `packages/una-rs-client` from its own workspace, as una-rs does, so it builds with no registry or token. The package isn't published yet; when it is, it serves consumers outside NEO, not forks.
- **Which API it matches:** the client was generated from una-rs's `openapi.json` at the commit the mirror holds, and its `version` is that document's. A fork doesn't regenerate it (that would change a file outside `customization/`), but can check it against the server it deploys with: `UNA_RS_OPENAPI=https://<server>/api/v1/openapi.json yarn workspace una-rs-client check-generated` passes when the server serves the same document. Without `UNA_RS_OPENAPI` the client's scripts look for una-rs's `openapi.json` above `neo/`, which a fork doesn't have, and stop with a message saying so.
- **Taking updates:** sync from the mirror's `main` (GitHub "Sync fork", or `gh repo sync <owner>/<fork> --branch main`), then check whether a seam you override was renamed or removed: `git diff --name-status --diff-filter=DR <old> <new> -- packages/app/customization packages/app/default`. Run `yarn`, `yarn typecheck` and `node scripts/test.js` after each sync.
- **Forks of unacms/neo** can't sync from the mirror: its commits are not unacms/neo's. Moving one means forking the mirror once and copying its `packages/app/customization/` (and its own files above) into the new fork, then checking each override against the seams in AGENTS.md, since una-rs NEO's core differs from UNA's.
- **Changes from NEO in UNA** reach una-rs NEO as patches limited to `neo/`, applied in una-rs and reviewed like any change there, and from there reach the mirror and its forks. `git subtree pull` from UNA no longer works: the two copies have diverged too far.

## Deployment

### Web on Vercel

Create a Vercel project from your repository with Root Directory `apps/next`, and set the environment variables above in the project settings.

### Web on your own server

```bash
yarn build
yarn prod2          # or: yarn prod:pm2
```

`yarn prod:pm2` starts the `neoapp` PM2 process from `apps/next/pm2.config.js`: 2 instances with a 250 MB memory limit, or 4 instances with 1 GB in the production profile. The `Dockerfile` builds an image the same way. `deploy/railway.Dockerfile` builds NEO web (`--build-arg NEO_APP=web`, the default) or Studio (`NEO_APP=studio`) against una-rs, as Railway deploys them. Both build from the NEO root and copy all of it; `.dockerignore` keeps `node_modules`, builds and `.env*.local` out of the image.

### Native apps

Build store and test builds with [EAS Build](https://docs.expo.dev/build/introduction/). The repository has no `eas.json`; a fork adds `apps/expo/eas.json` with its own profiles, and sets the environment variables in EAS, because `.env.local` isn't uploaded. `.easignore` makes EAS upload your local `yarn.lock`, so the cloud build installs the versions you tested.

```bash
cd apps/expo
eas build --profile production --platform ios
eas build --profile production --platform android
```

## Troubleshooting

| Problem | Try |
|---|---|
| Module not found after pulling | `yarn`, then restart Metro (`yarn native`) or the dev server. |
| Native app shows an old screen or a red box about a native module | The native code changed: rebuild with `yarn ios` / `yarn android`. |
| Stale web build | Delete `apps/next/.next` and restart. |
| Type errors | `yarn typecheck`. The Next build ignores type errors, so this is the only check. |

## License

See [LICENSE](LICENSE).
