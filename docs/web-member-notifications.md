# The member app: notifications (stage 4b)

Built 23 November 2026 for stage 4 of the web client, on the frame of
[web-frame.md](web-frame.md). Slice 4a (the
`[web] member_routes` gate, feeds and item views) and 4c (the composer,
comments, reactions) are built beside it and write their own parts
(`web-member.md`); this file is the notifications' part.

It covers three things: the page `/notifications`, a quick view from a bell
in the top bar, and `/settings/notifications`. All of it is lazy: none of
its code is in the first load.

## What's where

| Path | What |
|---|---|
| `web/src/notifications/logic.ts` | Everything decided without the page, which Node runs as it is: each kind's words and target (`KINDS`, typed by the API document's union), how a list takes a change (`take`, `reveal`, `reconcile`), what a read does to the count, the time ago, the settings' switches. |
| `web/src/notifications/store.ts` | The acting profile's list, shared by the page and the quick view: pages by keyset cursor, changes from the socket, reads. |
| `web/src/notifications/list.tsx`, `notifications.css` | A row, and rows. |
| `web/src/notifications/quick.tsx` | The quick view, in UI SDK's popover (`ui/popover.tsx`). |
| `web/src/notifications/members.tsx` | A page for members: a guest is asked to sign in and brought back. |
| `web/src/pages/notifications.tsx`, `notification-settings.tsx` | The two routes, in `main.tsx`'s list. |
| `web/src/app/realtime.ts` | `onFrame`: the socket hands every frame to whoever asked, after taking its cursor and badges. The one way in for every module that reads the socket ([web-member.md](web-member.md), "The socket"). |
| `web/src/frame/frame.tsx`, `title.ts` | The bell; the unread count leading the tab's title. |
| `crates/una-web/i18n/{en,ru}.json` | `web.notifications.*`, `web.members.*`. |
| `web/scripts/test-notifications.mjs`, `e2e.mjs` (`notifications`) | The checks. |

## What UNA and NEO do

**UNA** (`modules/boonex/notifications`). A bell in the member toolbar with
a counter. It opens the Notifications page: a list of events the module
computes on each read by joining what the member follows, each a line of
HTML the owning module renders ("X commented your post"), with the actor's
picture and a date. There is no read state per event: the module keeps the
id of the last event the member saw, the counter is the number of events
after it, and viewing the page moves the pointer, so the counter clears as a
whole. Settings are a page of the account's settings: every event type under
one of four groups (personal, members followed, contexts followed, other),
with a switch for each of site, email and push; an admin sets which types
exist and their defaults in Studio.

**NEO.** A bell in the header with the count. Against UNA it opens a
dropdown with the same list (and clears the counter as it opens); against
una-rs it is a link to `/notifications`, a layout page whose `notify.list`
block lists rows ("Ana and 2 others followed you", English words in the
client keyed by kind) and posts `/notifications/read` with no ids as soon as
it shows, so everything is read on arrival. Rows aren't links. New ones show
as a "new content" snackbar that reloads the list. The settings
(`notify.settings` block) are a table a group with a switch per channel,
each saving as it is pressed, with the account's two email switches above.

**una-rs** (the API both are built on here). Notifications are rows written
when their event happens. Unread ones about the same thing are one row
(`actors` counts the people, `actor` is the latest); a row is read or not,
and `POST /notifications/read` marks some by id or all. The unread count is
the badge `notifications` in every `sync` frame of the realtime socket, and
a frame's `changes` carry each notification written, grouped into or marked
read since the cursor ([sync-design.md](sync-design.md), section 2). Each
kind is declared by its module with the type of its `data`, and the
document's `Notification` is the union of them, tagged by `kind`.

## The jobs

1. **Know that something happened**, wherever I am in the app, and roughly
   how much: the count.
2. **See what, and go to it**: who did what, to what, when; one press to the
   thing.
3. **Catch up after being away**: read back through older ones, and tell
   what is new from what I have seen.
4. **Be done with them**: the count goes away when I have looked, without
   pressing on each.
5. **Choose what reaches me and how**: per kind, on the site, by email, by
   push.

## Patterns

### Where notifications are read

**A. A page only (NEO on una-rs).** The bell, or the rail's item, is a link
to `/notifications`.
- For: one list, one place; nothing to build twice; phones need nothing
  else.
- Against: looking costs the page I am on. For job 1 and half of job 2
  ("what was that?") leaving the feed or a form is too much, so people let
  the count stand.

**B. A quick view and a page (chosen).** The bell opens a popover with the
latest six and a link to the page; the page is the whole list.
- For: a glance costs nothing and keeps my place; the page stays for
  catching up; it is what the larger social apps do, so it is known. The
  popover's code loads only when the bell is pressed.
- Against: two views to keep in step (here one store, one row component);
  a popover is poor on a phone, so there the bell gives way to the phone
  bar's item and the page (below).

**C. A panel that slides in beside the page.** The bell opens a column at
the inline end with the whole list, the page still visible.
- For: the list and the work side by side; no second, shorter view.
- Against: it takes a third of a desktop screen and all of a phone's; it
  wants its own scrolling, focus trap or not, and a place in the frame's
  layout that the rail and Studio's rail already contest.

**Built: B.** On screens of 640 px and less there is no bell: the phone
bar's item (or More, or the account menu) carries the count and opens the
page, which on a phone is the quick view.

### What marks a notification read

**A. Seeing clears everything (UNA, NEO).** Opening the list marks all
read.
- For: job 4 with no effort.
- Against: it marks ones on pages I never scrolled to, and a glance at the
  bell is taken for having read them all. Nothing new can be told from old
  the moment after.

**B. Only following a row marks it.** Each stays unread until pressed, with
"Mark all as read".
- For: exact; nothing is marked that wasn't acted on.
- Against: the count never goes down by itself. Most notifications need no
  action ("Ana followed you"), so the badge grows until it means nothing,
  or people press "Mark all" by habit.

**C. Showing marks what is shown; a glance marks nothing (chosen).** The
page marks the rows it shows, a page of rows at a time (one request a page,
never one a row), and rows marked this way keep their dot until the page is
left, so what was new can still be told. The quick view marks nothing by
opening: only a row that is followed. "Mark all as read" in both marks the
ones not loaded too.
- For: job 4 costs nothing on the page, and the count stays honest: it
  falls by what I was shown. A glance at the bell doesn't lose my place.
- Against: two rules to learn (the bell doesn't clear, the page does); a
  page left open in a background tab marks what it showed when it opened.

### How new ones arrive in an open list

**A. Put them on top at once.** Rows shift down under the reader, and under
a pointer about to press.
**B. Reload on a "new" prompt (NEO's snackbar).** Loses the scroll position
and the older pages.
**C. Keep them aside until asked (chosen).** A new one waits behind "Show 1
new" above the list and is said once in a polite live region ("1 new
notification"); pressing puts them on top and moves focus to the first. A
change to a row already shown (another person grouped into it, read
elsewhere) replaces it where it stands, though it is the newest now: a row
never moves by itself.

## What is built

**The count.** `badges().notifications` from the socket, as stage 2c's rail
and phone bar already read it. New here: the bell's badge and its name
("3 unread notifications"), and the tab's title, `(3) Home · Site` (a tab in
the background says something is new without a sound). On screens wider
than 640 px the account button no longer repeats the count: the bell
carries it. Marking read lowers the badge at once, before the stream says
so (`countAfter`); a refusal puts it back and says why. Nothing polls: the
browser check holds that a notification another account causes raises the
count with no request from the page.

**`/notifications`.** Twenty rows a page (`GET /notifications`, the keyset
cursor). Older pages come as the end of the list scrolls into view
(`IntersectionObserver`) and from a "Show older" button, which moves focus
to the first row it added. The heading has "Mark all as read"
(`aria-disabled`, not `disabled`, when there is nothing to mark, so it
keeps focus as the last one is read) and a link to the settings. Empty, it
says so; failed, the problem's words and Try again.

**A row** is the actor's picture, a sentence and a time. A notice of the
site's own has an icon in the picture's place, at the avatar's size
(`credit-card` for a payment's, `icon` in `logic.ts`); so has one of someone
who is gone (`user`) and of a kind this build doesn't know (`bell`). The sentence is
the catalog's, `web.notifications.kind.<kind>`, with `{actor}` (and
`{title}` for a discussion's reply, `{reaction}` for a reaction, worded by
`reaction.<kind>` when the catalog has it), the actor's name set off in
its own `<bdi>`; when the API grouped people into the row, the name is "Ana and one
other" or "Ana and 4 others" by una-notify's own keys
(`notify.email.actor_and_one`, `…_and_others`), which its emails and pushes
use, so all three say it the same way. The Russian follows
[i18n-russian.md](i18n-russian.md), "Notification sentences": no verb
agrees with `{actor}`. The time is `Intl.RelativeTimeFormat` in the
catalog's locale ("5 minutes ago", ticking each minute), with the date in
full as its title. An unread row has a tinted ground, a dot and the word
"Unread" for screen readers. Nothing from the API is rendered as HTML.

**A kind per renderer.** `KINDS` in `logic.ts` is typed `{ [K in Kind]:
(n: Extract<Notification, { kind: K }>) => Line }`: a kind a module
declares later is a type error there until it has words and a target, and
`test-notifications.mjs` fails when `KINDS`, `openapi.json` and the two
catalogs disagree. At run time a kind this build doesn't know (the server
is newer than the page) is a plain line naming it, "New notification:
Someone votes in your poll", by its module's own label when the catalog has
one, else the kind's name.

**Where a row leads.**

| Kind | Leads to |
|---|---|
| `graph.followed`, `graph.friend_requested`, `graph.befriended`, `invites.joined` | the actor's profile, at its type's page (`/people/{id}`; since 4g) |
| `groups.invited`, `groups.join_requested`, `groups.approved` | the group, `/groups/{group_id}` |
| `discussions.reply`, `social.comment`, `social.reply`, `social.reacted`, `social.mentioned`, `timeline.reposted` | the item's page as the API names it (`item.path`), with the comment in view: `#comment-{id}`, or `#comment-{id}-in-{parent}` for a reply (stage 4f, below); a plain row when the API names no item |
| `threads.reply`, `threads.started` | nowhere yet: a message has no page (`item.path` is null) |

**The quick view.** The bell is a plain button until pressed (`OnIntent`,
as the display settings and the account menu are); pointing at it or
focusing it starts loading the chunk. It opens UI SDK's popover, under the
bell in the top bar and beside the sidebar from the sidebar's row, with the
latest six rows, "See all" and "Mark all as read". Escape and a press
outside close it with focus back on the bell; following a row closes it.

**`/settings/notifications`** (since stage 4k a section of settings,
[web-member-settings.md](web-member-settings.md), whose screen gives it its
heading; `src/settings/notifications.tsx`). The account's two email switches
(`PATCH /me`), then a table for each of UNA's groups: a row a kind (its
module's label), a column a channel (on site, email, push), a native
checkbox with `role="switch"` in each cell the kind offers, named by its
row and column headers. A switch saves as it is pressed, one change a
request (`PUT /me/notification-settings`); while it saves it can't be
pressed again, an answer changes every switch but the ones still saving,
and a refusal puts it back and says why. A column nothing can go out on is
disabled as a whole and says why underneath (`notify.settings.email_off`,
`notify.settings.push_none`), described by that line.

**Members only.** Both routes ask a guest to sign in
(`/sign-in?next=/notifications`) and ask for nothing until then. Both are in
the gate's default list (`[web] member_routes`), and the wrapper that asks a
guest to sign in (`notifications/members.tsx`) sends a member elsewhere on a
site whose list leaves them out. The list
and the settings are the acting profile's: switching profiles reads them
again.

**Keeping the list right without polling** (`store.ts`):

- A `sync` frame's notification changes are applied as above. The socket
  already said `hello` with no holds; lists the viewer owns come since the
  cursor without any.
- A list read before the socket's first frame may miss what arrived
  between the two, so that frame reads the first page once more and sets it
  against what is shown (`reconcile`).
- `notifications_read` from elsewhere (another device marked them; or rows
  were removed because one of two people blocked the other, which sends no
  tombstones) does the same. Not after this tab's own mark, whose rows it
  already changed.
- `reset` reads the list from the top.

## What the API lacks

Slice 4b changed nothing on the server; 4f closed the first two of these
(below, "Stage 4f: links to items"):

1. ~~**What kind of item a notification is about, or its page.**~~
   `Notification.item` (4f).
2. **What the group is called.** An item's title is `item.title` now
   (4f); a group's notifications (`groups.*`) still say "a group", as
   `data` carries only `group_id`.
3. **Tombstones for removed notifications.** When one of two people blocks
   the other their notifications are deleted and the stream sends only the
   `notifications_read` hint, so a client rereads its first page; rows on
   older pages it holds stay until the next visit. `gone` changes would be
   exact.

Not lacking, and not built: **browser push.** `POST /me/push-devices` takes
`provider: "webpush"` with the browser's `PushSubscription`, and discovery
publishes the VAPID public key. It needs a service worker (which stage 5
brings), a permission prompt and its design; until then the push column
says "Push notifications start once you allow them in the app" and is off
unless another device of the account registered one.

## Stage 4f: links to items

Built 23 November 2026. The rows about an item (a comment, a reply, a
reaction, a mention, a repost, a reply in a discussion) lead to it, with the comment in view, and say under the
sentence what the item is called.

**What UNA and NEO do.** UNA renders each event's line from its module,
and the line is a link to the item (the comment's anchor on its page when
there is one), with the item's title or an excerpt in it. NEO's rows
against una-rs are not links at all; against UNA its dropdown follows
UNA's links.

**The job.** Job 2: see what, and go to it, in one press, to the comment
itself when the notification is about one.

### Patterns weighed

| | For | Against |
|---|---|---|
| **A. The server says what the item is, resolved when the list is read** (built) | Visibility is the reader's now: an item deleted, narrowed or of someone who blocked them names nothing; the client builds no paths of its own (the server's `Paths` are the emails'); old notifications get it too | One query a page more (the guardrails' budget for the list, 2 warm and 7 cold, from 1 and 3) |
| B. The kind, path and title stored in `data` when the notification is sent | No query on read | The title would stay after the item became private or was deleted, which is the leak the list must not have; every kind's `data` would change, and rows written before it would have none |
| C. The client asks for each item (`GET /content/{id}/…`) | No server change | A request a row (twenty a page), and no route answers an item's kind by its content id alone |

For the title, a line under the sentence (in the language's own quotation
marks, `<q>`) was weighed against sentences with the title in them
("{actor} commented on “{title}”"): the line needs no new sentence per
kind and per language and keeps the sentences 4b's Russian was written
for; a discussion's reply already names its discussion in the sentence and
has no line.

For the comment, a fragment the thread reads was weighed against handing
the parent over in memory from the row to the thread: the fragment works
for a link opened in a new tab and for a reload, and is the anchor
una-rs's templates already give a comment (`comment-{id}`).

### Decisions made here

- **`item`** beside `object_id` (`NotificationItem`: `id`, `kind`, `path`,
  `title`, `comment_id`, `comment_parent_id`), the same for every kind, not
  in the kinds' `data` (server section below).
- **A row leads to `item.path`**, checked to be a path on this site
  (`/`, then no second `/` or `\`), with `#comment-{id}` when it is about a
  comment and `#comment-{id}-in-{parent}` for a reply. No `item`, no link:
  a row about something the reader may no longer see is plain, as before.
- **The thread brings the comment into view** (`social/thread.tsx`): once
  its first page is in, it opens the parent's replies when the fragment
  names one, then scrolls the comment to the middle, focuses it and marks
  it (a bar at its start edge) for the visit. Each fragment once, so the
  reader's own scrolling isn't undone. One the loaded pages don't have
  takes the reader to the thread.
- **`discussions.reply`** names its discussion by `item.title` when there
  is one, else by the title its `data` was sent with (open question 9).

### Server: what a notification is about

`crates/una-notify/src/about.rs`, used by `listNotifications` and the
stream's `notification` changes; the contract is in
[api-shared.md](api-shared.md), "What a notification is about". One query
a page, built with the visibility predicate builder (`push_visible`, every
value bound) on the object and, for a comment, on its item; the cards of
the items' kinds after it, kept in memory. Tests:
`crates/una-notify/tests/items.rs` (a comment, a reply and a reaction to a
comment name the post and the comment; a deleted comment leaves the item;
an item narrowed to its author, deleted, or of someone who blocked the
reader names nothing, and its title is nowhere in the answer) and
`modules/timeline/tests/sync.rs` (the stream's change carries it).

### Sizes and checks (the whole of 4f: links, polls, who reacted)

`npm run budget`, 23 November 2026: first load 43.0 KB (42.9 before),
takeover 49.0 (49.0), first view 49.4 (49.4). Lazy chunks (gzip, Vite's
report): the member's page 17.8 (16.2; the poll to vote in and the count's
button), the thread 3.9 (3.6), the rows 2.5 (2.4), and who reacted 2.2, a
chunk of its own.

`npm test` adds to `test-notifications.mjs` (each item kind's row leads to
`item.path` with the comment, a reply's with its parent; none without an
item; a path not on this site is no link; the anchor read back; the title's
line) and to `test-social.mjs` (`commentAt`, `pollMode`, `followed`,
`tabsOf`).

The browser check, one run of `scripts/e2e.mjs` on 23 November 2026:
**477 of 477** (456 before; 21 of them `scripts/e2e-links.mjs`, run inside
the notifications scenario as its member, with no account and no sign-in of
its own). It checks the API's `item`; every row about an item on the page
and in the quick view a link to it with the title's line; a comment's and
a reply's link opening the item with the comment focused, the reply's
parent opened; a deleted item's row plain, at the API too; a poll's radio
buttons, "See results" and back, Vote with nothing chosen, a vote by
keyboard counted with one request and focused, another's vote arriving by
the stream with no request, a second vote refused, a hidden poll with
nothing to peek at, the author removing hers; the count's button and its
name, the dialog's tabs and first page, "Show more" by cursor and focus,
the arrows between tabs (one request a kind), Escape back to the count, and
at 390 px a person's link closing it. Two runs before it failed: one on the
dialog taking no focus when it opened mounted (fixed: it opens after
mount, focus on the selected tab), and one, under a load average of 76
from other builds, on two of the public feed's paging checks, which passed
alone (`E2E_ONLY=member`, 91 of 91) and in the next full run.

### Not done

- A reply deeper than the second level, or a comment on a page of the
  thread not yet loaded: the link takes the reader to the thread, not to
  the comment.
- A group's notifications don't name the group (`data` has its id alone).
- Notifications about a profile (`object_id` a profile) have no `item`:
  they already lead to the actor's profile.

## Sizes

`npm run budget`, 23 November 2026:

| | KB |
|---|---|
| First load JS (gate 50) | **42.5** (42.0 before): the bell's stand-in button, its icon and label, the routes' two lazy entries, the title's count. |
| Takeover JS (gate 50) | 48.1 (47.6) |
| First view JS (gate 57) | 48.9 (48.5) |

Lazy chunks (gzip, Vite's report): the page 1.5, the quick view 1.0 plus UI
SDK's popover and its shared layers when the bell is first pressed, the
rows 2.4 and the store with the logic 1.5, which the two share, the
members' gate 0.5, the settings 2.2, and 0.7 of CSS.

## The checks

`npm test` runs `scripts/test-notifications.mjs`: `KINDS` against the API
document's union; every kind's words in English and Russian rendered with
the app's own message format for one person, two and several, the name once
and no argument left; the fallback for an unknown kind; targets; the list
(`take`, `reveal`, `reconcile`, `markRead`); the count; the time; the
settings' switches.

The last full run, 23 November 2026, headless Chrome on macOS: **310 of
310** (282 before this slice, 28 of them the scenario below;
`web/e2e-results.json` has what each saw). Two full runs before it stopped
in earlier scenarios, at an owner's sign-in whose request ran past the
app's six-second limit while the machine was busy with other builds; the
same tree passed once it was quieter.

`scripts/e2e.mjs`, scenario `notifications`: a member whom other accounts
reacted to (forty times, for pages), commented on, replied to, reposted,
invited to a group, followed (three, one row) and asked to be friends with,
all through the API.

| Check |
|---|
| the bell's badge, its name and the tab's title carry the stream's count; none of the notifications' code or UI SDK is loaded; no request to `/notifications` or `/sync` |
| another account's friend request raises the count and the title's with no reload and no request |
| Enter on the bell opens the quick view with focus inside and the latest six, the new one first, each in the catalog's words; opening marks nothing; Escape gives focus back to the bell |
| following a row goes to what it is about, closes the quick view, marks that one read (one request) and lowers the count |
| "See all" opens the page: twenty rows, the title, focus on the heading; every row is the API's, in its order and the catalog's words; three follows are one row ("… and 2 others …"); rows lead to a person and a group, and one about an item isn't a link |
| opening the page marks its rows with one request, the count falls by them, the rows keep their dot |
| "Mark all as read" clears the bell and the title, at the API too, and keeps focus |
| a new one arrives without moving the list: the polite status, the button, the count; asked for, it is the first row with focus on it, and read |
| "Show older" by keyboard adds the next page and focuses its first row; scrolling to the end brings the last, each page asked once |
| 390 px: no sideways scroll, no bell; right to left it mirrors and fits |
| the settings list every kind under its group in the catalog's words; a switch is named by its row and column, Space saves it with one request and focus stays; push is off and says why; 390 px fits |
| a guest is asked to sign in with `?next=` and no list is asked for |

The app's words are compiled into the server (`crates/una-web/i18n`). This
slice's own run used a binary built before its keys and stood the missing
ones in through CDP. The merged run doesn't: its first check compares the
server's catalog with the tree's and fails for a binary that lacks a key
("0 keys stood in"). The scenario's member is the run's writer (stage 4c's
scenario runs before it), so it reads her earlier notifications first and
counts from there; the run is at una-rs's ten sign-ups an hour.

Not verified: screen readers, Safari and Firefox, touch, the socket
reconnecting with rows held, two tabs of one profile, a profile switch with
the page open, a refused read (the code path puts the count back; nothing
in the run refuses one).

## Open questions

1. **Links to items**: settled in 4f, `Notification.item`.
2. **The phone.** No bell below 641 px, the phone bar's item instead. A
   site whose bar menu has no notifications item shows the count only on
   the account button there. Should the bell stay on phones as a link to
   the page?
3. **What clears the count.** Built: the page marks what it shows, the
   bell's quick view marks nothing. UNA and NEO clear everything on
   opening either. Keep, or clear on opening the quick view too?
4. **Friend and group requests** ask for an answer. Rows lead to the
   profile or the group, where the answer is given. Accept and Decline on
   the row itself would save the trip; it needs the request's state in the
   notification, or a request per row.
5. **Day headings** ("Today", "Earlier") in the list: left out, as the
   times say it and grouped rows move across days. Wanted?
6. **Back to the site's default.** `PUT /me/notification-settings` takes
   `enabled: null` to follow the site's default again, and each switch says
   whether it is the profile's own choice. The page has no "use the
   default" control. Wanted, and where?
7. **Browser push**, with stage 5's service worker or before it?
8. **The `[web] member_routes` gate** (4a): settled at the join. Both
   routes are in the default list, and gated in the app by it.
9. **`discussions.reply`'s `data.title`** is stored when the reply is sent
   and sent as it was, also once the reader may no longer see the
   discussion (then `item` is null and the row is plain, but the title is
   in `data`). Drop `title` from that kind's data now that `item.title`
   says it (a breaking change to `DiscussionsReplyNotification`), or
   leave it?
10. **The title's line**: under the sentence, in quotation marks, one line
    cut with an ellipsis. Or in the sentence ("{actor} commented on
    “{title}”"), as the emails say it?
