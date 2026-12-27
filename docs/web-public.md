# Pages for guests, rendered by una-rs (web client stage 3)

Built 22 November 2026. Guests get HTML from una-rs itself, with no Node: a
page of the site's layout rendered from the same data the app reads,
cacheable by a CDN and purged by tag when what it shows changes, with page meta, sitemaps, `robots.txt` and
redirects from UNA's addresses. The app then takes the page over.

Code: `crates/una-web/src/public/` (the page, its meta, the templates' helpers),
`crates/una-web/templates/` (the templates, their fixtures and snapshots),
`crates/una-web/src/{seo,redirect,cdn}.rs`, `web/src/blocks/` (the components),
`web/src/app/embedded.ts`, `web/src/pages/resolved.tsx`.

## A page, from the request

For a `GET` or `HEAD` outside the API, after the build's files
([operations.md](operations.md), "What answers what"):

1. `/robots.txt`, `/sitemap.xml`, `/sitemaps/…`: [below](#sitemaps-and-robotstxt);
   `/og/<media id>`, a link preview's picture ([below](#page-meta)).
2. One of UNA's addresses: a `301` ([below](#redirects)).
3. On the app's own pages (`/`, `/sign-in`, `/sign-up`, the pages a mailed
   link opens, `/studio…`), a browser
   with a session gets its shell (step 5) first: a member's home is never the
   guests' splash, which they would otherwise see with its "Sign in" until the
   app knew them. That answer is `private`, and a CDN in front must bypass
   its cache for requests with the session cookie ([operations.md](operations.md),
   "A CDN in front").
4. **The page for guests.** `GET /api/v1/layout/resolve?platform=web&path=…`
   and `GET /api/v1/branding`, at once, through the API's routes in this
   process, with no cookie and no `Authorization`: the request's own are never
   read, so the HTML is the same for everyone. The page is rendered when it
   has something to render and a guest may see it (next section); otherwise
   step 5. The app's own pages but the home are never rendered: the layout
   has pages at `/forgot-password`, `/reset-password` and `/verify-email`
   for NEO, and the app draws its own there.
5. **The shell for a browser with a session** (`una_session`): `GET /me` and
   the page, in this process with the browser's cookie, embedded as
   `<script type="application/json" id="una-first">{ path, me, page }</script>`,
   `Cache-Control: private, no-store`, `Vary: accept-encoding, cookie`, no
   `ETag`. The app's own pages (`/`, `/sign-in`, `/sign-up`, `/studio…`, …) carry
   `me` and no page. `me` leaves out `csrf_token`, which the app reads from the
   `una_csrf` cookie, so a copy kept by mistake carries no token. A session
   that isn't one any more gets the plain shell.
6. The shell, as before.

### Which pages guests get as HTML

- A query string other than a shared link's tracking (`utm_*`, `fbclid`,
  `gclid`, `yclid`, `mc_cid`, `mc_eid`, `ref`) answers the shell: blocks read
  the query (`/search?q=`), and a CDN would keep one page per query.
- Blocks of the kinds in the table below are rendered; others (forms, a
  member's own lists, kinds no template renders yet) are left out of the HTML
  and stay in the page's data, which the app shows.
- A page whose path names something (`/posts/{id}`) is about the block of a
  "subject" renderer (post, discussion, profile, group, activity, media, album,
  event) that takes a segment of the path (`ResolvedBlock.from_path`), the
  first that answered when there are more. One an admin set to a certain group
  or item beside it says nothing about the page.
  When that block failed for the guest (`404`, `403`), or is a profile that
  answers restricted (its `visible_to` doesn't reach guests), the page answers
  the shell, and the app asks again as the viewer: a private item, a
  members-only post, a profile closed to the public, a secret group, a path
  that names nothing. When the block answered `404` the shell does too
  ("Addresses with no page"). The app then draws the not-found page when that block
  answered `404`, else what una-rs said (`refused` in
  `web/src/blocks/refused.ts`, which a member's pages go by too). A page whose
  path names something and that has no such block of it is the shell too. Other
  blocks that failed are left out.
- A page with nothing to render is the shell.

### Addresses with no page

An address with nothing at it for whoever asks answers `404` with the shell
and `X-Robots-Tag: noindex`, and the app draws its frame and the not-found
page. The status is what the page's own request in this process answered, as
the guest or as the member, so it costs no request more:

- `GET /layout/resolve` answered `404`: the layout has no page there, or one
  whose roles the viewer has none of, which it doesn't tell apart.
- The block the page is about, as above, answered `404`: an item that never
  was, one deleted, or one that isn't theirs to see, which the API doesn't
  tell apart either. One that answered anything else (a profile closed to the public)
  is `200`, as the app says what it is. A page of one block, of a kind
  una-web draws nothing of (an agent's chat), is about what that block shows.

An address the app draws itself is never one, though the layout has no page
there (the messenger, settings, a group's invite link): those are the app's
own pages (`OWN` in `gate.rs`) and `MEMBER_ROUTES`, where `{id}` is a number
(`Gate::may_draw`). `cargo test -p una-web` fails when `web/src/main.tsx`
gains a route neither knows, and `npm test` when a member's page draws a
screen of its own that `MEMBER_ROUTES` lacks.

With a query string of its own (`/page.php?i=…`) a guest's page isn't
resolved. The layout then says from memory whether it may have a page for
guests there (`una_kernel::layout::GuestPages`), and the address is a `404`
when it has none. An item that isn't there is a `200` in that case, as only
the database knows. So is anything under `/studio` and `/ui`, which the app
alone knows.

The page is the shell with its `<title>` replaced by the page's head
([meta](#page-meta)), `lang` set to the site's default language, in
`<div id="app">` the frame's place (`templates/frame.html`: the top bar with
the site's name, `<header class="bar">`, and `<main id="main" data-public>`
with the page's column, `<div class="page narrow public-page">`, so nothing
moves when the app's frame replaces them) around the blocks' HTML, and after
it `<script type="application/json" id="una-page">{ path, page, branding }</script>`,
`page` being what `GET /layout/resolve` answered the guest and `branding`
`GET /branding`'s, which the app would otherwise ask for again
(`una_web::json_script`, which escapes every `<`). A build whose shell has no
`<title>` or no `<div id="app"></div>` serves every page as the shell.

### The block kinds

One template per renderer, shared by kinds whose data has the same shape:

| Renderer | Kinds | What it shows |
|---|---|---|
| `text` | `layout.text` | The landing text, sanitized HTML, in the default language |
| `splash` | the guest home's splash (`layout.splash`) | Its title, slogan and ways in |
| `post` | `posts.view` | Title, author, day, cover, body, its poll |
| `discussion` | `discussions.view` | Whether it is pinned, locked or resolved, title, author, day, body, its poll |
| `profile` | `identity.profile` | Cover, picture, name, handle, about |
| `group` | `groups.view` | Name, handle, about |
| `feed` | `timeline.public`, `.hot`, `.for_you`, `.profile` | Each activity: author, day linked to the item, title, body or text, media, its poll |
| `activity` | `timeline.feed_post` | One activity, as a feed shows it |
| `media` | `photos.view`, `videos.view`, `files.view` | Title, author, the photo, the video (with its still) or a link to the file, a video on another site as a link to it (`embed_url`, http and https alone), the description |
| `album` | `albums.view` | Title, author, day, how many items, the description; its photos are the `albums.items` block under it |
| `event` | `events.view` | Title, author, day, when (in the event's time zone, which it says) and where, how many are going, cover, body |
| `media_list` | `photos.list`, `videos.list`, `files.list` | A grid of links with stills |
| `post_list` | `posts.list` | Cards: title, summary, author |
| `discussion_list` | `discussions.list` | Cards: title, excerpt, author |
| `comments` | `social.comments` | Each comment: author, day, text, how many replies it has; where the page has not all of them (a next page, any reply), a link to sign in that comes back to them |
| `profile_info` | `fields.profile_info` | The profile's fields by type: words, a text's own lines, numbers, both ends of a range, yes or no, dates, choices, sanitized HTML |
| `profiles` | `identity.people`, `groups.list` | Links with pictures and handles |
| `form` | `layout.form` of `identity.login`, `invites.request`, `contact.send` and `identity.unsubscribe` | The form, or for an unsubscribe link with no token that it isn't good; other forms are members' and draw nothing ([web-member-forms.md](web-member-forms.md)) |

Every page has one `<h1>`. The subject's blocks and the splash draw their own
(`OWN_HEADING` in `render.rs`); on any other page the first block's title is
the `<h1>`, or, when no block has a title (a list page), the page's own name on
the first block. It looks as a block title does. An item's title in a list is
then an `<h2>`, else an `<h3>`. `web/src/pages/resolved.tsx` makes the same
choice, and a guest-page test counts the `<h1>`s on every public route.

Templates are plain (`crates/una-web/src/public/render.rs`): what the data says,
escaped (`& < > " '`, not `/`), links between pages, the block's title, and no
menus, buttons, counts or the viewer's marks. A field named `*_html`, which
una-rs sanitized when it was saved, is the only markup passed through
(`|safe`); a test reads every template for `|safe` on anything else. Words
come from the catalog in the site's default language (a block's `title_key`,
the splash's buttons, a field's label and choices). Dates are the day, as
written (`2026-11-21`), in a `<time datetime>`; a time beside one is in UTC,
which it says. The components write them the same way, so the takeover changes
nothing; only `profile_info` drawn on a member's page (`BlockProps.member`)
writes them in the reader's language and time zone. An event's are the day, and
the hour, where it is (`2026-12-15 19:00 Europe/Berlin`, on its page, on the
tile in its header and in lists), so an all-day event is on the day its
organizer chose; one whose zone isn't in the time zone database is in UTC, and
says so (`day_in` and `moment` in `render.rs`, `web/src/blocks/when.ts`). A poll
is there to be read: its answers and their votes, or that its results are
hidden.

## The takeover

The app starts from the page's data and replaces the server's markup with its
own: no hydration. `main.tsx` loads the resolved page's chunk beside the
first-load requests when the page has `una-page`, then clears `#app` and
renders as always; `Resolved` takes the embedded page for its path (once) from
`src/app/embedded.ts` instead of asking, and shows each block with the
component of its renderer (`src/blocks/registry.ts`), which renders the same
tree as the template. What that page's first view loads beside it (a member's:
the list's controls) is waited for before the markup goes (`heldReady`), so
nothing is blank between the two. The branding comes from the page too. The tab's title
after the takeover is the server's: a page about something is named by its
subject block (a post's, discussion's or media's title, an activity's title
or text cut at 80 characters, a profile's or group's name) as `meta.rs` names
it, so a crawler that runs the script indexes the same title. The not-found
page and the words for a failure load only when the page failed. The guest
home (`/`) is the layout's when una-rs rendered it at start (its splash
carries `data-ui="guest-home"`, as the app's own guest home does), and the
app's own otherwise. A member on a page from the CDN (guests' HTML, which
they get everywhere but the app's own pages) keeps seeing it while the app
asks for their own page beside `/me` and the catalog; `#app` is cleared only
once that has arrived, so the page goes from the guests' view to theirs with
no empty state between. A member's shell carries theirs (`una-first`), so
neither `/me` nor the page is asked for after the script loads.

Why not hydration: Solid 2's hydration needs the server to render with Solid
(Node, or a JS engine in the server) and markers in the HTML; templates here
are minijinja, and the guardrail below keeps the two trees the same, which is
what a replace needs to look like nothing happened. The cost is one render on
the client, of a few blocks.

### The snapshot guardrail

Each template renders its fixtures (`templates/fixtures/<renderer>.json`, and
`<renderer>.<case>.json` for each other branch it takes: the words it needs and
a block) into normalized trees, held in
`templates/snapshots/<renderer>[.<case>].txt` (`cargo test -p una-web snapshot`;
`UNA_UPDATE_SNAPSHOTS=1` writes them after a change on purpose). `npm test` in
`web/` (`scripts/test-blocks.mjs`) renders each component with the same
fixture through Solid's server renderer, compiled for SSR as the build
compiles it for the DOM, into the same normalized tree (`scripts/tree.mjs`, the
twin of `src/public/tree.rs`), and fails when they differ, when a template has
no component and when a component has no template. It proves it would fail
with three components changed on purpose (`scripts/fixtures/blocks-changed/`,
`<fixture>-<what>.tsx`: a class changed, the bylines left out, a video's still
left out, which only the `media.video` fixture reaches). The cases: `media`
(a photo), `media.video`, `media.file`, `profiles` (people), `profiles.groups`
(`groups.list`'s links), `activity` (rich text and media) and `activity.text`
(plain text, no author, no media). The Rust side fails for a template with no
fixture and a fixture of no template too. The Rust side also fails for a template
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
| `ETag` | `W/"p-<digest>"` of the build's tag and the page's HTML: its head, markup and data |
| `Cache-Tag` | `content:<id>` for each item shown, `profile:<id>` for each profile, the page's subject first, at most 63, then `site` |

The `ETag` is a digest of the HTML as sent, so it changes exactly when the
bytes do, whatever changed them: a document, a count or a comment, the site's
words (an admin's override of a block's title), `http.public_url` (the
canonical and `og:*` addresses), the path asked for (`una-page`'s `path`). A
`304` therefore costs the resolve and the render (the render is 0.1 to 0.4 ms
at the median in a release build, a tenth to a third of the resolve:
[load/results.md](../load/results.md)), not the bytes. Signed media URLs change
every second: the digest leaves out their `expires` and `signature` values (in
the data and, written `&amp;`, in the markup), and a page with any changes its
tag every tenth of `media.url_ttl_secs` instead (6 minutes for the default
hour), so a held page never holds dead links. `HEAD` renders as `GET` does,
since its `ETag` and `Content-Length` are the HTML's, and sends no body. No
public answer sets a cookie.

### Purging

Triggers (`migrations/20261121000390_web_purge_queue.sql` and
`20261121000392_web_purge_more.sql`) queue tags in `web_purge_queue`, in the
transaction of the change, on every path that makes one:

- `content:<id>` when an item's document gets a new version (its card, media,
  links, poll: `content_docs`) or its row changes who may see it (audience,
  state, moderation, roles, context, comments on or off, published);
- `content:<target>` for a comment written, edited, pinned, moved, deleted, or
  hidden, held or made private (its row or its document): the page a comment
  is on is its target's, and no page carries a comment's own tag;
- `content:<event>` for an answer to an event given, changed or taken back
  (`20261224000130_events_attendees_web.sql`): its page names who is going and
  who may, and only the first are counted on its card;
- `profile:<id>` when a profile's name, handle, words, pictures, status,
  privacy or kind changes, a group's privacy, or a profile field's value or
  who may see it (`profile_field_values`, which `fields.profile_info` shows);
- `site` for what every page may show: the layout's pages (their roles,
  `visible_to`) and blocks, the roles' permissions, field definitions, the
  branding's images, the site's words (`i18n_messages`) and settings. Every
  page carries `site`, so one purge of it is all of them; these are an admin's
  changes, and rare.

A deploy of another web build queues `site` too: a page a CDN keeps names
its build's hashed chunks, which the next build doesn't have, so for up to
`s-maxage` and `stale-while-revalidate` (11 minutes) it would load scripts
that answer `404`, and the app would never take over. Each `una serve`
records its build's tag in `web_cdn.build` when it starts
(`una_web::announce_build`, migration `20261121000393_web_cdn_build.sql`) and
queues `site` when the tag is new; a restart of the same build queues
nothing, and two processes of the new build starting together queue it once.
A process stopping while another build is the recorded one (the old build in
a rolling deploy) queues `site` again (`retire_build`), since the CDN may have
taken old pages from it after the new build's first purge. The first drain
after each purges every page.

`web.drain_purges` (every 10 seconds) first records whether a CDN is
configured (`web_cdn`): while none is, the triggers return at once and queue
nothing. It then takes up to 500 tags at a time off the queue and publishes,
in the same transaction, a `web.pages_changed` event per 100 (Cloudflare's
limit for one call), so a call refused again retries only its own tags. When
more than 1,000 wait, or `site` does, it takes them all off and publishes one
event of `site` instead. The `web.purge` subscriber asks the CDN once per
event and records the event's id (`web_purges_sent`) so a second delivery
sends nothing; a `429` waits its `Retry-After` (at most a minute) and tries
once more.

One provider: Cloudflare (`[web.cdn] provider = "cloudflare"`, its zone and a
token), called through `una_kernel::outbound::pinned`; tests put a fake in its
place (`Cdn::set_purger`). Configuration and what to set at the CDN:
[operations.md](operations.md), "A CDN in front".

Not purged: counts and reactions, and a new item in a list page (`/posts`
gains a post; the list's other items' tags are on it, not the new one's).
These wait out `s-maxage` (a minute), and with `stale-while-revalidate` the
first visitor after a quiet spell of up to 10 minutes gets the stale copy once
more while the CDN asks again. The same window applies to anything else when
a purge fails until its retries give up.

## Page meta

From the page's subject block (`src/public/meta.rs`): `<title>` is the heading
and the site's name (`A post · Site`); the guest home's splash is titled as
UNA's home page, `Welcome to Site` (`page.home.welcome`), with no name after it,
and the splash's slogan is its description,
`description` the item's summary, excerpt or text, a profile's about (200
characters, cut at a word), `canonical` the public URL and the page's own
address: the layout's pattern (`/posts/{id}`) with the subject's id for `{id}`
and the other segments as matched, so `/posts/012`, `/posts/+12` and
`/posts/12/`, which the layout matches too, all name `/posts/12`; a tab added to
a profile's page (`/people/12/tabs/7`) and an event's attendees and comments
(`/events/9/attendees`) are pages of their own and name themselves, while a
type's section (`/people/12/followers`), and a part the page doesn't have, names
the page it is under; and Open
Graph (`og:site_name`, `og:type` `article`, `profile` or `website`, `og:title`,
`og:url`, `og:locale`, `og:description`, `og:image`) and Twitter
(`twitter:card` `summary_large_image` with a picture or the cover, else `summary`,
`twitter:title`, `twitter:description`, `twitter:image`) from the same. The
picture is the item's cover, its photo or video's still, an activity's first
picture, a profile's picture, else the branding's cover, else its icon, else, as
UNA's, the build's 512-pixel site icon (`/icons/512.png`, with
`og:image:width` and `og:image:height`). An item's is
`<public url>/og/<media id>`, not the signed URL the page shows: that stops
working after `media.url_ttl_secs` (an hour), and link previews fetch their
picture again days later. `/og/<id>` answers a `302` to a freshly signed copy
(the largest still made, else an image's original; never SVG) while a guest
may see the item the media belongs to (`push_visible`), cacheable for a tenth
of the signature's life and tagged `content:<item>`, and `404` otherwise.
Profiles' pictures are already public (`/api/v1/images/<id>`). A branding
icon is linked as `icon` and `apple-touch-icon` after the shell's own. The
shell (`web/index.html`) carries the rest of the head, as UNA's: `favicon.ico`,
an SVG favicon that follows the system's scheme, a 180-pixel
`apple-touch-icon.png`, `manifest.webmanifest` (192, 512 and a maskable 512),
and a `theme-color` per scheme, the page's background (`#f4f4f5`, `#0a0a0c`);
the server sends no `theme-color`, and the app keeps the two to a theme the
person chose and to the branding's `theme_color` (`app/theme.ts`,
`app/site.ts`).

## Sitemaps and robots.txt

`/sitemap.xml` is an index of sitemaps of at most `sitemap_urls` addresses
(`web` settings, 50,000): `/sitemaps/pages.xml`, then
`/sitemaps/content/<first id>.xml` and `/sitemaps/profiles/<first id>.xml`.
`pages.xml` is the home page and the layout's pages that name nothing
(`/about`, `/posts`, `/people`, not `/posts/{id}`) that are open to guests and
have a block of a kind rendered here that guests may see on the web; the
app's own pages (sign-in, Studio) never. A sitemap is named by the first id
it holds and is one keyset query (`id >= first ORDER BY id LIMIT n`). The index
finds where each starts by numbering every row guests may see, which costs a
pass over the site, so each node keeps the index (and `pages.xml`) in memory
for an hour (`seo::Held`), and requests that come while it is being made wait
for that one: one request a node an hour pays for it, CDN or not. Only the
sitemaps the held index names are answered: any other number is a `404`
(`no-store`) without a query, since each sitemap reads up to `sitemap_urls`
rows and a number is the asker's to choose. Each path answers only in its
exact form: with a query string (`?r=1`, even a bare `?`), or with a start
spelled with a leading zero (`/sitemaps/content/012.xml`), it is a `404`
(`no-store`) without a query too, since a CDN keys each spelling apart and
would send every one to the origin; `robots.txt`, the index and `pages.xml`
the same. Each one named is made by one request while others for it wait,
and kept by the node as long as the index, at most 64 MB of them (about 12
sitemaps of 50,000 addresses), the oldest dropped first. One dropped for
room is made again when it is next asked for, never refused: whatever else
was asked for, and by whom, a crawler gets every sitemap the index names.
What asking for more starts than fit, in turn, can cost is bounded by how
many a node makes at once instead: two (`seo::BUILDS`), each start once for
all who ask for it, the rest waiting their turn. That is two queries of
`sitemap_urls` rows at a time however much is asked, and a start is made
again only after enough others were made since to push it out. So on a site
with more sitemaps than a node keeps (past some 600,000 addresses at 50,000
a sitemap), a second crawler within the hour, or the same one reading again,
costs a query for each sitemap no longer kept, with a CDN in front
(`[web.cdn]`, off by default) or without. A sitemap dropped for room that an
answer is still sending is the node's until that answer ends: with those
kept it has at most 128 MB of them (`seo::ALIVE_BYTES`), and one made past
that waits for such an answer to end, so reading many slowly doesn't make a
node hold more. Nodes make
their indexes at different times, so for up to an hour a crawler that read
one node's index may get a `404` from another for a start that moved; it
asks again later, and the CDN, which keeps both an hour, mostly hides it. Addresses
added as the site grows don't move earlier sitemaps', but deleting an item
moves every later start once the index is made again. A sitemap the index
names whose first row has gone since lists from the next one (overlapping the
sitemap after it until the index is made again); with nothing from there on
it is a `404`. Items are the
kinds with pages here (posts, discussions, feed posts, photos, videos, files)
that a guest may see by `una_content::push_visible`, the rule every list uses;
profiles are active, open to the public and, for a group, not secret. All are
cached an hour by the CDN; with `sitemap` off they are `404`. Queries:
`sitemaps_page_through_what_guests_may_see` holds the index to 4 when it is
made and 0 while it is held, a sitemap to 2 when it is made and 0 while it is
held, and a number the index doesn't name, a zero-padded start and a query
string to 0; `seo.rs`'s own tests hold that a start dropped for room is made
again when it is asked for, that a node makes two at a time and a start once
for all who ask, and that a sitemap still being sent keeps its room.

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
| `view-persons-profile`, `view-organization-profile`, `view-group-profile` | the page of the profile's type, `/people/…`, `/organizations/…` or `/groups/…`, by `import_ids` `profile_url:bx_persons` (and `bx_organizations`, `bx_groups`): UNA names a profile's page by its row in the module's table, which the importer now keeps beside the profile |
| `/view-persons-profile/<name>` (and the other two), UNA's friendly link | the profile whose handle it is: the importer brought the link over as the handle |
| `index.php`, `home`, `posts-home`, `discussions-home`, `photos-home`, `videos-home`, `files-home`, `albums-home`, `events-home`, `groups-home`, `persons-home` | `/`, `/posts`, … `/people` |
| `page.php?i=<page>` and `/page/<page>` of `about`, `contact`, `terms` and `privacy`; `login`, `create-account` | the page of the same name; `/sign-in`, `/sign-up` |

One lookup a request, kept in memory (`web.redirects`, 10,000 entries) until an
import or a profile's handle changes (`ext:web.redirects`, from triggers on
`import_ids` and `profiles`). What isn't found answers as any other path does. The app sends
these addresses to the server when they are clicked in the page (the `.php`
ones by leaving them to the browser, the others by loading from the server a
path the layout doesn't know; [below](#decisions-made-here)), so a link in an
imported post leads where a full load does.

A redirect doesn't ask whether a guest may see its target: walking
`page.php?i=view-post&id=1…n` tells anyone, for each old id, that an item
exists, its una-rs id (time-ordered, so roughly when it was made) and its
kind, also for a friends-only post or a profile closed to the public; the
page itself then answers the shell. UNA answered those addresses the same way
(an entry's page said access to private content was denied,
`_sys_access_denied_to_private_content`, rather than that there was none), and a
member following an old link to a post only friends see needs the redirect
to reach it, so this is kept; the alternative, redirecting only what guests
may see, would send members to a not-found page.
una-rs's own old addresses of a profile go the same way: `/profiles/{id}`,
`/profiles/{id}/{section}` and `?section=` on a profile's page lead to the
page of its type and the section's path (`/people/{id}/followers`), and a
profile's page under another type's segment to its own
([web-member-profiles.md](web-member-profiles.md), "Types of profile and
their addresses"). A section's path is rendered for guests as the
profile's page, which is its canonical link.

Not redirected: an item's friendly link (`/view-post/<title>`), whose title
UNA kept in `sys_seo_links` and the importer doesn't bring, and module pages
other than these.

## Budgets and measurements

- First load 40.4 KB of 50 ([web-frame.md](web-frame.md), "Sizes"). The
  takeover waits for more: the resolved page's chunk (the blocks, 4.3) and the
  message format (1.3), 46.0 KB in all when this was built. `npm run budget`
  holds the first load to 50 KB and the takeover to 100. The takeover's
  budget was 50 KB at first. Round 1 measured 54.7 and raised it to 55;
  round 2 brought it under 50 by replacing Solid Router with the
  app's own router (`web/src/app/router.tsx`): Solid Router with what it used
  of Solid was 10.3 KB of the `solid` chunk (43.0, now 32.7), and the app's
  router adds 1.5 to the entry. The app read the path, navigated and read
  `?next=`, and nothing else of Solid Router. The first figure given here,
  49.0, left out what the takeover awaits. The not-found page and the failure
  words load only on failure.
- Queries: a page asks the API's routes for its data, which costs what those
  routes cost (their budgets are in the guardrails), plus one for the
  branding; rendering asks nothing. `a_feed_page_costs_the_same_queries_for_one_post_or_three`
  holds a feed page to the same count for one post or three, and
  `item_and_profile_pages_cost_a_fixed_number_of_queries` a post's page for one
  comment or three and a profile's for one post or three. The guardrails'
  budgets are for the API's routes in the OpenAPI document; these pages and
  the sitemaps are held in `crates/una-web/tests/public.rs`.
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
  takes 100 tags, and its header is the brief's `Cache-Tag`. Another provider
  is a second `Purger`.
- **A takeover by replace**, not hydration ([above](#the-takeover)), held
  honest by the snapshot guardrail.
- **The `ETag` from the page's HTML** (round 1 of review: it was the data's,
  which missed the site's words, the public URL and the path), not document
  versions alone, since counts and comments change the HTML without a new
  version; signed URLs' signatures left out, a step of a tenth of their life
  instead. A `304` costs the render, about a millisecond.
- **Every page carries `site`**, and an admin's change to the layout, roles,
  fields, branding, words or settings purges it, as does a bulk change past
  1,000 tags: one call where Cloudflare's rate limit would refuse hundreds.
  Purging `site` rather than the zone leaves the build's immutable assets in
  the CDN.
- **Triggers queue only while a CDN is configured** (`web_cdn`, which
  `web.drain_purges` sets): a site without one pays nothing for them.
- **Members get their shell on the app's own pages** (the home above all),
  guests' HTML elsewhere; the app keeps the guests' HTML on screen until the
  member's own page has arrived.
- **Link previews' pictures go through `/og/<media id>`**, a redirect to a
  freshly signed copy while guests may see the item.
- **Query strings answer the shell**, but a link's tracking: one CDN entry a
  path, and blocks that read the query are the app's.
- **A page about something is the shell when its subject refuses a guest**;
  other failed blocks are left out. A restricted profile counts as refused,
  so a profile closed to the public is never indexed.
- **Purges go through a queue drained into events**: triggers see every path
  that changes a row, as the caches' do, and the subscriber dedupes by
  `Envelope::id` with a table, which `run_pending`'s second delivery proves.
- **Sitemaps are named by their first id**, found in one pass for the index,
  which each node keeps an hour; they hold the kinds with pages here, by the
  guests' visibility rule, and the layout's pages that name nothing.
- **Not purged: counts, reactions, list pages' new items**; they wait out
  `s-maxage` (a minute).
- **Redirects reveal that an old id exists**, as UNA's pages did, so members'
  old links to private items keep working ([above](#redirects)).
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
- **The build is announced by the processes that serve pages** (round 2),
  when they start and stop, not by the drain: a worker never reads the build
  (`una worker` serves no pages), so the drain can't know it. Tests call
  `announce_build` and `retire_build` themselves, since the test app's
  background tasks mustn't write while a test counts queries.
- **Sitemaps are answered only at the index's starts and kept by the node**
  (round 2), up to 64 MB of them; past that the oldest are made again when
  asked, which the CDN's hour mostly saves.
- **The app's own router** in place of Solid Router (round 2), to hold the
  takeover to the 50 KB it had then; the alternatives are under "Open questions".
- **Addresses the server answers itself are handed to it** (round 3). The
  router leaves to the browser `/api`, `/docs`, the health checks,
  `/robots.txt`, `/sitemap.xml`, `/sitemaps/`, `/og/` and any `.php` path
  (UNA's `page.php` and `index.php`); every other in-page link it follows,
  and one the layout doesn't know (`404` or `not_resolvable` from
  `/layout/resolve`) is loaded from the server once, by reloading the entry
  the page made (`fromServer` in `router.tsx`; `location.replace` to the
  same address, round 3's way, loads nothing when the address has a
  `#fragment`, which left such a link on an empty page), which answers its
  `301`, its file or the app. Imported posts keep UNA's links as they were,
  so `/persons-home` or `/view-persons-profile/ana` clicked in the page
  lands where a full load would. Only a page that moved in the page does
  this, and the load it starts is a first load, so a path the server
  answers with the app shows the not-found page after one load and can't
  loop. Chosen over listing every
  shape of `redirect.rs` in the bundle, which would drift from it and cost
  the first load bytes; the price is one wasted `/layout/resolve` and a
  reload for such a link, and for a link to nothing. The page's title effect
  ignores a failed page (its boundary shows it), which had printed the
  `not_found` problem as an uncaught error on every in-page link to nothing.
- **Sitemaps answer only their exact paths, and a start is made at most once
  an hour** (round 3), so neither spellings a CDN keys apart nor a rotation
  over more starts than a node holds reach the database more than one pass
  an hour. Holding every sitemap the index names was the other way; it would
  hold 5 MB a start in every node, unbounded as the site grows.
- **A sitemap dropped for room is made again, not refused** (round 4).
  Round 3's once-an-hour rule answered `503` for the rest of the hour for a
  start a node had made and dropped, so on a site with more sitemaps than a
  node keeps, anyone asking for each start once an hour kept most of them
  from its crawlers, and without a CDN a second crawler got the same with
  nobody trying. What a rotation over more starts than fit can cost is now
  bounded by waiting: a node makes two sitemaps at once and each start once
  for all who ask. Memory stays bounded as before by what is kept, and
  sitemaps dropped while an answer is sending them count too. Not done:
  keeping the bodies compressed, which would keep some eight times as many
  in the same 64 MB and need the answer to negotiate its encoding itself.

## Open questions

- ~~A deploy that changes the web build leaves pages a CDN keeps naming the
  old build's chunks~~: una-rs purges `site` for a new build since round 2
  ([above](#purging)).
- Counts and reactions aren't purged ([above](#purging)).
- **The router, for the user to pick** (round 2). The app's own router, in
  place of Solid Router, brought the takeover from 54.7 KB to 46.0, under the
  50 KB it was held to then. Alternatives: (a) keep the app's router (what this does; it does what the
  app used of Solid Router, and stage 4 adds to it only what a route needs,
  such as route parameters); (b) go back to Solid Router and take the
  takeover to the 54.7 KB measured with it; (c) Solid Router
  with the takeover deferred until the page is idle, the server's HTML on
  screen until then, which keeps the takeover off the budget but leaves the
  page without the app's frame and sign-in for longer on slow phones.
- An item's friendly links need the importer to keep `sys_seo_links`.
