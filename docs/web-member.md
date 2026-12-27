# The member app (web client stage 4)

The Solid app in `web/` answers signed-in members' pages route by route,
behind a gate, while NEO web keeps answering the rest. This document is the
design pass made before each group of screens (what UNA and NEO do there, the
job, the patterns weighed, the one built) and the reference for what is
built. Slices add their sections; 4a (23 November 2026)
is the gate, the feeds and the item view. The writes that sit in them (the
composer, the comment thread, the action bar) are 4c's
([web-member-compose.md](web-member-compose.md)) and notifications 4b's
([web-member-notifications.md](web-member-notifications.md)); the three were
joined the same day, and "Where the writes sit" and "The socket" below say
how.

Code: `crates/una-web/src/gate.rs`, `web/src/app/gate.ts`,
`web/src/member/` (`page.tsx`, `feed.tsx`, `item.tsx`, `parts.tsx`,
`viewer.tsx`, `store.ts`, `model.ts`, `scroll.ts`, `seams.tsx`,
`elsewhere.tsx`, `member.css`), `web/scripts/test-member.mjs`,
`web/scripts/e2e-member.mjs`.

## The gate

**The job.** While the member app is built, a member must never land on a
half-built page: an address the Solid app doesn't answer yet goes to the
client that does.

`[web] member_routes` is the list of pages the Solid app answers for a
signed-in member, in the layout's pattern syntax (`/posts/{id}`: text
segments, and `{name}` for any one segment; a trailing `/` aside).
`[web] neo_url` is the other web client. Guests are never gated (their pages
are the ones una-rs renders, [web-public.md](web-public.md)), nor is anyone
on the app's own pages: `/sign-in`, `/auth/callback/…`, `/recover-account`,
`/sign-up`, `/forgot-password`, `/reset-password`, `/verify-email`,
`/studio…`.

- **One source.** The list is the configuration's. Every HTML answer carries
  it, `<script type="application/json" id="una-web">{ member_routes, neo_url }</script>`
  after the app's element: the plain shell, a page rendered for guests and a
  member's shell alike, so the app has it with the page and asks nothing.
  The shell's `ETag` is of the build and of what it carries, so another list
  is another tag. The server reads the same list for its own answer (below).
  Both matchers are held to one set of cases,
  `web/scripts/fixtures/member-routes.json`, by `cargo test -p una-web` and
  `npm test`; a Rust test also reads `web/src/main.tsx` so the app's own
  pages are the routes its entry names.
- **The server.** A `GET` or `HEAD` for a page outside the list, from a
  browser whose session cookie is a session (`GET /me` in this process
  answers 200), with `neo_url` set: `302` to `neo_url` + the path + the
  query, `Cache-Control: private, no-store`, `Vary: cookie`. Checked after
  the build's files, what search engines read and UNA's old addresses, so
  none of those is ever redirected. A guest, and a browser with a cookie
  that is no longer a session, get their page as before.
- **The app.** A member's pages are `web/src/member/page.tsx`. On a path
  outside the list, with `neo_url`, it shows `elsewhere.tsx`:
  `location.replace` to the same address there (path, query and fragment).
  Without, the page is asked for as any other is (the shell came with it, or
  the layout is asked) and none of it drawn: it says "Not here yet" when the
  site has a page there, and "Page not found" when it has none or what it is
  about isn't there. The page being left, one the app answers or not, stays
  until the answer has come, or 300 ms ([web-transitions.md](web-transitions.md),
  "Ready to draw"), but for the app's own screens (settings, messages), which
  give way to a blank page at once, as on any move from them. Only the last
  address's answer is drawn. A page that can't be asked for says why
  under a heading of its own, with Try again. This is for addresses reached
  inside the app; a first load is the server's redirect, or its `404`
  ([web-public.md](web-public.md), "Addresses with no page").
- **No open redirect.** `neo_url` is the operator's: it must be an `http` or
  `https` address with a host and at most a path (no sign-in, query or
  fragment), or no process starts. The redirect is that address with the
  request's own path after it, and a path starts with `/`, so nothing in a
  request names another host (`//evil.example`, `/@evil.example`,
  `/%2F%2Fevil.example` and `/\evil.example` are all paths at `neo_url`'s
  host; tests on both sides). The app checks the address's shape again
  before using it.
- **Defaults.** `member_routes`: what this slice builds, `/`, `/updates`,
  `/trends`, `/people/{id}` (4d's `/profiles/{id}` until 4g), `/groups/{id}`, `/feed-posts/{id}`,
  `/posts/{id}`, `/discussions/{id}`, `/photos/{id}`, `/videos/{id}`,
  `/files/{id}`, `/albums/{id}`, `/events/{id}`, each of those kinds'
  `/{kind}/new` and `/{kind}/{id}/edit` (the layout's forms,
  [web-member-forms.md](web-member-forms.md)), each kind's list
  (`/posts`, `/discussions`, `/photos`, `/videos`, `/files`, `/albums`,
  `/events`; its header's tabs, `/posts/popular`, are one segment deeper,
  as an item is), 4b's `/notifications`
  and `/settings/notifications`, 4d's `/people`
  ([web-member-profiles.md](web-member-profiles.md)), and 4e's `/groups`,
  `/groups/new` and a group's `/about`, `/members`, `/content`, `/edit` and
  `/join` ([web-member-groups.md](web-member-groups.md)), and 4h's
  messenger, `/messages`, `/messages/new`, `/messages/saved`,
  `/messages/search`, `/messages/{id}` and `/messages/{id}/details`
  ([web-member-messenger.md](web-member-messenger.md)), and 4j's `/search`
  ([web-member-search.md](web-member-search.md)), and 4k's `/settings`,
  `/settings/account`, `/settings/security` and `/confirm`
  ([web-member-settings.md](web-member-settings.md)), and `/invite`,
  `/request-invite`, `/contact` and `/unsubscribe`
  ([web-member-forms.md](web-member-forms.md), "Forms with an outcome"),
  and `/about`, `/terms` and `/privacy`.
  `neo_url`: empty. So
  out of the box a member on a page the site has and the app hasn't built sees "Not here yet";
  a site that runs NEO web sets `neo_url`. A slice adds its routes to
  `MEMBER_ROUTES` in `crates/una-web/src/lib.rs` and to `una.example.toml`.
- **Pages with a route of their own.** Most of a member's pages are the
  catch-all's, gated in `member/page.tsx`. One the entry names itself
  (`/notifications`; `/settings/notifications` too until 4k moved it into
  settings, through the catch-all) is gated by the wrapper it
  is shown in (`notifications/members.tsx`), by the same list, and must be
  in the default list: `the_apps_own_pages_are_the_routes_its_entry_names`
  reads `web/src/main.tsx` and fails for a route that is neither one of the
  app's own pages nor in `MEMBER_ROUTES`.

A page without the element (`npm run dev`, a build whose shell has no place
for data) gates nothing.

### Patterns weighed

| | For | Against |
|---|---|---|
| **A. The list in every HTML answer, the redirect at the server and in the app** (built) | No request to learn it; a first load never downloads an app that would only send the member away; one list | Every HTML answer grows by the list (about 250 bytes); the shell's tag now depends on the configuration |
| B. The list in `GET /layout/navigation` | Asked at boot already, and again when who is signed in changes | The layout module would read `[web]`; a first load still downloads the app before leaving; a navigation cached by a CDN could go stale |
| C. A catch-all in `layout/resolve` answering "elsewhere" | The app needs no list at all | A request per navigation to learn what the list already says; the API would know about a web client's rollout |

## What a member's page is

**What UNA and NEO do.** UNA's pages are built in Studio from blocks; NEO
renders `GET /layout/resolve` block by block. Stage 3 made the Solid app do
the same for guests.

**Built.** A member's page is the layout's page for them: the gate, then
`GET /layout/resolve` (or the copy the shell carried in `una-first`, which
now carries the home's too), drawn as a main column and a side column
(cells named `side…`, `left…`, `right…`; one column under 960 px). Each
block is shown by what fits it: a `timeline.*` block is a live feed, an
item's block (`posts.view`, `timeline.feed_post`, …) is the item view,
`social.comments` is the comments' seam, and every other kind is the
component stage 3 gave it. A kind with no component yet isn't shown (guests'
pages list such kinds by name; a member's shouldn't show code names). The
home keeps stage 2's facts (roles, the live state, the profile switch) at
the top of its side column, after the feed on a phone; who is signed in is
the header's account button, not a card of its own.

Studio's page builder therefore keeps deciding what is on a member's home,
a profile's page and an item's page, with no list of screens in the app.

| | For | Against |
|---|---|---|
| **A. The layout's page, with member components for its blocks** (built) | Studio keeps deciding what is where; the first page of every list comes with the page (no request per block); the same registry as guests' pages | A page is only as good as its blocks' components; a block the app has nothing for is a hole |
| B. Screens of the app's own (`/feeds/home` asked directly) | Each screen designed as a whole | Studio's pages stop meaning anything for members; a second set of screens to keep in step with NEO's |

## What the page draws first

**The job.** A page that moves while it is read loses the reader's place
and takes presses meant for something else. On 24 November the home's
"Write a post…" line came in after the page on every load, the first and
every one after, and pushed the feed down.

**What moved, and why** (each found by the layout-shift check below, which
prints what moved and from where to where):

1. **The composer** was a lazy chunk inside the feed block (`ComposerSlot`
   in `feed.tsx`), asked for once the feed was drawn, and drew nothing
   until `GET /forms/timeline.post` answered (its `allowed`): two round
   trips after the page, on a repeat visit too, since the request isn't
   cached. A kept draft also opened it as it came.
2. **Plurals.** Every count is a plural ("1 comment", "2 profiles", "0
   unread"), and `t()` answers nothing for a plural until the message
   renderer (`app/message.ts`, a chunk of its own) has come. On a first
   load the bar's comments link, the home's profile list and its unread
   line were drawn empty and grew.
3. **Chunks with fallbacks.** A profile's header, a group's header, People,
   the group list and the thread are chunks of their own, each drawn first
   as its fallback (the guests' version) and then replaced. The profile
   header asked for its connections once drawn, and its counts widened its
   section links.
4. **The bar** drew a button for the other reactions only once `GET /reactions`
   answered, and every button after it moved.
5. **On a phone** the account button's unread badge came from the socket
   after the bar was drawn and widened it.

The page itself is drawn by the app from the data the shell carries (no
hydration, [web-public.md](web-public.md), "The takeover"), every load; that
alone moves nothing, as the frame has no footer and an empty `<main>`
filling moves nothing above or beside it. What moved was 1 to 5 arriving
after the first draw.

**The rule: what a page draws first is what it ends with, at the same
size.**

- A part whose code is a chunk of its own is either drawn by the page
  itself in its final size, closed, with its code asked for on intent (the
  composer's line), or waited for before the page is drawn.
- A page is drawn once what its first view needs is in (`prepare` in
  `member/page.tsx`): the message renderer; the chunks its blocks are shown
  by (a profile's and a group's header, People, the group list, the
  thread); and what a header shows in its first line (a profile's
  connections, handed to the header, which then doesn't ask). At most
  `PREPARE_MS` (3 s): past it the page is drawn with the fallbacks, as
  before. Until then its place is empty; a link inside the app keeps the
  page it leaves until the next one is ready, and Back's held page waits a
  microtask for chunks it already has.
- What arrives later and could change a size reserves its room or starts
  from the likely answer, or takes none: the other reactions open over the
  page (`social/react-button.tsx`), so whether the site has any doesn't
  change the bar; the phone's account badge sits on the button's
  corner, as the bell's does.
- A new block shown by a chunk of its own goes in `prepare`; a new lazy
  part that opens on a press draws its closed state itself.
- One page per entity: a profile's and a group's sections are sections of
  its layout page, which stays with its header while the address moves
  between them; only what is under the header changes
  ([web-member-groups.md](web-member-groups.md), "One page per group").
- A page this tab holds is drawn at once when a link leads back to it, its
  feeds as they were left, and asked for again behind it: new posts wait
  behind "N new posts", and only a page whose blocks or whose other blocks'
  answers changed is drawn anew (`revalidate` in `page.tsx`, `refreshed` in
  `store.ts`). Since stage 5.4 an item's, a profile's and a group's page is
  a view the store keeps: one this tab doesn't hold is drawn from the
  store's copy the same way, and rather than asked for again it is held, so
  the change stream answers what changed since; what it answers goes in
  place, its item, comments and feeds without a new draw
  ([web-offline.md](web-offline.md), "Pages from the store").
- A page's draw goes through `arrive` (`member/morph.ts`), so a navigation's
  view transition takes it in its picture when it comes in time, and never
  holds a frozen page while it waits ([web-transitions.md](web-transitions.md)).

**The composer is a block of its own** (`timeline.post`), as UNA's: its
Timeline has a "post to timeline" block (`get_block_post_home`,
`get_block_post_profile`) beside the view block, on the home, profile and
group pages, placed by the page builder like any other. The timeline module
declares it (`modules/timeline/src/lib.rs`); its endpoint, `GET
/feeds/composer?id=` (`getComposer`), answers where a post written there
goes, by the same check a post into a group makes: the acting profile's
own timeline on the home and on its own page (`context_id: null`), a group
it may post into on the group's page (`context_id`: the group), and a
refusal anywhere else (`404` on another profile's page, `403 not_a_member`
or `admins_only`, `permission_denied` without `timeline.post`, `401` for
guests), which the member app, guests' pages and NEO all leave out. The
rule that lived in the client (`postsInto`) is now the server's, for every
client. Migration `20261125000100` puts one above the timeline on the
starting site's home, person's, organization's and group's pages, where
they are still as seeded. Studio places, moves and removes it as any block.

In the app it is `PostBlock` (`member/seams.tsx`, in the member's chunk):
the closed line, the acting profile's avatar and "Write a post…", or the
start of the draft kept for that place (the composer no longer opens by
itself for one; pressed, it opens with it and says so). Its code
(`compose/composer.tsx`) is asked for when the pointer comes over the line,
on focus and on a touch; pressed, the composer takes the line's place (the
line stands while its code comes), and closes back to it when the post is
sent or discarded, with focus on the line. A post written goes on top of
every open feed it belongs in, as before (`social/bus.ts`). On a group's
page it isn't drawn once the stream says the viewer may no longer post
there; joining and leaving ask for the page again, which answers it anew.
The composer shows as soon as it is opened and goes only if
`GET /forms/timeline.post` says the viewer isn't `allowed`.

NEO draws its own composer above the feed and leaves out kinds it has no
view for, so the new block changes nothing there.

| | For | Against |
|---|---|---|
| **A. The composer a block of its own, its closed line drawn with the page** (built) | UNA's model: Studio places it; the feed is only a feed; the server decides where one may post, for every client; nothing to wait for | A migration for the starting site's pages; a site that composed its own pages adds it by hand |
| B. Keep it in the feed, with a static closed line | No API change | The feed block keeps a job that isn't its own; Studio can't move or remove it; the may-post rule stays in each client |

**The check.** `web/scripts/e2e-layout.mjs` (`E2E_ONLY=layout` alone; in the
whole run after search, as the owner): the home, the viewer's own profile
and someone else's, a group, an item and the messenger at 1280 px, and the
home at 390 px, each loaded with an empty cache and again with a warm one,
every response 120 ms late so chunks come one after another as over the
internet. A `PerformanceObserver` for `layout-shift`, installed before any
script of the page (`e2e.mjs`), sums every shift no input caused (stricter
than CLS, which keeps the worst window), and a page fails above **0.02**,
printing what moved and its rectangles before and after. It makes no
account.

| Page (first load / repeat visit) | Before (24 November) | After |
|---|---|---|
| The home | 0.017 / 0.025 | 0 / 0 |
| The viewer's own profile | 0.034 / 0.011 | 0 / 0 |
| Someone else's profile | (not measured) | 0 / 0 |
| A group | 0.0095 / 0.0019 | 0 / 0 |
| An item | 0.0002 / 0.0002 | 0 / 0 |
| The messenger | 0 / 0 | 0 / 0 |
| The home at 390 px | (not measured) | 0 / 0 |

## Feeds

**What UNA does.** One timeline module with views (feed, outline) and a
"Load more" button or infinite scroll by setting; new posts are inserted at
the top as they arrive or announced by a "new posts" notice, by site
setting; Back from an item reloads the feed from its top. **What NEO does.**
An infinite list per block (React Query), pull to refresh on native,
refetches when a realtime hint arrives, and keeps the list while the tab
lives.

**The job.** Read what the people and groups you follow posted, without
losing your place: older posts come as you go down, newer ones don't push
what you're reading away, and coming back from an item finds the feed where
you left it.

**Built** (`feed.tsx`, `store.ts`, `model.ts`):

- **A keyset-paged list.** The first page is the block's `data`, which came
  with the page. Older pages are the block's own `endpoint` with its
  `next_cursor`, asked for when the "Load older posts" button comes within
  600 px of the view, and by the button itself, which is always there: a
  real `<button>`, `aria-disabled` while loading. Pressed (keyboard or
  pointer), focus follows to the first of the older posts, since the button
  has moved below them; loaded by scrolling, nothing moves. A polite live
  region says how many came, and "That's everything." at the end. An
  activity already shown isn't shown twice. Only the main column's feed
  loads by scrolling; a side column's (Popular now) has the button alone.
- **Cards from the prebuilt documents.** Each activity is what the feed
  answered: a page of twenty is one request and a card asks for nothing
  (the browser check counts). Kinds the API serves today: `feed_post`,
  `post`, `discussion`, `event`, `album`, `photo`, `video`, `file`. A card
  shows who reposted it over the item with its own author, a chip for
  pinned or promoted and for the kind (but a feed post), the author (or
  "Anonymous"), when (how long ago for a week, then the date, the whole
  moment in `title` and `datetime`), who may see it when that isn't
  everyone, the title as a link, the body (the sanitized `body_html`, else
  the text; long ones fade out at 22 lines, the item's page has it all),
  pictures as a grid of links to the item, video and sound with the
  browser's controls (`preload="none"`), files as download links with
  their size, a poll as it stands, link previews, the views in words, and
  the action bar, whose controls carry the other counts. A kind the app has no word for is the same plain
  card under a chip that names it ("Other: course").
- **Cards or a list, the reader's choice.** The main column's feed has a
  switch over it, two icons for Cards and List, named by their tooltips (`feed-density.ts`; kept per browser as
  UNA's `bx-tl-feed-unit`, `default` or `compact`, the same in every tab).
  List draws each activity as a row on one card, as Discussions draws its
  threads and the messenger its conversations: the author's picture, the
  title (else the start of the text, else the kind) as the item's link,
  the kind and pinned or promoted as pills, who reposted it, the author,
  when, the comments and reactions, and the item's first picture (an
  image, a video's poster, a link's preview) at the row's end. What a
  reader does with an item is on its page; a row carries no action bar.
  This isn't the app-wide compact density (`data-density`), which only
  tightens whatever is drawn, cards or rows. A side column's feed (Popular
  now) has no switch: it is always that column's narrow rows, as the other
  lists there, for guests (`templates/blocks/feed.html`, told it is in a
  side column) and members alike. Posts not yet on the server take the
  view's shape too, so the server's item takes their place without a move.
- **New items wait behind "N new posts".** The home feed (`timeline.home`
  and `timeline.for_you`) tells the change stream its newest entry (`heads:
  { home }`); when a followed profile posts, una-rs's hint makes the socket
  run a round and the frame carries the new entries, which are held aside.
  A button, sticky under the bar, counts them ("2 new posts", said once in
  the live region); nothing being read moves. Pressed, they go to the top,
  under pinned and promoted activities, and focus goes to the first. `gap`
  (more arrived than a round carries) and `reset` turn the button into "New
  posts", which reads the feed again from its top. No request is made on a
  timer anywhere in the member app (a unit test reads the sources for one).
- **Held activities stay current.** Every activity shown is told to the
  stream as held, with its version (`hold`, one message per page, batched
  50 ms; `release` when a feed is dropped). A change comes back rendered and
  replaces the card (counts, an edit); a **tombstone** takes the card out of
  every feed, shown or waiting, and marks its item gone.
- **Back keeps the feed and the place.** The store keeps the feeds read in
  this tab (8, by endpoint, least recently opened first out) and the pages
  resolved (24). A page reached by Back or Forward is the one held, with
  its feeds as they were left, every loaded page of them, and nothing is
  asked for; the scroll is put back by `scroll.ts`, which remembers it per
  history entry (the browser's own restoration runs before the content is
  back). A page reached by a link is asked for again and its feeds start
  from the fresh first page. A grid of pictures has its shape before the
  pictures load, so the page is as tall as it was.
- **Profile, group and public feeds.** `/people/{id}` (and
  `/organizations/{id}`; `/profiles/{id}` before 4g) and `/groups/{id}`
  are the layout's pages: the header block as stage 3 drew it (a profile's
  is 4d's member header now, [web-member-profiles.md](web-member-profiles.md)), and
  `timeline.profile` as a live feed paging by `/profiles/{id}/timeline`.
  `/updates` is `timeline.public`, `/trends` `timeline.hot`.

### What the stream doesn't carry yet

`POST /sync` and `hello` answer one list, `home`
([sync-design.md](sync-design.md), "Not yet in the stream": group and
profile feeds). So on a profile's or a group's timeline and on the public
feed, "N new posts" counts only what also reaches this member's home stream:
posts by people and groups they follow, and their own (`belongs` in
`model.ts`; an entry counts only when it is newer than everything the feed
has). A stranger's public post doesn't arrive on `/updates` until the page
is opened again. The hot feed is ranked, so nothing arrives in it. Closing
this needs lists for `public` and `profile:<id>` in the timeline's
`SyncSource`, and a hint that reaches a connection showing them; it is
server work this slice didn't take (open question 1).

### Patterns weighed

| | For | Against |
|---|---|---|
| **A. Paged list, auto-load near the end plus a button; new items behind a counted button** (built) | What is read never moves; one control works for pointer, keyboard and screen reader; the count is honest (it is the stream's entries) | One more press to see new posts; the page grows without bound in a long session |
| B. New items inserted at the top as they arrive (UNA's live setting) | Nothing to press | Moves what is being read, and focus with it; WCAG 2.2.2 and 3.2.5 trouble for readers who can't hold their place |
| C. Numbered pages ("Older", "Newer" as links) | Each page has an address; memory is bounded | A keyset cursor isn't an address a person can share; reading across a page break loses the thread |
| D. ARIA `role="feed"` with its key contract (Page Down between articles) | The pattern screen readers document for endless lists | Few readers implement it as documented, and it takes Page Up and Page Down from the page; a list of articles and a real button is plainer. Worth a test with screen-reader users (open question 3) |

## The item view

**What UNA does.** Each module has its own view page (a post's, a photo's)
with its own menu, votes and comments; a timeline post opens in a popup or
its own page. **What NEO does.** The layout's page for the item, blocks by
kind, fetched when opened.

**The job.** Read one item whole, see who it is for and what happened
around it, and get to what you may do with it.

**Built** (`item.tsx`, `viewer.tsx`, `page.tsx`):

- **One view for every kind.** The page's item block (`posts.view`,
  `discussions.view`, `photos.view`, `videos.view`, `files.view`,
  `albums.view`, `events.view`, `timeline.feed_post`) becomes one shape
  (`Shown` in `model.ts`) and one component: the kind, that it is a
  draft, scheduled or hidden (to those who may see one), and a discussion's
  marks (pinned, locked, resolved) as chips, the title as the page's `h1`
  (a feed post, which has none, is named by its first 80 characters, to
  the tab and to a screen reader), the author and when, who may see it, an
  event's time (in its own time zone), place, online link and how many can
  go, the body, what is attached (a video on another site is a link to it,
  unless a preview of that link is shown), the poll, link previews, the
  counts and the action row's place. The layout's other blocks follow as
  they are: comments, an album's items, an event's attendees.
- **What the viewer may do** is what the API answered for them:
  `viewer.can_edit`, `can_delete`, `can_comment`, `can_react` (and the
  activity's `can_repost`) are handed to the action row (`ItemActions`,
  below), which shows 4c's bar by them. Nothing is offered that the API
  didn't answer, and nothing is shown of an item the API refused.
- **Never a blank frame.** A card's time and title lead to the item's page.
  While `GET /layout/resolve` is on its way, the page shows what the feed
  held of that item, in the same component, marked `aria-busy`; the whole
  item then takes its place. Opened by its address with nothing held, the
  page keeps its room until it comes.
- **The media viewer.** A picture on the item's page is a button that
  opens the viewer: the browser's own modal `<dialog>` (focus kept inside,
  the page inert, Escape closes, focus back on the picture), one picture at
  a time at its large size, "Picture 2 of 5" in a live region, Previous and
  Next as buttons and as the arrow keys (mirrored right to left), Home and
  End, a download link. Its code is a chunk loaded on the first press. In a
  feed a picture is a link to the item instead.
- **Not there.** An item the API answers `404` for (it never was, or it
  isn't this viewer's to see: the API doesn't tell them apart, on purpose)
  is the not-found page, with nothing of it shown, and so is its edit
  page, whose form is all it has (`noForm` in `page.tsx`). One this tab
  had shown (a feed held it) that the API no longer answers, or that the stream sent
  a tombstone for while its page was open, is "No longer available": the
  page changes by itself, its card leaves every open feed, and Back and
  Forward keep saying so. A feed post's page holds its activity, so its
  counts stay current too; other kinds' pages are as they loaded (only
  `activity` is an entity of the stream).

### Patterns weighed

| | For | Against |
|---|---|---|
| **A. The item's own page, started from the feed's copy** (built) | An address to share and to come back to; Back is the browser's; the layout decides what surrounds it | A navigation, where an overlay would keep the feed on screen |
| B. An overlay over the feed (UNA's popup) | The feed stays under it | Two ways to show an item (the overlay and the page for a direct visit); focus, scroll and Back in a modal over an endless list; phones get a page anyway |
| C. Expand in place in the feed | No navigation at all | Comments and an album's items inside a feed's card make the feed unreadable; no address |

The viewer weighed UI SDK's dialog (already wrapped in `ui/dialog.tsx`)
against the browser's `<dialog>`: the native one has the focus trap, the
inert page, Escape and the return of focus built in, needs no UI SDK chunk
(25 KB shared), and is styled by the page's own CSS under the site's CSP.

## What the page keeps

`store.ts` holds, for the life of the tab: activities by id (one copy
however many feeds show it, at most 2,000, the server's limit on holds),
the feeds read (by endpoint), the pages resolved, and which items the stream
took away. Signing in as another profile forgets all of it. Each is kept as
it is now and as a signal, because a signal written in Solid 2 reads as
before until the next flush.

## The socket

There is one socket, and one way for a module to keep something in step with
it, in `web/src/app/realtime.ts` (a chunk loaded once someone is signed in;
`app/live.ts` keeps only the socket's state and the badges, which the first
load reads):

| Call | What it is for | Who uses it |
|---|---|---|
| `hold({ type, id, version })` | Says a page shows an entity, and returns how to let go. Held by two, it is released when both have; held again at another version (the API answered it anew), the server is told that one. Holds made in the same moment go out as one `hold` message, releases as one `release`, and everything held is said again in every `hello`. | The store, for every activity a feed or an item's page shows; the comment thread, for the activity of the item it is under. |
| `keepList(name, head)` | Says a list is shown (`home`) and how to read its newest entry; `moved()` on what it returns says the head changed otherwise than by the stream. | The store, for the home feed. |
| `onChange(listener)` | Each change to a held entity, as it is now or `gone`. | The store (a card replaced, a tombstone); the thread (a comment's count is part of the activity's version, so it reads its newest page again). |
| `onFrame(listener)` | Every frame whole, after the socket took its cursor and badges and `onChange`'s listeners heard: a `sync` frame's `lists` and `reset`, changes to what nobody holds, and hints. | The store (`lists.home`, `reset`); the notifications' store (its changes, `notifications_read`, the first frame after a `hello`). |

The three slices each read the socket their own way (4a a `stream` object in
`live.ts` that one keeper filled, 4b `onFrame`, 4c `hold` and `onChange`).
What is here is 4c's registry with 4a's batching and heads and 4b's frames:
the registry counts holders, so the store letting an activity go (a feed
dropped from the eight kept) doesn't release one a thread still holds, and a
tombstone ends every holder's hold at once. A listener that throws stops
neither the socket nor the others.

## Where the writes sit

`web/src/member/seams.tsx` puts 4c's parts in the member's page:

| Component | Where | What is in it |
|---|---|---|
| `PostBlock` | Where the layout has `timeline.post` (`page.tsx`): above the timeline on the home, the viewer's own profile and a group they may post into | The composer's closed line, drawn with the page, and the composer (`compose/composer.tsx`, its own chunk, asked for on intent) in its place once pressed, with the group as `contextId` where the block's answer names one ("What the page draws first"). Until 24 November it was `ComposerSlot`, inside the feed. |
| `ItemActions` | The last row of a card (`FeedCard`) and of the item view (`ItemView`) | The bar (`social/actions.tsx`, part of the member's chunk, since every card has one): react and the other kinds, votes on a discussion's own page, the comments' count as a link, repost, save, and the menu (Edit for a feed post, Delete for a kind the app knows how to delete, Report for someone else's). The row still says what the API allows in `data-can-…`. Edit opens the composer in the item's own place, over its text (`ItemEdit`), and gives focus back to the menu when it closes. |
| `ItemPoll` | Where an item's poll is, on its card and its page | The poll to vote in, then its results, live by the stream; Remove for the item's author (`social/poll.tsx`, stage 4f, in the member's chunk). |
| `ItemComments` | Under the item, in `<div id="comments">`, where the layout has `social.comments` (`page.tsx`) | The thread (`social/thread.tsx`, its own chunk), started from the block's first page of comments, with `canComment` from the item and the activity that shows the item when this tab holds one (the page's own for a feed post, else the one a feed's card held), so comments arrive by the stream. Until its code has come, the comments are shown as guests see them. |

What a write changes reaches the lists through `social/bus.ts`, which
`store.ts` hears: `posted` puts the viewer's new activity at the top of
every open feed it belongs in, shown at once (`arrived`); `changed` (an
edit) replaces the card (`keep`); `deleted` takes every activity that shows
the item out of every feed and marks the item gone (`removed`), so its own
page becomes "No longer available" and Back finds the feed without it.
Nothing is asked for again; the stream says the same a moment later and
changes nothing more. The bar follows the page's copy of the item when the
stream answers it anew (someone else reacted or commented), unless a press
of its own is on its way. Its comments' count also follows the thread under
the item: a comment sent or deleted there, or one the thread hears of from
the stream, has the thread count the item's comments again
(`GET /content/{id}/social`, or the activity the stream brought) and say so
on the bus (`counted`), since the page's copy of an article, a discussion or
an event isn't answered anew when only its comments change. Where this tab
holds no activity of the item, others' comments reach the thread, and the
count, when the tab is shown again.

A poll is `ItemPoll`, in the item's place on its card and its page: the
poll to vote in (`social/poll.tsx`, stage 4f,
[web-member-compose.md](web-member-compose.md), "Stage 4f: polls and who
reacted"), with Remove for the item's author.

A guest's pages have none of this: the blocks in `web/src/blocks/` are as
stage 3 left them, since a member's page never goes through them for a feed,
an item or its comments.

## Server changes

Only the gate and one line for the home:

- `[web] member_routes` and `[web] neo_url` (`WebConfig`,
  `una.example.toml`), `crates/una-web/src/gate.rs`, the `una-web` data in
  every HTML answer, the `302` for a member elsewhere.
- A member's shell at `/` now carries the layout's page for them
  (`una-first.page`), as on every other page: their home is the layout's
  with their feed, and its first view needs no request.

No route, schema, query or migration changed; `openapi.json` and `.sqlx/`
are as they were.

Since 24 November ("What the page draws first"): the block kind
`timeline.post` and its route `GET /feeds/composer` (`getComposer`, the
timeline module, no query of its own: the group's posting check), migration
`20261125000100` putting the block on the starting site's pages, the
importer mapping UNA's `get_block_post_home`, `get_block_post_account` and
`get_block_post_profile` to it, and `openapi.json` and the client's types
regenerated.

## Budgets and checks

`npm run budget`, 23 November 2026: first load **42.4 KB** (42.0 before;
gate 50): the entry gained the member route and the gate's matcher. Takeover
48.4 (gate 50), first view 48.9 (gate 57). The member app is one lazy chunk,
`page` (11.7 KB gzip with 1.9 of CSS), which guests never load; the viewer
is another, loaded on the first press.

`npm test` runs `scripts/test-member.mjs` (21 tests: the gate's cases, the
feed list, items, and the sources). `cargo test -p una-web`: the gate's unit
tests and two page tests (every answer carries the list; a member elsewhere
is redirected, guests, stale cookies, files and other methods aren't).

The browser check (`scripts/e2e-member.mjs`, run by `e2e.mjs`;
`E2E_ONLY=member` runs it alone), 89 checks of the run's 369 of 369 on 23 November
2026: the gate for a guest and a member, by a
load and by a link; the home from the shell with no request; a card for
each kind, a poll, pictures, an audience, a repost, a title with markup in
it; "N new posts" from the socket with the list and the scroll unmoved, the
live region, focus on the first shown; a tombstone taking a card out; the
public feed's pages by the button (focus, the live region, no duplicates)
and by scrolling, to the end; Back and Forward keeping every page and the
place with nothing asked for; a profile's and a group's timeline; the item
view from the feed with its request held (never blank), each kind's page,
an event's facts, the reader's own item's rights, the counts and comments,
the viewer by keyboard, a `404`, a private item, an item deleted while open
and after Back and Forward; 390 px and right to left.

After the join with 4b and 4c (23 November 2026): first load 42.9 KB,
takeover 49.0, first view 49.4. The member's chunk is 16.2 KB gzip with the
bar in it; the composer (9.1) and the thread (3.6) are their own.

24 November ("What the page draws first"): first load 43.2 KB, takeover
49.3, first view 49.7, as before: nothing was added to them (the phone's
account badge is CSS). The member's chunk is 16.8 KB gzip with the
composer's closed line, `prepare` and the moved may-post rule in it; the
composer is 4.8 and the thread 3.8.

The joined browser check is one run of `scripts/e2e.mjs` with every scenario
of the three slices: 456 of 456 on 23 November 2026 (the member app's 89,
with the composer in its slot and the bar on every card; 4c's 58 in
`scripts/e2e-compose.mjs`, `E2E_ONLY=compose` alone, now against the
member's page and with the group's composer, the list taking a post with no
request, and an item deleted on its own page; 4b's 27). Its first check
holds the server's catalog to the tree's, so nothing is stood in. It makes
seven accounts through the API, and the provider scenario two more and a
refused attempt, which is una-rs's ten sign-ups an hour from one address:
4c's writer is also the member 4b's scenario notifies. The owner signs in
eight times (eleven with `--shots`), under the ten in fifteen minutes one
email may.

## Decisions made here

- **The home keeps "who you are".** Stage 2's member home (name, roles,
  live state, profile switch) is the top of the home's side column rather
  than gone, since the browser check's member scenarios and the profile
  switch live there. It reads like a debug panel beside a feed (open
  question 2).
- **Blocks with no component are left out of a member's page**, not listed
  by kind.
- **"No longer available" needs this tab to have seen the item.** The API
  answers `404` whether an item was deleted or was never this viewer's, so
  a direct visit to a deleted item says "Page not found".
- **Dates.** A card says how long ago for a week (it doesn't tick; it is
  right when drawn), then the date in the member's language.
- **Counts are said once.** Where the viewer has the bar, its controls carry
  the reactions, comments and reposts, and the line in words keeps only the
  views; zeros aren't shown.
- **An item the viewer deletes on its own page** becomes "No longer
  available", the page a tombstone makes, rather than a line of its own.
- **A member elsewhere inside the app is `location.replace`**, so Back from
  NEO returns to the page before, not to the one that would send them away
  again.

## Not done

- New items on the public feed and on timelines of profiles the member
  doesn't follow (above).
- An event's attendees on its page: the block (`events.attendees`) has no
  component yet, so it isn't shown.
- Link previews were not seen in the browser check (the test server fetches
  none); the component is covered by reading, and by `safeUrl`'s tests.
- Video and file items were not created in the browser check (no fixture
  video); their page is the same view, covered by `fromBlock`'s tests.
- Screen readers, Safari, Firefox and touch weren't tested.
- A feed's memory in a very long session isn't bounded beyond the 2,000
  held activities.

## Open questions

1. **Lists for the public feed and for timelines in the stream**: take the
   server work (a `SyncSource` list per feed and a hint for connections
   showing it), or leave those feeds to "what reaches your home"?
2. **"Who you are" beside the home feed**: keep, slim to the profile switch,
   or drop now that the account menu has it?
3. **`role="feed"`**: worth a session with screen-reader users before the
   feed's markup settles.
4. **The home's feed** is the layout's `timeline.for_you` (home and hot
   mixed) and takes the `home` stream's entries. A site that wants a strict
   "following" feed puts `timeline.home` on the page in Studio; should the
   default home change?
