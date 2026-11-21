# Pages for guests, rendered by una-rs (web client stage 3)

Built 22 November 2026 ([review.md](review.md), "Web client track", stage 3).
Guests get HTML from una-rs itself, with no Node: a page of the site's layout
rendered from the same data the app reads, cacheable by a CDN and purged by
tag when what it shows changes, with page meta, sitemaps, `robots.txt` and
redirects from UNA's addresses. The app then takes the page over.

Code: `crates/una-web/src/public/` (the page, its meta, the templates' helpers),
`crates/una-web/templates/` (the templates, their fixtures and snapshots),
`crates/una-web/src/{seo,redirect,cdn}.rs`, `web/src/blocks/` (the components),
`web/src/app/embedded.ts`, `web/src/pages/resolved.tsx`.

## A page, from the request

For a `GET` or `HEAD` outside the API, after the build's files
([operations.md](operations.md), "What answers what"):

1. `/robots.txt`, `/sitemap.xml`, `/sitemaps/…`: [below](#sitemaps-and-robotstxt).
2. One of UNA's addresses: a `301` ([below](#redirects)).
3. **The page for guests.** `GET /api/v1/layout/resolve?platform=web&path=…`
   and `GET /api/v1/branding`, at once, through the API's routes in this
   process, with no cookie and no `Authorization`: the request's own are never
   read, so the HTML is the same for everyone. The page is rendered when it
   has something to render and a guest may see it (next section); otherwise
   step 4.
4. **The shell for a browser with a session** (`una_session`): `GET /me` and
   the page, in this process with the browser's cookie, embedded as
   `<script type="application/json" id="una-first">{ path, me, page }</script>`,
   `Cache-Control: private, no-store`, `Vary: accept-encoding, cookie`, no
   `ETag`. The app's own pages (`/`, `/sign-in`, `/sign-up`, `/studio…`) carry
   `me` and no page. A session that isn't one any more gets the plain shell.
5. The shell, as before.

### Which pages guests get as HTML

- A query string other than a shared link's tracking (`utm_*`, `fbclid`,
  `gclid`, `yclid`, `mc_cid`, `mc_eid`, `ref`) answers the shell: blocks read
  the query (`/search?q=`), and a CDN would keep one page per query.
- Blocks of the kinds in the table below are rendered; others (forms, a
  member's own lists, kinds no template renders yet) are left out of the HTML
  and stay in the page's data, which the app shows.
- A page whose path names something (`/posts/{id}`) is about the first block
  of a "subject" renderer (post, discussion, profile, group, activity, media).
  When that block failed for the guest (`404`, `403`), or is a profile that
  answers restricted (its `visible_to` doesn't reach guests), the page answers
  the shell, and the app asks again as the viewer: a private item, a
  members-only post, a profile closed to the public, a secret group, a path
  that names nothing. A page about something with no subject block is the shell
  too. Other blocks that failed are left out.
- A page with nothing to render is the shell.

The page is the shell with its `<title>` replaced by the page's head
([meta](#page-meta)), `lang` set to the site's default language, the blocks'
HTML in `<div id="app">` inside `<main class="public-page" data-public>`, and
after it `<script type="application/json" id="una-page">{ path, page }</script>`,
`page` being what `GET /layout/resolve` answered the guest
(`una_web::json_script`, which escapes every `<`). A build whose shell has no
`<title>` or no `<div id="app"></div>` serves every page as the shell.

### The block kinds

One template per renderer, shared by kinds whose data has the same shape:

| Renderer | Kinds | What it shows |
|---|---|---|
| `text` | `layout.text` | The landing text, sanitized HTML, in the default language |
| `splash` | the guest home's splash (`layout.splash`) | Its title, slogan and ways in |
| `post` | `posts.view` | Title, author, day, cover, body |
| `discussion` | `discussions.view` | Title, author, day, body |
| `profile` | `identity.profile` | Cover, picture, name, handle, about |
| `group` | `groups.view` | Name, handle, about |
| `feed` | `timeline.public`, `.hot`, `.for_you`, `.profile` | Each activity: author, day linked to the item, title, body or text, media |
| `activity` | `timeline.feed_post` | One activity, as a feed shows it |
| `media` | `photos.view`, `videos.view`, `files.view` | Title, author, the photo, the video or a link to the file, the description |
| `media_list` | `photos.list`, `videos.list`, `files.list` | A grid of links with stills |
| `post_list` | `posts.list` | Cards: title, summary, author |
| `discussion_list` | `discussions.list` | Cards: title, excerpt, author |
| `comments` | `social.comments` | Each comment: author, day, text |
| `profile_info` | `fields.profile_info` | The fields shown as text: words, numbers, dates, choices |
| `profiles` | `identity.people`, `groups.list` | Links with pictures and handles |

Templates are plain (`crates/una-web/src/public/render.rs`): what the data says,
escaped (`& < > " '`, not `/`), links between pages, the block's title, and no
menus, buttons, counts or the viewer's marks. A field named `*_html`, which
una-rs sanitized when it was saved, is the only markup passed through
(`|safe`); a test reads every template for `|safe` on anything else. Words
come from the catalog in the site's default language (a block's `title_key`,
the splash's buttons, a field's label and choices). Dates are the day, as
written (`2026-11-21`), in a `<time datetime>`.

## The takeover

The app starts from the page's data and replaces the server's markup with its
own: no hydration. `main.tsx` loads the resolved page's chunk beside the
first-load requests when the page has `una-page`, then clears `#app` and
renders as always; `Resolved` takes the embedded page for its path (once) from
`src/app/embedded.ts` instead of asking, and shows each block with the
component of its renderer (`src/blocks/registry.ts`), which renders the same
tree as the template. The guest home (`/`) is the layout's when una-rs
rendered it at start (its splash carries `data-ui="guest-home"`, as the app's
own guest home does), and the app's own otherwise. A member on a page from the
CDN (guests' HTML) has the page asked for as themselves; a member's shell
carries theirs (`una-first`), so neither `/me` nor the page is asked for after
the script loads.

Why not hydration: Solid 2's hydration needs the server to render with Solid
(Node, or a JS engine in the server) and markers in the HTML; templates here
are minijinja, and the guardrail below keeps the two trees the same, which is
what a replace needs to look like nothing happened. The cost is one render on
the client, of a few blocks.

### The snapshot guardrail

Each template renders its fixture (`templates/fixtures/<renderer>.json`: the
words it needs and a block) into a normalized tree, held in
`templates/snapshots/<renderer>.txt` (`cargo test -p una-web snapshot`;
`UNA_UPDATE_SNAPSHOTS=1` writes them after a change on purpose). `npm test` in
`web/` (`scripts/test-blocks.mjs`) renders each component with the same
fixture through Solid's server renderer, compiled for SSR as the build
compiles it for the DOM, into the same normalized tree (`scripts/tree.mjs`, the
twin of `src/public/tree.rs`), and fails when they differ, when a template has
no component and when a component has no template. It proves it would fail
with two components changed on purpose (`scripts/fixtures/blocks-changed/`: a
class changed, the bylines left out). The Rust side also fails for a template
without a component file, a renderer without a template, and a kind
`registry.ts` maps to another component than `RENDERERS` does.

Normalized: comments go, character references are decoded, text has runs of
white space made one and is trimmed (white space alone goes), attributes are
sorted, a `class`'s names sorted. Whitespace between inline elements is
therefore not compared.

## Caching

| | |
|---|---|
| `Cache-Control` | `public, max-age=0, s-maxage=60, stale-while-revalidate=600` |
| `Vary` | `accept-encoding` |
| `ETag` | `W/"p-<digest>"` of the build's tag, the templates (and the crate's version), the site's language, the page's data and the branding |
| `Cache-Tag` | `content:<id>` for each item shown, `profile:<id>` for each profile, the page's subject first, at most 64 |

The `ETag` is computed before rendering, so a `304` costs the resolve but not
the render or the bytes. The page's data carries every document's version
(`content_docs`, through the cards) and what's live beside them (counts,
comments), so the tag changes exactly when the HTML would; versions alone
would miss a new comment. Signed media URLs change every second: the digest
leaves out their `expires` and `signature`, and a page with any changes its tag
every 10 minutes instead, well inside `media.url_ttl_secs` (an hour), so a
held page never holds dead links. `HEAD` answers the headers alone. No public
answer sets a cookie.

### Purging

Triggers (`migrations/20261121000390_web_purge_queue.sql`) queue tags in
`web_purge_queue`, in the transaction of the change, on every path that makes
one: `content:<id>` when an item's document gets a new version (its card,
media, links, poll: `content_docs`) or its row changes who may see it
(audience, state, moderation, roles, context, comments on or off, published),
`profile:<id>` when a profile's name, handle, words, pictures, status,
privacy or kind changes, or a group's privacy. `web.drain_purges` (every 10
seconds) takes up to 500 at a time off the queue and publishes a
`web.pages_changed` event with them in the same transaction; the `web.purge`
subscriber asks the CDN, 30 tags a call, and records the event's id
(`web_purges_sent`) so a second delivery sends nothing. Without a CDN the
queue is drained and nothing is published.

One provider: Cloudflare (`[web.cdn] provider = "cloudflare"`, its zone and a
token), called through `una_kernel::outbound::pinned`; tests put a fake in its
place (`Cdn::set_purger`). Configuration and what to set at the CDN:
[operations.md](operations.md), "A CDN in front".

Not purged: a new comment or reaction (no document version changes; the page
is a minute old at most, and stale while the CDN asks again), a block's
settings (the page's layout), branding and the site's name, a new item in a
list page. These wait out `s-maxage`.

## Page meta

From the page's subject block (`src/public/meta.rs`): `<title>` is the heading
and the site's name (`A post · Site`; the site's name alone on the home page),
`description` the item's summary, excerpt or text, a profile's about (200
characters, cut at a word), `canonical` the public URL and the path, and Open
Graph (`og:site_name`, `og:type` `article`, `profile` or `website`, `og:title`,
`og:url`, `og:locale`, `og:description`, `og:image`) and Twitter
(`twitter:card` `summary_large_image` with a picture, else `summary`,
`twitter:title`, `twitter:description`, `twitter:image`) from the same. The
picture is the item's cover or first photo, a profile's picture, else the
branding's cover. `theme-color` and the icon are the branding's.

## Sitemaps and robots.txt

`/sitemap.xml` is an index of sitemaps of at most `sitemap_urls` addresses
(`web` settings, 50,000): `/sitemaps/pages.xml` (the home page), then
`/sitemaps/content/<first id>.xml` and `/sitemaps/profiles/<first id>.xml`. A
sitemap is named by the first id it holds, so its address stays put as the
site grows, and each is one keyset query (`id >= first ORDER BY id LIMIT n`);
the index finds where each starts in one pass over the ids. Items are the
kinds with pages here (posts, discussions, feed posts, photos, videos, files)
that a guest may see by `una_content::push_visible`, the rule every list uses;
profiles are active, open to the public and, for a group, not secret. A
sitemap starting at an id the index doesn't name is a `404`. Both are cached
an hour by the CDN; with `sitemap` off they are `404`.

`/robots.txt` is the `web` settings' `robots_txt` (disallowing `/api/`,
`/studio` and `/sign-in` by default), with `Sitemap: <public url>/sitemap.xml`
after it while the sitemap is on.

## Redirects

UNA's addresses answer `301` to the page that took their place
(`src/redirect.rs`), cached by browsers and the CDN for a day:

| UNA's address | una-rs |
|---|---|
| `page.php?i=<page>&id=<n>`, `/page/<page>?id=<n>` | the item or profile, below |
| `view-post`, `view-discussion`, `view-photo`, `view-video`, `view-file`, `view-album`, `view-event-profile` | `/posts/…` and so on, by `import_ids` (`post`, `discussion`, …) |
| `item` (the timeline's) | the feed post, or the item an activity was of (`feed_post`, `*_activity`, `repost`) |
| `view-persons-profile`, `view-organization-profile`, `view-group-profile` | `/profiles/…` or `/groups/…`, by `import_ids` `profile_url:bx_persons` (and `bx_organizations`, `bx_groups`): UNA names a profile's page by its row in the module's table, which the importer now keeps beside the profile |
| `/view-persons-profile/<name>` (and the other two), UNA's friendly link | the profile whose handle it is: the importer brought the link over as the handle |
| `index.php`, `home`, `posts-home`, `discussions-home`, `photos-home`, `videos-home`, `files-home`, `albums-home`, `events-home`, `groups-home`, `persons-home` | `/`, `/posts`, … `/people` |

One lookup a request, kept in memory (`web.redirects`, 10,000 entries) until an
import or a profile's handle changes (`ext:web.redirects`, from triggers on
`import_ids` and `profiles`). What isn't found answers as any other path does.
Not redirected: an item's friendly link (`/view-post/<title>`), whose title
UNA kept in `sys_seo_links` and the importer doesn't bring, and module pages
other than these.

## Budgets and measurements

- First load 49.0 KB of 50 ([web-frame.md](web-frame.md), "Sizes"); the
  blocks and the takeover are the resolved page's lazy chunk.
- Queries: a page asks the API's routes for its data, which costs what those
  routes cost (their budgets are in the guardrails), plus one for the
  branding; rendering asks nothing. `a_feed_page_costs_the_same_queries_for_one_post_or_three`
  holds a feed page to the same count for one post or three.
- Render time per page: [load/results.md](../load/results.md), "Pages for
  guests" (the server logs `resolve_us` and `render_us` at `debug` for
  `una_web`).

## Screen groups: what UNA does, what this does, what else could

Parity is the jobs: a stranger reads an item, sees who someone is, finds
more, signs up. For the user to pick where the brief left room:

- **An item's page** (post, discussion, media). UNA: the item in a column
  with action menus, counts and the comment form, all rendered for the
  viewer. Here: the item and its comments as plain HTML for everyone; actions
  come with the app. Alternatives: (a) as built; (b) the counts in the HTML
  too (a stale count for a minute, purged on no change); (c) the first page
  of comments left to the app, for smaller pages.
- **A profile's or a group's header.** UNA: cover, picture, name, action
  buttons, the profile's menu of sub-pages. Here: cover, picture, name,
  handle, about; no buttons. Alternatives: (a) as built; (b) a "Follow" or
  "Join" link that leads guests to sign up (prose in the HTML, one word in
  the catalog); (c) the profile's sub-pages as links, from the layout's
  submenu.
- **Feeds and lists.** UNA: infinite lists with filters. Here: the first page,
  no "more" link (the app pages). Alternatives: (a) as built; (b) a plain
  "older" link to `?cursor=` pages rendered for guests too (each a CDN entry);
  (c) lists left to the app, only items' own pages rendered.
- **The guest home.** UNA: the splash with its sign-in block. Here: the
  splash's words and ways in, which the app shows the same. Alternatives:
  (a) as built; (b) the splash with the site's public feed under it, for
  search engines.

## Decisions made here

Where the brief left room:

- **The provider is Cloudflare**: purge by tag is on every plan, one call
  takes 30 tags, and its header is the brief's `Cache-Tag`. Another provider
  is a second `Purger`.
- **A takeover by replace**, not hydration ([above](#the-takeover)), held
  honest by the snapshot guardrail.
- **The `ETag` from the page's data**, not document versions alone, since
  counts and comments change the HTML without a new version; signed URLs'
  signatures left out, a ten-minute step instead.
- **Query strings answer the shell**, but a link's tracking: one CDN entry a
  path, and blocks that read the query are the app's.
- **A page about something is the shell when its subject refuses a guest**;
  other failed blocks are left out. A restricted profile counts as refused,
  so a profile closed to the public is never indexed.
- **Purges go through a queue drained into events**: triggers see every path
  that changes a row, as the caches' do, and the subscriber dedupes by
  `Envelope::id` with a table, which `run_pending`'s second delivery proves.
- **Sitemaps are named by their first id**, found in one pass for the index,
  so a sitemap's address doesn't move as items are added; they hold the kinds
  with pages here, by the guests' visibility rule.
- **Not purged: comments, counts, branding, list pages' new items**; they
  wait out `s-maxage` (a minute).
- **The splash replaces the home page's blocks** for guests, as the layout
  does, and carries the guest home's hook (`data-ui="guest-home"`); the app's
  own guest home stays for a site whose home una-rs didn't render.
- **`/robots.txt` is the setting's**, even when a build ships one.
- **The message format is lazy** (fetched beside the catalog) to pay for the
  takeover in the first load.
- **The importer keeps UNA's profile page ids** (`profile_url:<module>` in
  `import_ids`), since UNA names profile pages by their module row.
- **e2e.mjs**: accounts' emails are verified beside a role given and taken
  back (A4 made `member` a role nobody is granted, and the check had stopped at
  its first account); the "/me failed at boot" check strips `una-first` from
  the page, which would otherwise spare the app the request it fails.

## Open questions

- A deploy that changes the web build leaves pages a CDN keeps naming the old
  build's chunks, which the new one doesn't have, for up to 11 minutes:
  [operations.md](operations.md) says to purge everything after a deploy.
  Doing it from una-rs (a job queued once per build tag, purging the host or
  an `app` tag every page carries) is a small addition the user may want.
- Counts and comments aren't purged ([above](#purging)).
- An item's friendly links need the importer to keep `sys_seo_links`.
