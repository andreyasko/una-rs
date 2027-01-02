# View transitions in the web app

Built 27 November 2026. The Solid app in `web/` moves between views with
same-document view transitions (`document.startViewTransition`) where the
browser has them, so a navigation reads as one motion rather than a cut:
the frame stays, the main column moves, and what the viewer followed (a
card, a person, a picture) turns into what it leads to. Where the API is
missing, or the viewer asked for reduced motion, every change is the same
swap it was before.

Code: `web/src/app/transition.ts` (the helper), `web/src/member/morph.ts`
(what a member's navigation morphs), the CSS beside what it names
(`web/src/app.css`, `web/src/member/member.css`,
`web/src/messages/messages.css`), `web/scripts/test-transition.mjs`,
`web/scripts/e2e-transitions.mjs`.

## The rule

View transitions are part of how the app works, not decoration added at
the end, and they are kept as it grows (the user's decision of 27 November
2026). So:

- A new screen, navigation or in-page change the viewer causes goes
  through `transition.ts` and gets a transition wherever one reads well:
  what the viewer followed turns into what it opens, sections move by tab
  order, the frame stays still.
- Each one has a check in `web/scripts/e2e-transitions.mjs`
  (`E2E_ONLY=transitions`, also in the whole run): it runs once, with
  unique names on both sides, only once the next view is drawn, and not
  at all under reduced motion; focus lands where it did without it.
- A change that breaks one fixes the change, not the check. One left out
  (as removing a row is, under "The patterns") is written here with why.
- Dragging a window's splitter (the sidebar's edge, a page's columns) has
  none: what is dragged follows the pointer, which is its motion already.

## The job

A page that cuts from one view to the next loses the reader's sense of
where they went: which card became this item, which row this profile.
A transition that freezes the page, moves what was just drawn, or holds
up a click costs more than it gives. So: a short motion, only once the
next view is drawn, never across the network, never moving the frame,
never in the way of input, and nothing at all for those who asked for
less motion.

## The helper

`web/src/app/transition.ts` is a chunk of its own (1.5 KB compressed),
outside the first load. The router asks for it once the page is up (an
idle callback) and runs navigations at once until it has come
(`moves.go` in `router.tsx`); the member app imports it, so for members
it comes with their chunk.

| | What it does |
|---|---|
| `swap(update, motion, plan?, dir?)` | Runs `update` as a transition where one may run (`animates()`), else at once. The update runs once, with Solid's updates flushed (`flush()`) inside the transition's callback, so the new picture is the new view. Settles once it has run, rejecting with its error. |
| `go(address, from, link?, scroll?, leaving?)` | A router navigation between history entries: `forward` for a link or Forward, `back` for Back, `section` between an entity's sections. `address` changes the address and `scroll` puts a new entry at its top or its `#fragment`: together where the view changes with the address, and apart where the page is drawn later (`landed`). The router's links and `popstate` come through it. A `replace`, a move within the page (only the hash) and a `navigate` from the app's own code swap at once (below). |
| `arrive(ready, draw)` | A draw that waits for something first (the member page's `draw`, which waits for what a page needs, `prepare`). See "Ready to draw". |
| `drawsLater(check)` | Set by the member page while it shows: which addresses it draws through `arrive` rather than at once, so a navigation to one starts its transition when that draw comes. |
| `landed()` | Called by the member page once it has drawn what a navigation led to, or a placeholder for it: puts that navigation's scroll, once, so the page being left never jumps. |
| `tag(el, name)` | Names a part that morphs. See "Names". |
| `animates()` | The API is there, the tab is visible, and motion isn't reduced: `<html data-motion>` is `full`, the viewer's Reduce motion or, until they choose, the device's. |
| `updating()` | Whether a transition's update is running: what is drawn now is in its picture (`member/scroll.ts` puts the scroll back at once then, not two frames later). |
| `sectionDir(to)` / `navMove(to, link?)` | Whether moving to `to` switches between two items of a persistent `[data-vt-nav]` navigator, its direction (`forward` / `back`) by item index, and its rendered axis (`x` or `y`) from DOM geometry. |
| `morphs.plan` | Set by `member/morph.ts`: what a navigation morphs, by the link followed and the history entries. |

**What the app's own code navigates swaps at once.** A transition draws the
new address a frame after `navigate` returns, while what the code changed
with it lands at once. After an account is deleted, `signedOut();
navigate('/')` would draw a guest's view of `/settings/data` for that frame
(a guest's page for an address the layout doesn't know is loaded from the
server again, `fromServer`); the whole run's check of that step failed once
with transitions there, and passed alone. Rather than audit every caller,
`navigate()` called by code (a palette's choice, a new group's page, the
item a layout form made, an item menu's Edit, a sign-in's way back) is the plain swap, and only a link followed and Back or
Forward animate: neither carries anything changed with it.

**One at a time.** A swap while a transition runs ends that one at once
(its update first, if it hasn't run) and runs plainly. Nothing queues.

**Errors.** An error thrown by the update rejects the promise `swap`
returns (or throws, when it runs at once), as it would have before. The
transition's own promises (`ready`, `finished`: a skip, a hidden tab, an
aborted transition) are always caught: they are never errors.

## Ready to draw

The update is the draw, never a fetch. A transition freezes the page from
the moment its first picture is taken until its update has run, so
nothing waits in there for the network, and none is started that would
have to be skipped.

1. **A member's page that `prepare`s first** (`draw` in `member/page.tsx`,
   through `arrive`) doesn't change the view when its address does: it is
   drawn once what it needs is in, a page this tab holds from its copy
   (and, since stage 5.4, a profile's connections from what is kept), one
   the store keeps from its copy, and any other from `/layout/resolve`,
   asked a moment after the store (15 ms), the first to answer drawn. The
   member page says which addresses those are (`drawsLater`). For them
   `go` changes the address at once, outside a transition, and keeps the
   navigation's motion, plan and scroll; the draw, when it comes within
   `READY_MS` (300 ms) of the navigation, starts the one transition, its
   first picture the leaving view as it still is (live meanwhile, not
   frozen: its tabs and filters keep to its own address, and it is marked
   busy). Later than that its room is shown (`Pending`), with an item's way
   back in its header and its columns, and the page comes in plainly.
   Another list of the same section keeps the one it leaves for as long as
   it takes, as their header and columns are the same. Through
   history the leaving view is kept where its reader left it until then.
   Moves to and from an address this app doesn't answer (About, Terms) go
   the same way, the layout asked what is there while the page left stays,
   and so does a page that couldn't be asked for, whose failure is drawn as
   its answer would have been. Once either has come the time limit no longer
   counts: what is on screen stays until it is drawn over.
2. **Every other change** (a section, an item a feed held, which `Pending`
   draws at once, the messenger, a dialog) runs its update inside the
   transition, with one macrotask more for a draw a few microtasks behind
   it.
3. If after that the view is still loading, the transition is skipped and
   the view is shown as it is: a placeholder is on it (a `<div>`
   with `aria-busy="true"` that is empty or holds only the loading orb, as
   `Wait` draws and every page's loading box keeps; a `Wait part` is a
   `<p>`, so a section still filling in doesn't hold a page back),
   or a draw that `arrive` was given is still on its way; that draw may
   start its own as in 1.
4. A draw that comes while a transition animates waits for its end, so
   nothing it shows is replaced under it: the whole item replacing the
   card's copy of it, for one.

Measured on the browser check's server (load/results.md): a card's item is
drawn inside the first picture; Back to a held profile's feed 20 to 40 ms
after Back (its header's connections are asked for again), which starts
its one transition; a page asked for from the server has its own when it
comes within 300 ms (until 22 December it came after a blank page, and
within 150). Until 27 November a Back to a held
page started a transition at once, found the page not drawn after its
update, skipped it, and started a second when the draw came: invisible,
but one more frame, and under load the second missed `READY_MS` and Back
swapped plainly. Of the two ways the task left open for a late view,
"start one when the view is ready" was kept over "swap without a
transition": the page is never frozen while it waits, either way, and the
first gives the page asked for from the server its crossfade too.

## The motions

| Motion (`data-vt` on `<html>`, and the types) | What moves | Where |
|---|---|---|
| `forward` / `back` | No blanket root shift: the page crossfades calmly in place (`--dur`, 200 ms) while dedicated shared-element morphs (`vt-face`/`vt-name` for person row → profile, `vt-media`/`vt-title`/`vt-who` for feed card → item, `vt-media` for image → viewer) carry the spatial continuity. | Drill-in links (card → item, row → profile), Back, Forward. |
| `section forward` / `section back` (and `vertical`) | The persistent navigator and its surrounding header/side card stay pinned (`data-vt-active`) with its active indicator gliding in sync, while the swapped content crossfades calmly in place with no lateral or vertical shift. The sidebar (`.rail`), the phone drawer, a section's categories menu (`blocks/categories.tsx`, whose highlight under the pointer does slide, as every menu's: [web-controls.md](web-controls.md), "One highlight follows the pointer") and every tab bar of capsules (a section's header, `.sections`, a profile's and a group's sections, group and search filter tabs, and in-page `<Tabs>`, `ui/tabs.tsx`) have no gliding mark: their chosen fill crossfades in place over 200 ms (`data-vt-indicator="none"`, `/ui/tabs`'s "Crossfade, no slide"; the owner's choices of 17 and 21 December, as a mark gliding the length of a long menu drew the eye away from the page). Tab bars are capsules across the board (`TabVariant`'s default, and the starter sections' since `20261221000121_layout_capsule_tabs_everywhere.sql`); only User Settings', Studio Settings' vertical menus and the phone `.tabbar` keep a gliding mark. | Horizontal and vertical route navigators (`data-vt-nav`: profile/group tabs, `.rail`, `.sections`, `.tabbar`, User Settings, Studio, `/ui`, group/search filter chips), plus in-page `<Tabs>` (`ui/tabs.tsx`). |
| `same` | A calm crossfade in place. | `.brand` or a peer nav link when no item in that nav was active (e.g. leaving `/settings` via `.rail`), the picture viewer, marking every notification read, a profile's or a group's picture or cover changed (`profiles/change-picture.ts`, once the new one is loaded). |
| `same list` | The page as it is at once; the named row fades in, rising 8 px. | The viewer's own new post. |

Durations and easing are the tokens': `--dur` (200 ms, `--ease`
`cubic-bezier(0.22, 1, 0.36, 1)`) for in-place crossfades and dedicated
shared-element morphs. Blanket root slides/shifts are intentionally avoided;
screens opt into dedicated morphs where a concrete element travels between views.
The frame's pictures don't animate at all.

**The frame stays put.** While a transition runs (`:root[data-vt]`), the
bar (`vt-bar`), the rail (`vt-rail`) and the phone bar (`vt-tabbar`) are
pictures of their own, shown as they are now, with no motion; only the
root's picture, the main column, moves. The names are given only while a
transition runs, so these parts carry no stacking context of their own
otherwise, and menus and popovers stack as they did.

**Input.** While a transition animates, Chrome hit-tests `<html>` alone,
whatever `pointer-events` the pseudo-elements have (tried: a press on a
button mid-animation reached nothing, with and without
`::view-transition { pointer-events: none }`); the whole run's Studio
menus step, which presses "Add" right after a navigation, lost its press
that way. So a press while one runs ends it at once (`skipTransition`, the
update first if it hasn't run), and the click that follows, which the
browser still gives to `<html>`, is passed to what was under the pointer,
focused first as a press would. Keys go to what has focus, as always. A
transition freezes the page only for its update and one macrotask, and
never runs longer than its 200 ms.

**Scroll.** A link's new view starts at the top (or its `#fragment`) inside
the update, so the leaving picture is the page where it was. Through
history the browser puts the scroll back as soon as `popstate` is over, on
the page still shown: `go` puts the leaving page back where its reader left
it before its picture is taken, and the coming page gets the browser's
scroll, or puts back its own (a member's page, `member/scroll.ts`), inside
the update.

**Reduced motion.** No transition runs: `animates()` is false, and the
change is the plain swap. The duration tokens are 0 there as well.

**Focus** goes where the reader is: after a link, to the new page's
heading (`frame/title.ts`), or to the comments when the address names
them; after Back, to the link the page was left by, when it is still there
(`member/morph.ts`, `refocus`), so the next Tab goes on from it; the picture
after the viewer closes.

## The patterns

### Route changes

Every navigation: the frame stays and the main column crossfades with its
slide. Nothing to opt in to.

### Card to item

Following a feed card's link to its item (its time, its title, its
picture, its comments) morphs the card's first picture (`vt-media`), its
title (`vt-title`, an article's) and its author line (`vt-who`) into the
item view's, which a card's item shows at once from what the feed held
(docs/web-member.md, "The item view"). Back morphs them into the same card
at its place in the restored feed, found by the activity's id, which the
history entry remembers; Forward does it again.

An event's page has its cover and its name in the page's header, so those are
what its card's become, not the event's own pictures under them (checked).

A feed's list view does the same from a row: its picture (`vt-media`)
and its title (`vt-title`) into the item's. Switching a feed between
Cards and List is a `same` swap: the feed crossfades in place.

### From a list to an item

A discussion's row, and a post's, a photo's, an album's or an event's card,
followed by its title (which covers the row, so a press anywhere on it
does) morphs that title (`vt-title`) and a card's picture (`vt-media`) into
the item view's. Back morphs them into the same row, found by its
`data-id`. The replies pill leads to the comments further down and has the
route's crossfade alone.

The item's page is asked for as its link is pointed at
(`member/ahead.ts`: a mouse resting on it for 65 ms, or any pointer going
down on it), one at a time, dropped when the pointer leaves, never with
Save-Data, so it is usually here by the time the press is. A tab pressed while
another's page is still coming, or Back before it came, drops that one.

### Person to profile

A link to a person or a group from a row that shows them morphs the row's
picture (`vt-face`) and name (`vt-name`) into the header's picture and
heading: a card's author line, People, a group's members, search's
authors, who reacted. Back morphs the header into the same row. A group's card
that shows its cover moves the cover instead (`vt-media`), into the header's.
Checked both ways, and without a cover, where the first letter moves.

The morph needs the profile drawn in the transition's picture: on Back and
Forward, and to a profile this tab holds (checked: People → a profile →
Back → the same row again morphs both ways). A profile visited for the first
time morphs too when it comes within `READY_MS`, the page it is opened
from staying until then; later, it follows its placeholder (the member
page's `Pending`) and comes in unmorphed.

### Sections

A profile's and a group's sections (Timeline, About, Members…), the tabs
added to them, and an event's parts (Details, Attendees, Comments) slide what
is under the header by the tabs' order; the header (`vt-header`) and the
side column (`vt-side`) stay, and are the same elements before and after.
A section whose code hasn't come yet is shown as its placeholder first and
doesn't animate the first time.

### Pictures

A picture of an item opens the viewer by growing into it (`vt-media`), its
large version decoded first for at most 150 ms; Close, Escape and a press
on the backdrop shrink it back into the picture it shows then. The viewer
takes Escape itself (`cancel`) to animate the close; focus goes back to the
picture as before.

### The messenger

One pane at a time (a phone, a narrow column), a conversation comes in
from its row as a page does, and goes back; side by side, the inbox
(`vt-inbox`) stays and only the pane (`vt-pane`) crossfades. Which applies
is the messenger's own container query, which names the panes only when
they are side by side. A conversation whose history is still loading
slides in with its header and composer, its messages after.

### Threads

The same, by the screen's own container query
([web-member-threads.md](web-member-threads.md), "The columns"): one at a
time, a channel and a thread come in and go back as pages do; side by side,
the channels (`vt-channels`) stay, and the channel (`vt-channel`) and the
thread (`vt-thread`) crossfade. Every group's threads (`/threads`) do the
same with their list in the channels' place, and its view, extended or
compact, crossfades the list alone (`list`). A row that moves up when
somebody answers, and a message that arrives, do so at once: the viewer
didn't cause them.

### The detail pane

In a window 1360 px wide or wider, and in the desktop app's window, a
card's item followed from a feed, or what a notification is about, opens
in a pane beside the list ([desktop.md](desktop.md), "Panes"). Opening is
one transition, `same pane`: the card or row the reader followed
(`tag(card, 'detail')`, `vt-detail`) grows into the pane's item view,
named the same once drawn; the list (`main`, `vt-list`) stays still, as
the messenger's inbox does (its old picture hidden, its new one not
animated, so nothing under the pane moves twice); the pane
(`vt-detail-pane`) crossfades in. Closing (the pane's button, Escape) runs
it back into the same card, found by its item id, and focus returns to the
link it was opened from. The address changes in place (`?pane=`, replaced),
so there is no `forward` or `back`, and Back leaves the list as it would
have. With reduced motion, none; with no card left to go back into (the
list scrolled it away and dropped it), the item crossfades out.

### Lists

What the viewer did to a list may move it a little; what the stream brings
never does.

A row moved by its handle in Studio (`reorder.tsx`: blocks, menu items,
languages, categories) is drawn in its new place with no transition. The
pointer or the arrow keys carried it there, focus stays on its handle, and
presses follow each other faster than a transition ends.

- **Their own new post** (`same list`): the page as it is at once, the
  composer closed, and the new card fading in at the top. A post kept for
  later (offline, or with no answer: [web-offline.md](web-offline.md), "The
  outbox") comes in the same way as its pending card, and the server's card
  takes that one's place with no transition, as the stream's do.
- **Mark all read** (`same`): one short crossfade as the rows lose their
  unread look.
- **A row's menu** (`same`, the row named `row`): after a write from a
  content row's manage menu (a discussion's pin, lock, subscribe; a post's,
  a photo's, an album's or an event's favorite, feature, going) the row as
  una-rs now answers it crossfades over the one it was, its badges and its
  menu with it, and focus goes back to its title. Delete is removing a row,
  below. A feed card's menu (the item's bar) has none: a write from it
  changes only the menu's own words, as no card shows a featured mark, and
  focus stays on the menu's button.
- **Removing an item or a comment: dropped.** A transition can't close the
  gap the row leaves without naming every row under it: the rows below
  jump into its place under its fading picture, which reads worse than the
  cut.
- **What the stream brings**: never. New posts wait behind "N new posts",
  rows change in place, and nothing interrupts the reader.
- **A list's next page: none.** Whether it comes as the list's end is
  scrolled to or by its "Show more" button, its rows are added under the
  others in place and the scroll doesn't move: a transition would freeze
  the list the reader is scrolling.
- **A list's filters in the address: none** (`data-vt-skip`). A list's
  categories and Display (`?category=`, `?sort=`, every module's
  list, docs/list-navigation.md)
  change what the list beside them shows, not where the reader is: the
  page and its menus stay the same elements, the chosen chip or row is
  marked at once and the rows are replaced in place, as a filter's are
  (`app/transition.ts`, `go`). A crossfade of the whole list on every
  press read as a page load. Searching the list from the header (`?q=`)
  is the same, on every word typed: a transition would hold the field
  while it is typed in.
- **Saving a list's view: none for one's own, at most one for everyone.**
  A member's saved view is the same page under another address, so it
  swaps in place like a filter. A tab saved for everyone is a new page,
  reached by replacing the address, so it runs at most one transition, the
  same one any move between a section's tabs gets. Renaming or removing a
  tab reads the page again and runs none. The browser check covers all
  three (`scripts/e2e-transitions.mjs`; the for-everyone part runs as the
  owner, in the whole run).
- **A section's tabs crossfade; its header changes size with CSS
  transitions.** The header's tabs have no sliding mark: the chosen tab's
  fill (capsules, as every tab bar) crossfades in place (200 ms, as the sidebar's, the "Crossfade, no
  slide" preset of `/ui/tabs`'s lab), on the guests' page too. Scrolled, the
  header stays at the top, compact (`member/head-stick.ts`): its parts take
  the next size of their own primitives (mini buttons, `sm` tabs, the title
  at `--text-l`, the icon at `--icon-sm`). Its size follows the scroll the
  reader is doing, so it is a CSS transition of every size and place that
  differs (240 ms, `cubic-bezier(0.22, 1, 0.36, 1)`, both ways), never a
  view transition, which would freeze the page under it for its length;
  the background fades in and out with it, the list under it never moves,
  and under reduced motion it changes at once. A tab keeps the size the
  header had, though its page opens at the top, its list then right under
  the compact header. Back puts a page back as it was left, its header compact
  with the room it had, at once and before the first frame: only
  the reader scrolling down past the top (compact) or up to it (full)
  changes it, and a reload starts from where the page is. The browser
  check covers the sizes, the transitions, the size kept across a tab and
  the list's place in every frame after a tab, Back and Forward.
- **A form that says it was sent** (`same`: a request for an invitation, a
  message to the site): the form gives way to the line that says so in one
  crossfade (`landing/ask-live.ts`), focus on the line; a refusal, which
  stays in the form, runs none. `E2E_ONLY=sign-up` checks the message's.
- **An item's Back bar**: the transition back, as the browser's Back
  (`app/back.ts` goes back in history past the item's own `#fragment`
  moves); opened from outside the app, its link to the nearest place runs
  forward. The browser check opens a discussion from a sorted list, moves
  to its comments, and presses Back: one transition back, to the list in
  its order.

No theme-switch effect.

### Payments

Decided: none of their own (docs/payments.md, "The pages"). Links between the
roles, an order and Settings > Payments move as every route change does.
Leaving for the provider's page and coming back are other documents. An order
settling is an answer that comes while its words are read, not something the
viewer did, so the words change in place, in room kept for them, and are
announced. A subscription cancelled or resumed changes one line and one
button in its row, and focus goes to the button that undoes it: a crossfade
would put a picture of the old line over the thing to read.

### The standing notice

When the account's standing changes on a page (a `me` frame from the
socket: the address confirmed elsewhere, a suspension), the frame is
redrawn as one `same` transition with the notice named `vt-standing` on
the side that has it, so it fades and slides up as it leaves (or in as it
comes) while the page under it moves to its place
([web-frame.md](web-frame.md), "Standing").

### Signing in by a mailed code

The address, the code and the name (`pages/email-code.tsx`) are steps of one
form: each goes forward as a section does, "Use another address" and "Sign in
another way" back. Nothing morphs. A wrong code is said in place, with no
transition. `scripts/e2e-entry.mjs` holds the steps to it.

### The drawer and the frame's layout

Left out, on purpose (14 December). The phone's navigation drawer
(`frame/drawer.tsx`) is a dialog, as More's sheet is: it slides in from the
start edge with its own CSS transition, which reduced motion turns off,
and the page behind it doesn't change, so there is nothing to morph. An
item followed from it is a route change like any other and gets the route
change's crossfade. The frame changing between the sidebar and the top bar
happens when the window crosses a breakpoint or the site's settings change,
not because the viewer did something on the page, so it is drawn at once.

## Names

- **Who sets them.** The frame's, the header's and the side column's are
  CSS under `:root[data-vt]` (or `[data-vt~='section']`), so they exist only
  while a transition runs. Parts that morph are named by `tag(el, name)`
  alone, which sets `data-vt="<name>"` (CSS maps it to `vt-<name>`:
  `media`, `title`, `who`, `face`, `name`, `row`, and the desktop layer's
`detail`) and takes the name from
  any other element first.
- **When.** A plan's `old` names the leaving side before the first picture
  is taken: only the one card, row or picture the viewer followed, found
  from the link they pressed. Every name is taken away before `new` names
  the coming side (the item view, the header, the viewer's picture), once
  it is drawn, and again when the transition ends.
- **Unique, always.** A name held twice aborts a transition
  (`InvalidStateError`). `tag` keeps one element per name, and a card or
  row found again by Back must match exactly once, or that side isn't
  named and the move is the route's alone.
- **No permanent names**, so no stacking contexts nobody asked for.

## How a new screen opts in

- **A navigation** needs nothing: the router's links and Back and Forward go
  through `go`; a `navigate` from code doesn't animate, on purpose. A screen that draws a loading box draws it as an empty
  `<div aria-busy="true">`, so a transition never takes a picture of it.
- **A page that waits before it draws** (as the member page waits for its
  chunks) draws through `arrive(ready, draw)`, and says which addresses
  it draws that way with `drawsLater`, so their transition starts with the
  draw rather than with the address.
- **An in-page swap** the viewer caused (a dialog, a pane, a list's own
  change) calls `swap(update, 'same', plan)`; the update is the draw, with
  what it needs already loaded. Three don't: "Place your cover"
  (`compose/crop-dialog.tsx`) opens and closes with the dialogs' own
  animation, a group's Invite dialog (`groups/dialogs.tsx`) swaps a button for
  its status or a link with none, and a page that changed elsewhere while its profile or its
  settings were edited (`catchUp` in `member/page.tsx`) is drawn from the
  newer copy with none, since the viewer only closed the editor.
- **Persistent navigators (`data-vt-nav`)**: add `data-vt-nav` (with optional `data-vt-indicator="pill" | "line" | "top-line" | "chip" | "none"`) to any navigator whose links switch peer sections. `transition.ts` measures whether the navigator's items sit horizontally (`x`) or vertically (`y`) at the current breakpoint, marks that specific navigator with `data-vt-active` for the duration of the transition so only its surrounding chrome stays pinned (never an unrelated nav on the page), slides the swapped content along the matching axis, and `indicator.ts` glides the active item indicator in sync (snapping without travel on mount, resize, or reduced motion). In-page `<Tabs>` (`ui/tabs.tsx`) use the same sliding underline and horizontal panel reveal.
- **A row that shows a person or a group**: `data-vt-row` on the row, with
  the picture (`.face`, `.avatar`, `.group-mark`) and the link with their
  name in it, and `data-ui` with `data-id` on it or on what holds it, so
  Back finds it again.
- **A new morph**: a plan that `tag`s the two sides, and a line in the CSS
  beside them mapping `[data-vt='<name>']` to `vt-<name>`. Keep the set
  small; a name says what the part is, not where.

## Budgets

`npm run budget`, the first version on the tree before stage 5.2: first
load 43.2 → 43.4 KB (+203 B: the router's navigation runs through a hook,
and it asks for the helper's chunk when idle), takeover 49.3 → 49.5, first
view 49.7 → 49.9. Since, the decisions the router made (which history
entry it went to, whether only the hash changed) moved into the helper, 48
B off all three: with 5.2, 43.6, 49.7 and 50.1 KB (27 November). The
helper is its own chunk, 1.5 KB, loaded after the first paint; `morph.ts`
and the item view's calls are in the member chunk (+0.8 KB, 17.7 → 18.5).
The CSS, in the entry's sheet (the frame's names and the route's motion)
and the member's and the messenger's (the rest), isn't counted.

## The checks

`npm test` runs `scripts/test-transition.mjs` (16 tests: when a change
animates, the update and the plan's order, a placeholder skipping and the
draw that comes in time starting its own, one too late drawn at once, a
draw a moment behind taken into the picture, a draw during an animation
waiting for its end, one at a time, unique names, errors, a section's
direction), against a stand-in document.

The browser check's `E2E_ONLY=transitions` (`scripts/e2e-transitions.mjs`;
in the whole run after the layout's, as the owner) wraps
`startViewTransition` before any script of the page and records every
transition's types, the names on both sides, and how `ready` settled. It
checks card → item (one transition, `forward`, the picture and the author
line named on both sides with the frame's, no name twice), Back reversed
with the card at its place, five runs alike, Back from an item read
further down, an article's title, a picture into the viewer and back by
Escape, a profile's Timeline → About → Timeline (the header the same
element and named on both sides, `section forward` then `section back`),
People → a profile and Back into the same row, the messenger on a phone
and side by side, the detail pane (a card's title and a notification
opening their item beside the list as one `same pane` transition with the
list's address kept and no history entry, Escape back into the card with
focus on its link, the address opening it again, a narrow window showing
the item's own page, and none with reduced motion), a post kept for later
fading in and its server's card taking its place with none, the standing
notice leaving as one `same` transition named on the leaving side only once
the new member of `scripts/e2e-sign-up.mjs` confirms the address elsewhere
(`standingLeaves`), no transition with reduced motion, focus where it lands
without transitions, and no failed transition or console message about
one. `scripts/e2e-flow.mjs`, in the same group, goes from the discussions list to
an item and back: the title both ways, the list's scroll and focus, a slow
page (the list kept, then the item's room), two tabs pressed in a row, the
replies' link, the page asked for on hover, and Back to the feed as `back`. `E2E_ONLY=layout` still sums 0 on every page.

## Not done

- Safari and Firefox weren't tried; Chrome 158 headless only.
- Cross-document transitions (a page una-rs rendered for guests, Studio's
  first load) aren't used: every one here is in the app.
- A first visit to a profile that takes longer than `READY_MS` doesn't morph (above).
