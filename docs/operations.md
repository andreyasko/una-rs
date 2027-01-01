# Operating a server

## The image

The root `Dockerfile` builds the one server image: `una` on Debian slim with `ffmpeg` and `ffprobe` beside it, for `linux/amd64`. CI builds it on `main` (and on a pull request labelled `full-ci`), starts it against a database and pushes nothing. A release's tag publishes it as `ghcr.io/<owner>/una-rs:<version>`, with provenance ([api-versioning.md](api-versioning.md#making-a-release)); no release has been published that way yet, 0.6.0 and earlier included.

```bash
docker build \
  --build-arg UNA_BUILD_COMMIT=$(git rev-parse HEAD) \
  --build-arg UNA_BUILD_VERSION=<version> \
  -t una .
```

- **The commit is an argument** because `.git` isn't in the build context. With it, `/api/v1/system/info` answers `commit` and the image carries `org.opencontainers.image.revision`; without it both are empty. `UNA_BUILD_VERSION` (the workspace version in `Cargo.toml`) and `UNA_BUILD_SOURCE` only fill the `version` and `source` labels.
- **One image, three commands.** The command is `serve` unless you give another: run `migrate` once per release before the new servers start, `serve` for the API and `worker` for jobs, events and cron. `serve --with-worker --migrate` does all three in one process, for a site on one machine.
- **Configuration is the environment**: `UNA_DATABASE__URL`, `UNA_SECRET_KEY` and the rest of `una.production.example.toml` as `UNA_<SECTION>__<KEY>`, or a file mounted and named by `UNA_CONFIG`. The image sets `UNA_ENVIRONMENT=production`, `UNA_HTTP__BIND=0.0.0.0:8080` and keeps the admin listener on loopback.
- **It doesn't run as root.** The user is `una`, uid and gid 65532, and the working directory is `/var/lib/una`. With `media.backend = "local"` files land in `/var/lib/una/data/media`: mount a volume at `/var/lib/una/data`. A named volume takes the directory's owner from the image; a host directory must be writable by 65532.
- **Coming from the 0.5 image, move the volume** ([upgrade.md](upgrade.md#from-05-the-images-volume)), or set `UNA_MEDIA__LOCAL_PATH` to an absolute path inside wherever it is mounted.
- **Probes.** `serve` answers `GET /healthz` (liveness) and `GET /readyz` (readiness: the database answers and the process can make ids) on port 8080. A `worker` has no such port: its only probe is `GET /healthz` on the admin listener, which the image binds to loopback, so set `UNA_HTTP__ADMIN_BIND` to an address the orchestrator reaches (and nobody else: `/metrics` is there too). The image has no `HEALTHCHECK` and no `curl` or `wget` to write one with; probe from outside the container.
- **Video needs the worker to have ffmpeg**, which this image does. A worker without it logs a warning and serves the uploaded file as it came.
- **The web app is built in.** A first stage builds `web/` with Node, a second puts the sync core's worker into that build (`scripts/build-sync-core.sh`, with the wasm target, `wasm-bindgen-cli`, binaryen and clang; docs/web-offline.md, "The build"), and the server is compiled with `--features embed-web`, so the image serves the app and its worker with no files beside it and no Node at run time ([The web app](#the-web-app)).
- **Railway builds `deploy/railway/una.Dockerfile` instead.** It differs in running as root, because Railway mounts volumes as root, and in its command, `serve --with-worker --migrate`.

## The web app

una-rs serves its web app on its own origin, beside the API: `web/` at the repository root, a Solid 2 app (with a router of its own, `web/src/app/router.tsx`) built by Vite into static files. Nothing of it runs on the server but those files. NEO web and the Next Studio are separate clients and are unaffected.

### Where the build comes from

- **Built into the binary.** `cargo build -p una --features embed-web` embeds `web/dist` (`include_dir!`), which must exist: `npm ci && npm run build` in `web/` first. Both Dockerfiles do this in a Node stage, so the release image and Railway's serve the app. A change to `web/dist` rebuilds the binary.
- **From a directory.** `[web] dir` (`UNA_WEB__DIR`) names a build to serve instead, read once when the server starts; it wins over the embedded one. This is how a site ships a build of its own. A directory without `index.html`, or with an `una-web.json` the server can't read, stops the server from starting. Only `una serve` reads it: a `worker` and the commands never answer pages, so they start without the directory and hold none of it in memory, and the build needs mounting only where the server runs.
- **Neither.** A binary built without the feature and given no `dir`, which is what `cargo build`, `cargo test` and the tests use, mounts nothing: every path outside the API answers a problem `404`, as it did before there was an app. `[web] enabled = false` does the same in a binary that has one.

The server logs `serving the web app` with the build's source and tag when it starts.

### What answers what

Requests the API's routes don't take go to the app, inside the API's middleware stack (request ids, tracing, security headers, compression, the caps on requests in flight). The paths `/api`, `/docs`, `/healthz` and `/readyz`, and everything under them, are the server's: an unknown one is a problem `404`, never the app. So is every method but GET and HEAD.

| Path | Answer | `Cache-Control` |
|---|---|---|
| `/assets/…` | A content-hashed file of the build, typed by its extension. A name the build doesn't have is a problem `404`, never the shell. | `public, max-age=31536000, immutable` |
| The path of any other file of the build, at any depth: what Vite copies from `web/public/` (`/sw.js`, `/icons/192.png`, `/.well-known/assetlinks.json`) | That file, with an `ETag` of its bytes; `304` when the client has it. Never `index.html` or `una-web.json` by name, nor a file under a directory or name starting with `.` other than `.well-known`. | `no-cache` |
| `/sw.js`, in a build with the sync core (`scripts/build-sync-core.sh`) | The service worker a member's page registers, at one path in every build, under the pages' own policy ([web-offline.md](web-offline.md), "The service worker"): `no-cache`, so a deploy's new worker is seen at the next page's check. | `no-cache` |
| `/app-shell` | The bare shell, the same bytes whoever asks, a session's cookie or none (no `una-first`), with the gate's list and an `ETag`, `304` on a match, and `X-Robots-Tag: noindex`: what the service worker keeps to open a member's pages with no network. Counted as `shell`. | `no-cache` |
| A path that names a file the build doesn't have: under `/.well-known/`, or at the top with a file's extension (`/favicon.ico`, `/manifest.webmanifest`) | A problem `404`, not the shell, so a browser asking for an icon gets no HTML. Deeper paths with a dot (`/tags/node.js`) are pages. | `no-store` |
| `/robots.txt`, `/sitemap.xml`, `/sitemaps/…` | `robots.txt` from the `web` settings, and the sitemaps of what guests may see ([web-public.md](web-public.md)). Only the exact path: with a query string, or a sitemap's start spelled with a leading zero, a `404` (`no-store`). A node keeps at most 64 MB of sitemaps for an hour and makes two at once: one it no longer keeps is made again when asked for, after waiting its turn, so a big site's sitemaps can take a while when many are read at once, and are never refused for it. | `public, max-age=3600, s-maxage=3600` |
| One of UNA's addresses (`/page.php?i=view-post&id=12`, `/page/…`, `/view-persons-profile/<handle>`, `/posts-home`) | `301` to the page that took its place, found through `import_ids`; one una-rs can't place gets what any other path gets, which is the `404` below. | `public, max-age=86400` |
| A path the site's layout has a page for that guests may see, with no query string but a link's tracking | The page rendered for guests: the shell with the page's title and meta, its blocks as HTML and its data, the same bytes for everyone (nothing reads the cookie), with an `ETag` of the build and the page's data, `304` on a match, and `Cache-Tag: content:<id>,…,profile:<id>,…` ([web-public.md](web-public.md)). | `public, max-age=0, s-maxage=60, stale-while-revalidate=600` |
| A page outside `[web] member_routes`, from a browser with a session, when `[web] neo_url` is set | `302` to `neo_url` with the same path and query: the web app doesn't answer that page for members yet, and the other client does ([web-member.md](web-member.md), "The gate"). Guests, and the app's own pages (sign-in, Studio), never. | `private, no-store` |
| An address with no page for whoever asks: the site's layout has none there, or the item, profile or group it is about isn't one they may see | `404` with the shell, so the app draws its frame and "Page not found", and `X-Robots-Tag: noindex`; no `ETag`, so never a `304`. One that never was, one deleted and one that isn't theirs to see answer alike. A page of the app's own is never one, though the layout has none there ([web-public.md](web-public.md), "Addresses with no page"). Counted as `not_found`. | `no-store` (with a session, `private, no-store`) |
| Any other path, from a browser with a session | The shell carrying `GET /me` and the page as they see it (`una-first`), no `ETag`. | `private, no-store` |
| Any other path | The shell, `index.html`, the same bytes for every path and viewer, with an `ETag` of the whole build and of the configuration it carries; `304` on a matching `If-None-Match`. A deploy that changes any file changes the tag. | `no-cache` |

A request to one of `http.redirect_hosts`, the site's other names (`www.example.com`), gets none of these: it is redirected to the same path and query of `http.app_url` (`public_url` when that is unset), with `301`, or `308` for a write, and `Cache-Control: public, max-age=86400`. The proxy has to pass the `Host` header on, and has to hold a certificate for that name too. `/healthz` and `/readyz` are answered under any name, and a name that isn't listed is served as it comes. A `/.well-known/` file is redirected like the rest, and a phone that checks a site's app links follows no redirect: leave a name out of the list if apps claim it.

Every HTML answer carries `[web] member_routes` and `neo_url` (`<script type="application/json" id="una-web">`), which is how the app knows which pages are its own for members. The search page (`/search`, with any query) carries `X-Robots-Tag: noindex` besides: a site's search results aren't pages for search engines to keep ([web-member-search.md](web-member-search.md)). With a CDN in front, the redirect is one more reason to bypass its cache for requests with the session cookie.

A missing asset's `404` is `no-store` too: during a rolling deploy a client can get the new shell from one replica and ask an old one for a chunk it doesn't have yet, and a CDN that kept that `404` for the hashed name would keep answering it.

Files are answered from memory, by the path percent-decoded once (so `/assets/my%20photo-Ab12.png` is the file `assets/my photo-Ab12.png`) and matched exactly: `/assets//x.js` isn't `/assets/x.js`. No path a client sends is joined to a directory, so `..` and its encodings name no file and answer `404`. Directories are never listed. Compression is the stack's: answers of anything but raster images say `Vary: Accept-Encoding`, `304`s and HEADs too. The API's per-viewer `ETag` and `Vary: authorization, cookie` are never added to an answer that is already `public`, so a CDN keeps one copy of each asset for everyone.

### Its Content Security Policy

Every answer of the app carries:

```text
default-src 'self'; script-src 'self' <hashes>; style-src 'self';
img-src 'self' data: blob: https:; media-src 'self' blob: https:;
connect-src 'self' <ws(s) origin of http.public_url>; object-src 'none';
base-uri 'self'; form-action 'self'; frame-ancestors 'none'
```

Scripts are the build's own files, so there is no nonce and the shell stays cacheable. An inline script, if the app ever needs one, is allowed by its hash: the build writes `script_hashes` (`sha256-<base64>`) into `una-web.json` and the server adds them. There is one today, the theme bootstrap in `index.html`, which sets `data-theme` before the first paint. The app's UI library (UI SDK) adds its CSS as constructed style sheets, which `style-src 'self'` allows, because `index.html` carries `<meta property="csp-nonce">` with no nonce; without that tag it writes `<style>` elements the policy blocks. Data a page carries for the app (later stages) goes in `<script type="application/json">` written by `una_web::json_script`, which escapes every `<` so the data can't close its element. User media is allowed from any `https:` host, for S3 and CDNs; `connect-src` names the realtime socket's origin from `http.public_url`, so set that to the address browsers use.

### A CDN in front ([web.cdn])

Pages rendered for guests may be kept by a CDN for a minute and answered stale for ten more while it asks again (`s-maxage=60, stale-while-revalidate=600`); everything else the app answers is `no-cache`, `no-store`, `private` or immutable, and the API's answers aren't public. Configure the CDN to cache what the origin says (Cloudflare: a Cache Rule "eligible for cache" that respects the origin's `Cache-Control`, for paths outside `/api`), to vary on `Accept-Encoding` only, and never to cache a response with `Set-Cookie` (no public page sets one).

Two rules the CDN must keep, or members' pages reach strangers:

- **Bypass the cache when the request carries the `una_session` cookie** (Cloudflare: a Cache Rule "Bypass cache" when the cookie contains `una_session`, above the rule that caches). A signed-in browser's shell carries `GET /me` (their email, their profiles) and their page, marked `private, no-store`; on `/` and the app's own pages a member gets that shell where a guest gets the public page.
- **Never override the origin's TTLs** ("Edge TTL: ignore cache-control", "Cache everything" with a fixed TTL, Page Rules that cache HTML). Those would keep a `private` shell and answer it to everyone who asks that path.

The embedded `/me` leaves out the CSRF token (the app reads it from the `una_csrf` cookie), so a shell kept by mistake carries no token to write with; it still names who it was for.

Each page carries `Cache-Tag` with `content:<id>` for every item it shows, `profile:<id>` for every profile (at most 63 of these), and `site`, which every page carries. When what a page shows changes, triggers queue its tags (`web_purge_queue`) in the same transaction: an item's document, its audience, state or moderation; a comment written, edited, hidden or deleted (its item's tag); a profile's name, pictures, words or privacy, and its fields' values and who may see them; a group's privacy. A change to what every page may show queues `site`: the layout's pages, their roles and blocks, the roles' permissions, field definitions, the branding's images, the site's words (`i18n_messages`) and its settings. `web.drain_purges` runs every 10 seconds and turns them into `web.pages_changed` events of up to 100 tags (one Cloudflare call each), and the `web.purge` subscriber asks the CDN to purge each event's tags once (`web_purges_sent`, pruned daily by `web.prune_purges`). Past 1,000 tags waiting (an import, a moderation sweep), or when `site` waits, one event purges `site` instead, so a bulk change costs one call, not hundreds against the zone's rate limit. A call answered `429` waits its `Retry-After` (at most a minute) and tries once more; a purge that keeps failing is retried as any job is, and leaves the page to expire.

Until a purge lands a page can be stale: up to `s-maxage` (60 s) when the purge fails, plus, under `stale-while-revalidate`, one more answer from the stale copy to the first visitor after a quiet spell (up to 10 minutes after it went stale) while the CDN asks again. Purges close that window for everything the triggers above cover; nothing else a page shows is left unpurged but a new item in a list (`/posts` gains a post), counts and reactions, which wait out the minute.

```toml
[web.cdn]
provider = "cloudflare"
zone_id = "<the zone's id>"
api_token = "<a token with the zone's Cache Purge permission>"   # UNA_WEB__CDN__API_TOKEN
```

Off by default. Each run of `web.drain_purges` records whether a CDN is configured (`web_cdn`); while there is none the triggers return before reading a row and nothing is queued, so a site without a CDN pays nothing for them, and a page's `ETag` still saves the bytes. The process that runs the cron decides, so give every process the same `[web.cdn]`; changes in the 10 seconds after a CDN is first configured aren't queued. `api_url` must be `https`, and `Debug` output of the configuration leaves the token out. A deploy needs no purge by hand: a kept page names its build's hashed chunks, which the next build doesn't have, so each `una serve` records its build's tag (`web_cdn.build`) when it starts and queues `site` when the tag is new, and one stopping while another build is recorded (the old build in a rolling deploy) queues it again; the next drain purges every page. A restart of the same build purges nothing. A process that serves pages needs `[web.cdn]` for this, as the cron's does.

### Its budget

`npm run budget` in `web/` fails when the JavaScript a first visit loads (the entry chunk and what it imports statically, from Vite's manifest) passes 50 KB as the server sends it: each file at the larger of gzip at level 6 and brotli at quality 4, the stack's compression. It fails too when the takeover of a page una-rs rendered, which waits for that and for the resolved page's and the message format's chunks with what they import, passes 100 KB. `web/scripts/budget.mjs` holds these limits and those of the first view, the sync worker and the service worker. It prints the CSS the first load waits for beside it, uncounted. `npm run check-build` fails when an inline script of `dist/index.html` has no hash in `una-web.json`, which the browser would block, when a Studio module (`src/studio/`) or any of UI SDK is in the first load, and when a file outside `src/ui/` imports UI SDK. The `web-app` job in `.github/workflows/ci.yml` and both images run both after the build. That job also runs `npm test` (the checks over fixtures, and the message renderer over the server's cases), and the web end-to-end jobs run the browser check, `scripts/e2e-server.sh` ([web-frame.md](web-frame.md)).

## Metrics

Every `una serve` and `una worker` process exports Prometheus metrics at `/metrics` on the admin listener (`http.admin_bind`, `127.0.0.1:9464` by default). The listener asks for no sign-in, so bind it to an address only the monitoring network reaches. One-off commands (`una migrate`, `una import`, `una seed`) export nothing.

The names and labels below are what dashboards and alerts are built on. A release that renames or removes one says so in its notes.

| Metric | Type | Labels | What it says |
|---|---|---|---|
| `una_http_requests_total` | counter | `method`, `route`, `status` | Requests answered, by method, route template (`unmatched` when no route fits) and status code. |
| `una_http_request_duration_seconds` | histogram | `method`, `route`, `status` | Time taken to answer a request, in seconds. |
| `una_http_in_flight` | gauge | - | Requests this process is answering now, up to `http.max_in_flight`. `/healthz` and `/readyz` aren't counted, nor is a request once its answer has started: an open WebSocket or a download in progress. |
| `una_http_shed_total` | counter | `reason` | Requests refused before a handler ran, by `reason`: `process` when `http.max_in_flight` others were being answered (`503 overloaded`), `client` when their address alone held `http.max_in_flight_per_client` places (`429 rate_limited`), and connections closed unanswered, `connection`, when the process held `http.max_connections` others. |
| `una_web_answers_total` | counter | `answer` | Answers of the web app (`[web]`), by `answer`: `shell` (the app's page, for any path outside the API a guest gets no page for, a signed-in browser's with its first answers), `page` (a page rendered for guests, docs/web-public.md), `not_modified` (a `304` for a page, the shell or a file), `asset` (a hashed file under `/assets/`), `file` (another file of the build at its own path, such as `/sw.js`), `redirect` (a `301` from one of UNA's addresses), `seo` (`/robots.txt`, the sitemaps and the pictures of link previews, `/og/<id>`) and `not_found` (an address with no page, an asset the build doesn't have, or a path that names a missing file such as `/favicon.ico`). |
| `una_db_pool_connections` | gauge | `pool`, `state` | Open connections of this process's pools: `pool` is `rw` (the primary), `ro` (the replica, when one is configured) or `direct` (past the pooler), `state` is `idle` or `in_use`. |
| `una_db_pool_max_connections` | gauge | `pool` | The most connections the pool opens. Requests wait for a connection once `in_use` reaches it. |
| `una_jobs_total` | counter | `kind`, `outcome` | Job runs by job kind and outcome: `ok`, `retry` (failed and queued again), `dead` (failed for the last time) or `lost` (the run lost its lease and was stopped, or ended without it; the job runs again unless that was its last attempt). |
| `una_job_duration_seconds` | histogram | `kind` | Time one run of a job took, in seconds. |
| `una_job_wait_seconds` | histogram | `kind` | Time between a job becoming due and a worker starting it, in seconds, by job kind. A retry counts from the end of its backoff; a job taken back from a worker that stopped counts from when it was first due. |
| `una_jobs` | gauge | `status` | Jobs in the queue: `queued` (due now), `scheduled` (due later, among them retries waiting out their backoff), `running` and `dead`. Each count stops at 100000. |
| `una_jobs_oldest_due_seconds` | gauge | - | How long the job that has been due longest has waited for a worker, in seconds; 0 when nothing is due. |
| `una_outbox_pending` | gauge | - | Events written and not yet handed to their subscribers as jobs. The count stops at 100000. |
| `una_outbox_oldest_pending_seconds` | gauge | - | Age of the oldest such event, in seconds; 0 when none waits. |
| `una_node_id` | gauge | - | The node id this process stamps into the ids it makes; -1 while it holds none and can make no id. |
| `una_node_reserved_seconds` | gauge | - | How far past this process's clock its ids are reserved, in seconds: a little under 30 normally. At 0 or below it can make no id until its reservation is renewed. |
| `una_cache_lookups_total` | counter | `cache`, `outcome` | Entries asked of an in-memory cache, by cache and outcome: `hit` or `miss`. A cache that is turned off counts nothing. |
| `una_cache_entries` | gauge | `cache` | Entries the cache holds in this process. |
| `una_cache_evictions_total` | counter | `cache` | Entries dropped because the cache was full; a full cache starts over. Entries forgotten because their row changed aren't counted. |
| `una_timeline_fan_out_lag_seconds` | histogram | - | Time from an activity being recorded to its last home inbox row being committed, in seconds. Recorded once for each run of the fan-out job, so a run that is retried or delivered twice counts again. |
| `una_timeline_inbox_rows_total` | counter | `reason` | Home inbox rows fan-out wrote, by why the recipient gets the activity: `self` (its author), `followed`, `picked` (a friend its author showed it to) or `context` (a member of its group). A row is counted once however often the job runs. |
| `una_realtime_connections` | gauge | - | WebSocket connections open on this process. |
| `una_realtime_refused_total` | counter | `reason` | WebSocket connections this process turned away: `node` when it held `realtime.max_connections` (the handshake answered `503 overloaded`), `profile` when the profile had `realtime.max_connections_per_profile` (closed with 1013). |
| `una_realtime_outbox_rows` | gauge | - | Realtime messages waiting in the database to be relayed over Valkey; 0 without Valkey. The count stops at 100000. |
| `una_realtime_relayed_rows_total` | counter | - | Rows this process took from that table and published. |
| `una_realtime_published_total` | counter | - | Messages this process published over Valkey. |
| `una_realtime_received_total` | counter | - | Messages this process received over Valkey. |
| `una_mail_sent_total` | counter | `class`, `outcome` | Emails handed to the transport, by `class` (`system`, `notification` or `news`) and `outcome`: `sent`, or `failed` when the transport refused it (the job tries again). |
| `una_export_builds_total` | counter | `outcome` | Members' data exports finished (`POST /me/export`), by `outcome`: `ready`, or `failed` when its third run failed or it hadn't finished in a day (the member may ask again at once). |
| `una_export_build_duration_seconds` | histogram | - | Time a data export's build took to put the archive together and store it, in seconds, for the run that finished it (a build that stopped and carried on counts its last run). |
| `una_identity_external_requests_total` | counter | `kind`, `step`, `outcome` | Calls to sign-in providers, by the provider's `kind` (`google`, `apple`, `microsoft` or `oidc`, never its id), `step` (`metadata` for its discovery document, `keys` for its JWKS, `token` for exchanging a sign-in's code, `userinfo` for the person's claims) and `outcome`: `ok`, or why it failed: `refused` (an address that isn't public, or not https), `network`, `timeout`, `status` (an answer other than 2xx), `too_large`, `malformed`, `wrong_issuer` (a discovery document naming another issuer), `code_refused` (the token endpoint refused a sign-in's code, or answered no id token) or `unsupported` (a kind whose sign-in this server doesn't do yet: Apple). |
| `una_push_sent_total` | counter | `provider`, `outcome` | Pushes handed to a provider, by `provider` (`apns`, `fcm`, `onesignal` or `webpush`) and `outcome`: `delivered`; `invalid_token` when the provider no longer knows the device (its row is removed); `retry` when it asked to be tried later (a later job does); `failed` when it refused the device's token, counted against the device, which is removed after three in a row; `error` when the provider couldn't be reached, refused our credentials or configuration, or failed itself (the job tries again, and the device isn't blamed); `capped` when the device had had `push.per_minute` already and the push was dropped; `quiet` when its kind keeps quiet for a while after a push of the same notification and this one fell inside that time (`messages.push_quiet_seconds`), counted for each device it would have gone to; `dropped` when a push couldn't be made to fit what the service takes (it's logged, and not tried again). |
| `una_notify_email_waiting` | gauge | - | Notifications waiting out the hold (`notify.email_hold_seconds`), or their kind's quiet time after an email (`messages.email_quiet_seconds`), before they go out by email, each once however many jobs its recipient has queued, up to 100,000. |

### Reading them

- **Counters and histograms are per process.** Add them up across processes: `sum(rate(una_http_requests_total[5m]))`. A histogram's buckets run from 1 ms to 30 s; those of the two waits, `una_job_wait_seconds` and `una_timeline_fan_out_lag_seconds`, from 5 ms to an hour.
- **Pool, cache and connection gauges are per process too.** Each process has its own pools, caches and sockets; add them up or look at the worst one.
- **Queue gauges describe the database, and every process reports the same numbers.** Take `max`, not `sum`, of `una_jobs`, `una_jobs_oldest_due_seconds`, `una_outbox_pending`, `una_outbox_oldest_pending_seconds` and `una_realtime_outbox_rows`.
- **Gauges are read every 15 seconds**, except `una_http_in_flight`, which is exact at every scrape. Two scrapes inside that interval see the same value. If the database doesn't answer, the queue gauges keep their last values and the process logs a warning.
- **Counts stop at 100000.** A queue gauge at 100000 means "at least that many". The ages keep growing, so alert on the ages.
- **Ages use the database's clock** for both ends, so a process whose clock is off reports the same age as the others.
- **`route` is the route's template**, such as `/api/v1/posts/{id}`, never the path someone asked for. No label carries an id.

### What to watch

- `una_jobs_oldest_due_seconds` rising means the workers aren't keeping up, or none is running. Jobs are normally claimed within a second of being due.
- `una_job_wait_seconds` says the same per job kind and after the fact: which kinds waited, and for how long, once they ran.
- `una_timeline_fan_out_lag_seconds` is how far home feeds run behind posting: the event's wait in the outbox, the fan-out job's wait in the queue and the writing of the inbox rows together. An activity sent to nobody but its author still counts, so the low buckets are mostly those; look at the high quantiles. `rate(una_timeline_inbox_rows_total[5m])` is the inbox write rate that goes with it.
- `una_outbox_oldest_pending_seconds` rising means events aren't becoming jobs: feeds, notifications and search fall behind writes by that much. Only worker processes dispatch events.
- `una_jobs{status="dead"}` above zero means a job failed every attempt. The rows stay in `jobs` with their `last_error`. If its kind is `kernel.workflow_run`, a workflow has failed with it (Studio, Jobs, Workflows).
- `una_jobs_total{outcome="lost"}` growing means workers don't keep their jobs. A worker renews the lease on each job it runs (`worker.lease_secs`, 300 seconds) from a third of its length on, over the pool everything else uses. It stops a run whose job another run has taken, and one whose lease ended before it could be renewed. Look at that process's connections (`una_db_pool_connections`), at whether it reached the database, at whether its host was suspended, and, for one kind of job alone, at whether its handler keeps a thread busy that long without an `await`; the log has `failed to renew job lease` for each try that failed. The job has used an attempt: it runs again, by whichever worker takes it, or is dead if that was its last.
- `una_db_pool_connections{pool="rw",state="in_use"}` staying at `una_db_pool_max_connections` means requests wait for a connection, up to `database.acquire_timeout_ms`, and those that get none answer `503 overloaded`.
- `rate(una_http_shed_total{reason="process"}[5m])` above zero means the process is refusing requests: `una_http_in_flight` has reached `http.max_in_flight`. With `reason="client"` it is one address being held to its share while the others are answered. With `reason="connection"` the process holds `http.max_connections` and closes new ones unanswered. See [Overload](#overload).
- `una_cache_evictions_total` rising steadily means a cache is too small for the site: it empties itself each time it fills.
- `una_realtime_outbox_rows` staying above zero means no process relays to Valkey; clients still catch up on their next round.
- `una_node_reserved_seconds` falling below 20 means the process can't renew its node id's reservation. Either it can't reach the database at `database.direct_url` (after a failover, check that the address followed the primary as `database.url` did), or the database isn't answering, or `database.url` doesn't show what `direct_url` acknowledged (the two reach different servers, or the pooler isn't letting the one connection kept for this check through). The log says which: `can't renew the node id reservation` with the host it tried, or `database.url doesn't show the node id reservation`. `una_node_id` at -1 means it holds no node id and answers writes with `503 ids_unavailable`. `/readyz` answers 503 for as long as the process could make no id: without a node id, and with one whose reservation has run out. See [Node ids](#node-ids).

### Overload

A process answers at most `http.max_in_flight` requests at once (512 unless set; 0 for no limit). One more is refused at once with `503`, code `overloaded` and `Retry-After: 1`, and counted in `una_http_shed_total`; it isn't queued, so the requests already in flight aren't slowed further and the client knows within milliseconds to come back or go to another process.

- `/healthz` and `/readyz` take no place among the requests and are never refused for them, and `/readyz` asks the database over a connection requests never take, so it doesn't wait behind them. A busy process stays in rotation and isn't restarted for being busy. A database that doesn't answer `/readyz` within 2 seconds still makes the process unready.
- **One client address holds at most `http.max_in_flight_per_client` places** (64 unless set; 0 for no limit). One more request from it is refused with `429`, code `rate_limited` and `Retry-After: 1`, while everyone else is still answered. A place is taken before a handler runs, so before a route's own rate limit and while a request body is still arriving; without the share, one client opening requests it never finishes would have every other refused. An IPv6 /64 counts as one client.
- **The share is by address, so the address has to be the client's.** Behind a proxy set `http.trusted_proxy_hops`, or every visitor arrives from the proxy's address and they share 64 places between them. Many addresses together can still fill the process: limit connections per address at the proxy too, and have it time out a request whose body doesn't arrive.
- **A connection that asks nothing isn't kept.** A place is taken once a request's headers are in; a connection that has yet to send them is held to limits of its own. A process holds at most `http.max_connections` (8192 unless set; 0 for no limit) and closes one more unanswered, `/healthz` and `/readyz` on it too: a probe that fails while `una_http_shed_total{reason="connection"}` grows says this. A new connection has `http.header_timeout_ms` (30 seconds) to send its first request's headers, and is closed after `http.idle_timeout_ms` (130 seconds) without another, over HTTP/2 as well, where answering pings doesn't count as asking; a request that is being answered, a download and an open WebSocket have no such limit. The metrics listener has the same times and at most 64 connections.
- **Connections aren't shared out by address.** One address can hold all `http.max_connections` of them, and then a probe on the API's port fails too and the process may be restarted for it. Limit connections per address at the proxy, don't leave the API's port open to the internet beside it, and point the liveness probe at `/healthz` on the metrics listener (`http.admin_bind`), whose connections are its own.
- **A proxy has to give up idle connections before the server does.** One that keeps them longer than `http.idle_timeout_ms` now and then sends a request into a connection that is just being closed, which its visitor sees as a 502. 130 seconds is above what nginx (60), Traefik (90), Caddy (120) and AWS's load balancers (60) keep them for by default; Google's keep them for 600, so set `idle_timeout_ms = 620000` behind one.
- A place is held until the answer starts. An open WebSocket holds none after its handshake, and a download holds none while its body is sent.
- The same `503 overloaded` is what a request answers when no database connection came free within `database.acquire_timeout_ms`.
- A request not answered within `http.request_timeout_ms` gets `503`, code `timeout`, `Retry-After: 5`. Its handler is stopped where it was; what it had committed stays.
- Requests show in `una_http_requests_total` with their status in all four cases (`503`, and `429` for a client over its share), under the route they asked for, or `route="unmatched"` when the path fits no route.
- WebSockets have their own limits, since an open one is no request in flight. A process holds at most `realtime.max_connections` (20000 unless set; 0 for no limit): a handshake past it answers `503 overloaded` with `Retry-After: 5`, and open sockets stay. One profile has at most `realtime.max_connections_per_profile` on a process (8 unless set): one more is closed with 1013. Both are counted in `una_realtime_refused_total`, and `una_realtime_connections` shows how near the first limit a process is. Each socket holds a file descriptor: the process's limit (`ulimit -n`) has to be above `realtime.max_connections` and `http.max_connections` together, with room for the database. A process that has none to spare takes new connections as others end.
- A process told to stop (SIGTERM or an interrupt) closes its sockets with 1012 and waits up to 5 seconds for them to take it, inside the 35 seconds it gives its background work. Clients reconnect to whichever process is up; one that is killed outright just drops them, and they reconnect all the same. Requests being answered have the same 35 seconds to finish, downloads among them; what is still open then is cut.

Pick `max_in_flight` from what the database can serve: each request in flight holds a connection for part of its time, so a cap far above `database.max_connections` only moves the wait from this limit to the pool. Shedding that doesn't stop means more processes or a larger database, not a higher cap.

### Caches

The `cache` label is one of:

| Cache | What it keeps |
|---|---|
| `identity.sessions` | Signed-in sessions: who is asking and what they may do (`cache.sessions_seconds`) |
| `content.viewers` | A signed-in requester's standing by acting profile (`cache.sessions_seconds`) |
| `identity.profiles` | Profiles (`cache.items_seconds`, as the rest) |
| `fields.profile_values` | Each profile's field values |
| `content.cards` | Feed cards of the kinds every viewer sees the same way |
| `media.items` | Items' media |
| `social.links` | Items' link previews |
| `timeline.docs` | Prebuilt feed documents |
| `web.redirects` | Where an old UNA address leads (docs/web-public.md, "Redirects"): up to 10,000, dropped when an import or a handle changes |

## Traces

A server sends OpenTelemetry traces to a collector when it is told of one. Each request is a trace, and what the request causes joins it: the statements it runs, the event it writes, the jobs that event becomes, and what those run and queue in turn.

```toml
[telemetry]
otlp_endpoint = "http://localhost:4318"
trace_sample_ratio = 0.1
```

- **The build has to include it.** It is the `otel` feature of `una` and `una-server`. The images have it; a plain `cargo build -p una` doesn't, and a site's own binary turns it on with `una-server = { ..., features = ["otel"] }`. A binary without it that is given an endpoint says so in its log when it starts, and exports nothing.
- **`otlp_endpoint`** is the collector's base address, to which `/v1/traces` is added. The protocol is OTLP over HTTP with protobuf bodies, usually port 4318; the gRPC port, 4317, doesn't take it.
- **`trace_sample_ratio`** is the share of requests that are traced, 1 (all of them) unless set. The choice is made once, at the request, and goes with its jobs, so a trace is whole or absent. A traced request costs a span for each statement it runs; a busy site wants a small share.
- **OpenTelemetry's own variables win over the file.** `OTEL_EXPORTER_OTLP_ENDPOINT` or `OTEL_EXPORTER_OTLP_TRACES_ENDPOINT` (used as it is, nothing added), `OTEL_EXPORTER_OTLP_HEADERS` for a vendor's key, `OTEL_EXPORTER_OTLP_TIMEOUT`, `OTEL_TRACES_SAMPLER` with `OTEL_TRACES_SAMPLER_ARG`, `OTEL_SERVICE_NAME` (`una` unless set), `OTEL_RESOURCE_ATTRIBUTES` and `OTEL_BSP_*`. `OTEL_SDK_DISABLED=true` or `OTEL_TRACES_EXPORTER=none` turns traces off. Only the `otlp` exporter and the `http/protobuf` protocol are built in.
- **A collector that is down costs no request anything.** Spans are sent from a thread of their own, a few seconds behind; when its queue is full, spans are dropped. A process that stops waits up to 5 seconds to send its last ones.

| Span | Kind | What it covers |
|---|---|---|
| `GET /api/v1/posts/{id}` | server | A request, by method and route template, until its answer starts. One no route takes (the web app's pages, a `404`) is its method alone. `/healthz` and `/readyz` have none. |
| `job posts.publish_scheduled` | consumer | One run of a job. A retry is another span beside it. Under the request or job that queued it or published its event; cron's jobs start traces of their own. |
| `step agents.plan_run fetch` | internal | A workflow's step when it runs. One answered from its checkpoint has none. |
| `outbound POST` | client | An HTTP request to another server, until its answer's headers arrive: an address someone supplied, a push service, Stripe, a spam check. File storage, SMTP and Valkey have none. |
| `SELECT content` | client | A statement inside any of these, by verb and first table. |

**Nothing in a span says who or what it was about.** Only names from the code, counts, statuses and times are exported: no path, query string, id, header, bound value, SQL text or error message. An outbound call's host is left out too, since members and admins supply some of them. What the log says stays in the log. `bin/una/tests/traces.rs` holds this.

**Traces stop at the server's edge.** A `traceparent` a client sends is ignored, or anyone could have every request of theirs traced, and none is sent to the servers una calls.

Statements outside a trace make no spans: workers asking for jobs, listeners, the gauges. A trace follows its jobs for as long as they queue more, so a workflow that sleeps for a week ends its trace a week later.

## Node ids

Every id carries the millisecond it was made in, the node id of the process that made it and a sequence number. Two processes that stamp the same node id in the same millisecond make the same ids, so no two may. Each process takes a node id for itself when it starts and gives it back when it stops. Nothing needs to be configured.

### How a process holds one

The table `node_claims` has a row for each of the 480 node ids servers use (480 to 511 belong to imported and seeded rows). A row says who holds the id and the last millisecond that holder may stamp, its reservation.

- **Taking an id** is one statement: the process writes itself in as holder and reads the reservation the row held before. It never stamps a millisecond at or below that one. If its own clock hasn't reached it yet, it waits; it doesn't make ids ahead of its clock.
- **Keeping it**: every 2 seconds, whatever the margin below, the process moves its reservation to 30 seconds and the margin past its clock. It stamps only up to a reservation that a later statement found still in the row, sent at least the margin after the reservation was acknowledged, so it runs the margin and a renewal behind the row and has a little under 30 seconds reserved.
- **Losing it**: a holder that hasn't renewed for 15 seconds, by the database's clock, looks gone, and a starting process may take its id. That is seven renewals missed, with any margin. If the holder was only cut off or frozen, its next renewal matches no row: it stops stamping that id, logs `another process took this node id`, and takes another without a restart. Until then it could only stamp inside its old reservation, which the new holder starts above.
- **Giving it back**: a clean stop lowers the reservation to the last millisecond the process used, so the next start waits for nothing. The process renews until its drain has ended. A start that fails after it took an id (a module that can't initialize, an address already in use) gives it back the same way. `una seed` and `una import` hold an id the same way while they run; `una migrate` and `una admin` make no ids and take none.

What keeps ids unique is the two bounds, both of them values the database returned. No step compares one machine's clock with another's or with the database's, measures how long ago something happened, or relies on a connection staying open. A clock that is wrong makes a process wait, or run out of reserved milliseconds early. A process or VM frozen for an hour wakes up with the reservation it had, which nobody else may use.

Where a row starts is part of that. `una migrate` creates the rows; on a database no process ever started on they start at zero, since nothing was stamped, and the first start waits for no clock. On a site upgraded from 0.5 they start at the database's time when the migration ran, which bounds what the processes with hand-set node ids stamped before it (docs/upgrade.md). A process on a host whose clock is behind that, or behind what an earlier holder reserved, waits for its clock to pass it; when the wait is longer than a start is given, the start fails and says how far `this host's clock is … behind the database server's`. Correct the clock; nothing in the table needs changing.

The statements go to `database.direct_url` when it is set (to `database.url` otherwise), one short statement each on a connection from the direct pool, with a 1.5 second limit. Before a reservation is used it is read back over `database.url` as well, and only what that answer shows is used: if the two addresses ever reach different servers, the process stops getting new reservations rather than stamp ids one server reserved into another. The read-back has a connection of its own to `database.url`, and `/readyz` has another: two per process beside `database.max_connections`, through the pooler when there is one, so requests waiting for connections in the process never hold either up.

Behind PgBouncer in transaction mode that connection is a client like any other: its statement queues for the same server connections requests use. The read-back only gates moving the reservation forward, so a late answer is waited for rather than given up: renewals go on every 2 seconds meanwhile, and the answer is used when it comes, for what had been acknowledged when it was sent. That holds while the process has 15 seconds or more reserved; with less, or after 15 seconds without an answer, the read is given up at the 1.5 second limit and sent again on a new connection, which is what a connection that died needs and what a queue punishes. So a pooler whose clients wait up to about 13 seconds for a server connection costs nothing but a shorter reservation (`una_node_reserved_seconds` falls by the wait), and one where they wait longer stops ids, `503 ids_unavailable`, until the queue is shorter: by then requests have been failing at `database.acquire_timeout_ms` for a while. If that can happen, give `una`'s database user a `reserve_pool_size` in PgBouncer, or size `default_pool_size` so the processes' `database.max_connections` together, and one more each, fit.

So writes depend on `database.direct_url` as much as on `database.url`. When a failover moves `url` (a pooler, a virtual address) and `direct_url` still names the old host, every process stops making ids within 30 seconds and answers `503 ids_unavailable` until `direct_url` reaches the primary again. Make both follow the primary the same way.

### When the reservation runs out

A process that can't renew, because the database is away or past the pooler is unreachable, keeps making ids for what is left of its 30 seconds; `una_node_reserved_seconds` counts it down. After that:

- it makes up to 4096 more ids, all carrying the last reserved millisecond (their timestamps lag by however long the outage has lasted);
- then each call that needs an id fails by itself. Requests answer `503` with the code `ids_unavailable` and `Retry-After: 1`. Queueing a job or recording an event waits for a renewal first, 2 seconds or a second more than the margin when that is longer, then fails the same way. The event dispatcher tries again on its usual schedule; the cron leader keeps a fire time that got no id and queues it once ids are back; a job worker claims no job while its process could make no id, so none loses an attempt to it. Nothing stops for good and nothing needs a restart.

Ids come back one margin after the database does: a new reservation is acknowledged at once and used when it has settled. The same after a process or its VM was frozen for longer than it had reserved.

### `node_id`

Setting `node_id` (0 to 479) makes a process take that id and no other. It is not needed, and it has a cost: when the process was killed rather than stopped, its replacement waits until the id looks abandoned (15 seconds) and until its own clock has passed what was reserved (up to 30 seconds and the margin after the kill). A start is given a minute and twice the margin, which covers that, and then fails, naming the holder, if another live process has the id. Left unset, a start takes the lowest id that needs no wait.

Two processes must not be given the same `node_id`. If it happens (a replacement started for an instance that only hung), the one that was cut off finds its id taken, answers `503 ids_unavailable` and `/readyz` 503, tries to take the id again for as long as a start is given, and then stops with a non-zero exit, as it would have refused to start. A process without `node_id` in the same place takes another id and carries on.

`una seed` and `una import` ignore `node_id`: they read the configuration of the server they run beside, and always take a free id.

### What a failover can lose

Everything above holds as long as the database keeps what it acknowledged. An asynchronous standby promoted after a failure, or a server running with `synchronous_commit = off` that crashes, can lose the last writes it acknowledged.

`database.lost_write_margin_ms` (1000 by default) is how old an acknowledged write must be before a process relies on it: a reservation, and the claim itself, is used only after a statement sent at least that long after its acknowledgement finds it still in the row. So if the database never loses a write older than the margin, ids stay unique through a failover with nothing more to do. The cost is time without ids, one margin each time: a process makes its first id that long after it starts, and gets ids back that long after it lost its node id or was frozen past its reservation. Queueing a job or an event waits that long too, holding its request's connection, which is why the margin can't be set above 10000.

- A single server with `synchronous_commit` on, or synchronous replication: nothing acknowledged is lost. `0` is correct and starts a process without the wait.
- `synchronous_commit = off`: a crash loses up to three times `wal_writer_delay`, 600 ms by default. The default margin covers it.
- An asynchronous standby: set the margin to the replication lag you would still fail over at. The most is 10000; don't promote a standby that is further behind without stopping every `una` process first.

If a failover loses a write older than the margin, a process can be working under a claim or a reservation the new primary never saw. Another process could then be given the same node id and overlapping milliseconds. That lasts until the first process's next renewal reaches the new primary, which finds no matching row and stops it: 2 seconds after it can reach the database, and in no case beyond what it had reserved, 30 seconds. Two rows of one table that got the same id in that window collide on its primary key: the second insert fails and nothing is overwritten. The same id given to rows of two different tables goes unnoticed.

Two cases are outside what a table in the database can prevent:

- **Two servers accepting writes for one site** (an old primary that wasn't fenced off). Processes connected to each hold claims in each.
- **Restoring a backup under running processes.** Stop every `una` process before a restore or a point-in-time recovery, and start them after it. `scripts/backup.sh` and `scripts/restore.sh` make a backup and restore one ([cutover.md](cutover.md#backing-up)).

Don't edit or truncate `node_claims` while processes run. To see who holds what:

```sql
SELECT node, owner, to_timestamp(reserved_ms / 1000.0) AS reserved_until, renewed_at
FROM node_claims WHERE holder IS NOT NULL ORDER BY node;
```

## A read replica

`database.read_url` sends the reads that may lag behind writes to a standby: those of GET and HEAD requests, such as feed pages, the visibility check before an item is shown, lists and counts. Sessions, the in-memory caches and prebuilt documents (filled from the primary, since a change notification may arrive before the standby has the row) use the primary. A standby that refuses a connection at startup stops the server; one that falls behind is read as it is.

A request that writes reads only from the primary, before its write and after it. The HTTP layer serves the routes twice and picks by method: GET, HEAD and OPTIONS with the state that reads the standby, POST, PUT, PATCH and DELETE with `AppState::reading_primary` (`una_api::app`; agents' in-process calls are routed the same way). So the checks before a write see what the primary has: an edit fills the fields it leaves out from the item as the last edit left it, not as the standby still has it, and someone who just lost access (a friendship ended, an item made private, a membership left) can't write as if they still had it. And a write's answer shows what it committed, so a retry with the same `Idempotency-Key` replays that. The two POSTs that only read, `POST /sync` (a client catching up, which the WebSocket's `hello` answers from the standby instead) and `POST /admin/layout/preview`, read the primary too. Jobs and event subscribers read from the primary as well (the worker runs them with `reading_primary`): each runs a moment after the write that queued it, and nearly every one reads a row and writes from it (fan-out, moderation hooks, notifications), which a standby that hasn't replayed the write would have it skip. Background tasks that only push to clients (realtime) and the gauges read as GETs do.

Nothing sends a viewer's GETs to the primary after their own write, so while the standby is behind, the writer's next reads see what everyone else does:

- A new post of any kind is answered `201` with the post. Opening it answers `404`, and lists and home feeds don't show it, the author's own included, until the standby has it (and, for home feeds, the inbox rows fan-out wrote).
- An edit is answered with the item as edited; reading the item shows it as it was until the standby has the edit.

`modules/timeline/tests/replica.rs` and the `replica.rs` tests of each content module hold these and the reads before a write (two edits close together keep both; a friendship ended on the primary refuses the next comment or RSVP), and pausing replay on the compose standby shows the same (`load/README.md`, "Reading from a replica"). Whether a viewer's reads should go to the primary for a while after their own write is not decided. Until it is, keep the standby close: watch `replay_lag` in `pg_stat_replication` on the primary. On one machine under the load scenarios it stayed around a millisecond (`load/results.md`).

## Operator commands

`una admin` changes what a site can't change from Studio when nobody who could is able to sign in. Each change is recorded in the audit log as the command line's (`admin_audit` with no account and `"by": "cli"` in its details), as Studio's are.

- `una admin grant-role <EMAIL> <ROLE>` and `revoke-role` give and take a member role; the site's last permanent admin keeps `admin`.
- `una admin grant-studio-role <EMAIL> <ROLE>` and `revoke-studio-role` give and take a Studio role, the first `owner` too; the last owner keeps theirs, and the owners are mailed when they change.
- `una admin password-sign-in on|off` switches email and password sign-in: the way back in for a site that signs people in only through providers.
- `una admin clear-second-factor --email <EMAIL>` turns an account's two-factor authentication off: its authenticator, its recovery codes and any second step open on it go, the account's address is mailed that they did (`identity.email.two_factor_cleared`), and the audit log gets `two_factor.clear` with the account's id. An account without a second factor is left as it is, with nothing recorded or mailed. It is the way back in for an owner a recovery asks for a code someone else set up (`docs/sign-in-providers.md`, "Not done"), so check who is asking before running it: whoever reads the address's mail signs in without a code afterwards, by a reset or, where passwords are off, a recovery. It signs nobody out.
- `una admin unlink-provider --email <EMAIL> --provider <ID>` removes an account's link to a sign-in provider (`<ID>` as in `[sign_in.providers.<ID>]`, also one `una.toml` no longer has), so nobody signs in to the account through it: for a link the wrong person holds, or a provider account its owner lost. Every session of the account ends with its open second steps, its address is mailed that the site's administrators removed the link (`identity.email.sign_in_method_removed_by_staff`), and the audit log gets `external_identity.remove` about the account, with the provider's id and whether it was the account's last way in (`last_way_in`). Unlike the owner's own removal (`DELETE /me/external-identities/{provider}`, which keeps the last way in), it removes the last one too, and says so: the owner then gets back in by a mail to the address (a password reset or, where passwords are off, a recovery), so check that the address is the right person's first. An account without that link is left as it is, with nothing recorded or mailed. Studio's staff do the same with `DELETE /admin/accounts/{id}/external-identities/{provider}` (`studio.users`, a recent confirmation), recorded under their account (`docs/sign-in-providers.md`, "O4").

`una jobs` inspects and controls the Postgres job queue (`jobs` and `paused_job_kinds`). Every mutating subcommand writes an `admin_audit` row (`"by": "cli"`) in the same transaction as the change:

- `una jobs list [--status queued|running|dead] [--kind <KIND>] [--limit <N>]` lists jobs most recently updated first and prints any paused kinds.
- `una jobs show <ID>` prints one job's metadata, full `last_error` and pretty-printed JSON payload.
- `una jobs retry <ID> | --kind <KIND> | --all-dead` requeues a single dead/queued job, every dead job of a kind, or every dead job (skipping dead jobs whose `unique_key` is already held by a live or newer job, and refusing running jobs), recording `jobs.retry`. A workflow fails when its job (`kernel.workflow_run`) dies, and retrying that job brings it back to the step it had come to; its finished steps don't run again. It isn't retried while another workflow is active under its key. A job that wakes a waiting workflow keeps its time.
- `una jobs forget <ID> | --kind <KIND> | --all-dead` deletes a single dead/queued job or dead jobs by kind/all (refusing running jobs), recording `jobs.forget`. Forgetting the queued job a workflow would go on with cancels the workflow, which the record names. Forgetting the dead job of a failed one leaves it failed, with no way to resume it, as does `kernel.prune_dead_jobs` once the job has been dead for `dead_job_retention_days`.
- `una jobs pause <KIND>` and `una jobs resume <KIND>` pause or resume a job kind in the database so every worker skips it until resumed, waking workers on resume and recording `jobs.pause` / `jobs.resume`.

`una upgrade --check [--json]` inspects a database and configuration file before running `una migrate`: it lists pending migrations, existing tables they lock with estimated row counts and sizes, applicable sections of `docs/upgrade.md` from the site's current schema, live-database blockers, and removed, renamed or unrecognized keys in `una.toml`. It writes nothing and exits non-zero whenever any step requires manual action.

`una import --source <MYSQL_URL> --check [--files <DIR>] [--json]` inspects a UNA PHP MariaDB database without writing anything (and needs no PostgreSQL database): it reports per-module coverage, installed modules not ported to una-rs yet (with table and row estimates), source row counts, items not imported automatically, and manual cutover steps.

## `una seed`

`una seed` writes synthetic people, follows, posts and groups for load tests and query plans (`load/README.md`). Every account it makes has the same well-known password, and the first, `seed1@example.test`, is given the Studio role `owner` when the site has no active owner, so a freshly seeded site opens Studio. Run again on a database it seeded earlier, it writes nothing else but still gives that role when no owner is left. Studio asks owners for a second factor (`studio.require_two_factor`), but whoever signs in as `seed1` can turn one on, so that account holds every Studio permission for anyone who knows the password. The command says so on stderr, naming the account, whenever it gives the role. Seed only development and load-test sites that nobody else can reach, never a site with real people on it, an imported one included.

## The audit log

`admin_audit` records, each row in the transaction of what it records:
every change made in Studio (settings, roles, Studio roles, permissions,
modules, wording, pages, fields, agents), on the command line (`"by":
"cli"`) and by an import (`"by": "import"`); moderation decisions
(`moderation.approve`, `moderation.reject`, `moderation.report_*`); staff
edits and deletes of others' items (`moderation.edit`,
`moderation.delete`); and access to private data: an elevation opened or
closed (`elevation.open`, `elevation.close`), each item read under one
(`elevation.read`, with the reason; in Studio's accounts, each account
whose whole address was shown, `read: email`; a reported message's words
in the moderation queue, `via: reports`), each reported item a moderator
opened, and each reported subject the queue showed past its audience
(`report.read`, `via: reports`), each waiting item a moderator's queue showed past
its audience (`moderation.read`), staff acting on a group they don't run
(`group.*`, a join of theirs `group.join`), each search of Studio's
accounts by address that found someone (`account.lookup`, about them),
each person or organization profile its owner deleted (`profile.delete`,
about the profile, with the roles it held and whether what it wrote was
erased: the jobs `social.erase_profile` and `messages.erase_profile` do
that afterwards, a minute at a time, each queueing the rest, as
`graph.forget_profile` and `groups.forget_member` drop the ties of every
profile that goes, alone or with its account), each subject query of the
log itself (`audit.read`), and a member's own
changes to how their account signs in (`account.two_factor_on`,
`account.two_factor_off`, `account.recovery_codes`,
`account.password_change`, `account.email_change_request`,
`account.email_change`, `account.email_change_cancel`,
`account.sessions_revoke`; "Security mail and limits" below), and a
member's export of their data, asked for (`account.export`), each
download (`account.export_download`) and its deletion before its time
(`account.export_delete`; "Members' data exports" below). A
change whose row can't be written doesn't
commit, and a private read whose row can't be written isn't served. A row
names who acted (`account_id`, `profile_id`), from where (`ip`, for
changes and openings) and whom it is about (`subject_account_id`,
`subject_profile_id`, `subject_item_id`).

- **Reading it.** Studio's Audit log, or `GET /admin/audit`
  (`studio.extensions`), newest first, filtered by `action` (one, or a
  family such as `elevation`), `actor`, `subject_account` or `subject_item`
  and `since`/`until`. `subject_account` answers a data access request:
  everything recorded about one person, among it who read what of theirs
  and why, who found their account by its address (`account.lookup`) and
  who looked them up in the log (`audit.read`, written before the page is
  answered).
- **It can't be edited.** A trigger refuses `UPDATE`, `TRUNCATE` and the
  `DELETE` of a row younger than the retention, for every role; the
  tables' owner can still drop it, and by default the server's role is
  the owner. To enforce it with privileges as well (the server as a role
  that owns nothing), see
  [upgrade.md](upgrade.md#from-06-an-append-only-audit-log-and-private-data-behind-a-reason).
  Don't drop the trigger to clean up: what was recorded stays until its
  retention ends.
- **Retention.** `acl.prune_audit` runs daily and removes rows older than
  the retention in batches of 1,000, for at most 20 seconds a run; what is
  left waits for the next day. Its log line says how many rows went. The
  retention is `audit.retention_days` (owners' setting, 400 days by
  default, 30 to 3650; the database clamps to the same bounds), and each
  value set is kept with its time in `audit_retention_log`: a shorter one
  takes effect only once the longer one it replaced has passed (lowering
  400 days to 90 removes nothing for 400 days), a longer one at once.
  `SELECT audit_retention_days()` says which holds now.
- **Size.** Private reads add one row per item read (per member, for a
  conversation), which is what the log is for; a site with a busy
  moderation team should expect it to grow with them, and keep the
  retention as short as its duty to account allows. A reported item opened
  in a client is several reads, each recorded: the item, its counters,
  its comments and replies, so one view is about five `report.read` rows
  and a reload five more. They aren't merged, so every read stays
  answered for.

## Erasing deleted accounts

Deleting an account or a profile takes effect at once; what the modules keep
of it is erased by jobs within minutes (docs/access-model.md, "What is left
of someone who deletes their account"). `identity.erase_earlier` runs hourly
at minute 35, for a minute at most, and starts the erasure of accounts and
profiles whose `erased_at` is unset an hour after they were deleted: those
deleted before 0.7, and any that a server of an older release deleted during
an upgrade. How many are left:

```sql
SELECT (SELECT count(*) FROM accounts WHERE status = 'deleted' AND erased_at IS NULL) AS accounts,
       (SELECT count(*) FROM profiles WHERE status = 'deleted' AND kind <> 'group' AND erased_at IS NULL) AS profiles;
```

Backups made earlier still hold what was erased since: keep them no longer
than you need to. Restoring one brings back an account deleted after it was
made, to be deleted again.

Agents' run logs of accounts that aren't deleted have no retention of their
own: they are kept until someone removes them. Invitations and requests for
one go 90 days after they are over ("Invitations" below), and what is
written through the contact form after 30 days, whoever wrote it ("The
contact form" below).

## Erasing deleted items

What someone deletes is out of sight at once and kept for a while, for a
second look. `social.erase_deleted` runs hourly at minute 45, for a minute
at most, and deletes for good what was deleted longer ago than "Keep deleted
items for, days" says (Studio, Settings, "Reactions and comments";
`social.deleted_items_days`, 1 to 365, 30 unless changed), the longest
deleted first: the item, the comments on it and all that is counted on it.
Its uploads expire with it, and `media.prune_uploads` deletes their files on
its next run. What stays longer (docs/access-model.md, "Deleted items"):

- an item with an open report on it or on a comment on it, until the report
  is closed;
- an album, while a photo in it stays;
- an event, until its talk is deleted, which the job starts.

Shortening the setting erases on the next run what is then over its time,
and nothing brings it back but a backup. How much is waiting, and since when:

```sql
SELECT count(*), min(deleted_at) FROM content WHERE state = 'deleted';
```

Comments that stay without their words, for the answers to them, are in that
count and are not erased while the answers are there. Backups hold what was
erased since they were made: count their age on top of the setting when you
say how long deleted things are kept.

A member's storage limit stops counting a deleted item's files at once,
though they are stored until the item is erased, so an account can have more
stored than its limit for that long. Studio's figures say what is stored.

## Members' data exports

"Download your data" (`POST /me/export`, docs/web-member-settings.md, "S3
as built") puts together an archive of what the site holds about an
account, in the background, and mails the account when it's ready
(`export.email.ready`, `system` mail, sent once however often its job
runs). What it takes to run:

- **A worker.** The build is the heavy job `export.build`, so it takes one
  of `worker.heavy_concurrency`'s places while it runs, beside video
  transcodes. It makes each module's part (one query per section, the
  whole of the account's history at once, read from the primary; the
  messages others sent and the agents' chats as rows streamed from one
  statement, the notifications received 500 at a time) and
  writes it to storage as it goes (`exports/<id>/parts/`), recording each
  on the row, so a worker that stops leaves a build that carries on from
  the parts made. Its third failed run marks the export failed (the member
  may ask again at once), and the hourly `export.prune` marks failed one
  that hasn't finished in a day (its job gave up). `una_export_builds_total`
  and `una_export_build_duration_seconds` count them.
- **Disk where the archive is put together.** The zip is written to a
  temporary file (`export.work_dir`, the system's temporary directory when
  unset) as large as the account's uploads, up to `export.max_files_mb`
  (10 GB by default; the newest go in first, and the manifest names those
  left out), then copied to media's storage (`exports/<id>/data.zip`, as a
  multipart upload on S3) and the file is gone. Point `work_dir` at a
  volume with that much room where `/tmp` is small or in memory.
- **Storage.** Archives live under `exports/` in media's storage
  (`[media]`), beside the uploads, and are never served by `getFile`: only
  `GET /me/export/download` sends one, to the account's own sessions, from
  a link `GET /me/export` signs for `export.link_ttl_secs` (ten minutes).
  Each is deleted with its row `export.keep_days` after it was ready
  (seven), or failed, by `export.prune`, hourly, a hundred at a time for at
  most a minute; one whose files can't be deleted keeps its row, and the
  next run tries again. A member may delete theirs sooner (`DELETE
  /me/export`): the files first, then the rows. An account that is deleted
  takes its exports with
  it (`export.forget_account`, on `identity.profile_deleted`). Back-ups of
  the media volume or bucket hold archives too: they are personal data, so
  keep those back-ups no longer than a member's export would be.
- **Once a day.** An account asks for one a day: a request in the 24 hours
  after the last that didn't fail is answered `429` with `Retry-After`
  (from the `exports` table, and `export_deleted` for one deleted early,
  not `rate_limits`), and the request needs the session's recent
  confirmation.

## Idempotency keys

A signed-in write sent with an `Idempotency-Key` is recorded in
`idempotency_keys` before it runs, with its answer once it has (status,
three headers and a body of at most 1 MiB; a larger answer isn't kept), by
account and key, so the same write sent again from any session of the
account gets that answer back (`una_kernel::idempotency`, api-changelog.md).

- **Kept a week.** `http.idempotency_key_days` (7 by default; a smaller
  value stops the start, since the web app's outbox sends a write again by
  itself for up to a week and a forgotten key would have it done twice).
  `kernel.prune_idempotency_keys` runs hourly at minute 20 and deletes
  older rows 5,000 at a time for at most a minute a run (the index on
  `created_at`); what is left waits for the next hour. A key older than the
  retention is forgotten when it comes again even before the prune takes
  it.
- **Size.** A row is the key, two SHA-256s and the answer: most answers are
  a few hundred bytes to a few KB (compressed by Postgres's TOAST when
  larger), so a week holds about seven times what a day did before: every
  keyed write of the week, which the web app makes for every write. Watch
  the table's size after the upgrade (`pg_total_relation_size
  ('idempotency_keys')`); raising the retention grows it in proportion.
- **Personal data.** Kept answers are what the member's writes answered.
  Marking an account deleted, by any path, deletes its rows in the same
  transaction (a trigger); the rest go with the retention. They are not in
  the member's export: they are answers to writes already made, a week of them, and an answer can still show what a member has since deleted until it expires.
- **A crash between commit and answer** leaves a row with no status: a
  repeat answers `409 idempotency_in_progress` until the row is twice
  `http.request_timeout_ms` old (a minute at least), then runs the write
  again. That is the one case where a key's write is done twice.

## Security mail and limits

A member's changes to how their account signs in are mailed to the
account's address (`system` mail, `una_mail_sent_total{class="system"}`),
queued in the change's transaction, so a change that commits is told and
one that doesn't isn't, and sent once however often the job runs
(`mail_deliveries`). Each links to the app's settings (`/settings/security`,
`/settings/account` for the address): `identity.email.two_factor_on`,
`identity.email.two_factor_disabled`, `identity.email.recovery_codes_new`,
`identity.email.password_changed` (`password_set` for a first one; from
settings or a reset link), and,
to the address being replaced, `identity.email.email_change_requested`
when a new address is asked for and `identity.email.email_changed` when
its link is opened. A site whose mail is down keeps them queued as it
keeps any mail.

What a session may try, per account (`rate_limits`, answered `429
rate_limited`):

| What | Key | Allows |
|---|---|---|
| Every password asked again by a signed-in session (`/me/confirm`, `/me/password`, `/me/email`, `/me/delete`, turning two-factor off without a recent confirmation) and every mailed link or code posted to `/me/confirm` | `password:account:<id>` | 10 in 15 minutes |
| Confirmation mails (`sendConfirmationEmail`) | `confirm-mail:account:<id>` | 5 an hour |
| New recovery codes | `recovery-codes:account:<id>` | 5 an hour |
| Address changes asked for | `email:account:<id>` | 5 an hour |
| Verification links sent again | `verify:account:<id>` | 3 an hour |
| Codes tried to finish turning two-factor on | `totp-confirm:<id>` | 10 in 10 minutes |

Somebody signing in with a mailed code (`sign_in.email_code`) has no account
yet to count by: codes are sent 20 an hour to one client, 5 in 15 minutes for
one address from one client, and 15 an hour for one address; and a client may
try 30 in 10 minutes. The mail goes to addresses without an account too, as it
is how one is made, unless the site takes no new accounts.

A mailed confirmation code also takes five wrong tries before it stops
working, whatever the account's count says.

## The contact form

`POST /contact` mails what someone writes to the site to `email` of the
`contact` settings group, in the site's language. While that is empty it
goes to the first administrator: the oldest active account that holds
`admin` and has confirmed its address, at the address it has when the email
goes out and in its own language. With neither, the form answers `403
contact_closed` and nothing is stored. Set an address on a site whose first
administrator doesn't read the site's mail.

- **Limits** (`rate_limits`, `429 rate_limited`): `contact.send:<ip>`, 5 an
  hour (an IPv6 /64 is one address, as in every limit by address), and
  `contact.send`, 100 an hour for the whole site. A refused body counts for
  neither, nor does a guest's message sent again with its `Idempotency-Key`,
  which is taken once. Behind a proxy the first needs
  `http.trusted_proxy_hops`, or every visitor shares one address's five.
- **What is kept.** `contact_messages` holds the text for the email to be
  worded from; the queued job holds only its id. There is no list of
  messages in the API or in Studio. `contact.prune_messages` deletes rows
  older than 30 days, daily, a thousand at a time for at most a minute a
  run.
- **Answering.** `Reply-To` is the sender's address as they typed it, which
  nobody has confirmed is theirs; `reply_to` in the settings leaves it out.
  An address a header can't carry (one that isn't ASCII, for example)
  leaves it out too, and stands in the email's text either way.

## Invitations

An invitation holds the address it was sent to, and a request for one the
name, address and words of whoever asked. `invites.prune` deletes both once
they are over, daily, a thousand at a time for at most a minute each a run: an
invitation 90 days after its link ran out, used or not, and a request 90
days after staff decided it. A request that waits for staff is kept.
`workspaces.prune_invitations` deletes invitations into workspaces the same
way, 90 days after they ran out.
