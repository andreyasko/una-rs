# A profile's page and People (web client stage 4d)

Built 23 November 2026 ([review.md](review.md), "Web client track", stage 4:
"profiles"). What a signed-in member does on a profile in the Solid app:
follow it, ask to be its friend and answer a request, end a friendship,
mute and block it, write to it, share it; read its sections (about, its
content by kind, its followers, who it follows, its friends); edit their own
profile, picture and cover in its own header; and find people. Stage 4a
built the page these sit in ([web-member.md](web-member.md)): the layout's
`/profiles/{id}` with stage 3's read-only header and the profile's timeline.

Code: `web/src/profiles/` (`header.tsx`, `sections.tsx`, `edit.tsx`,
`people.tsx`, `people-list.tsx`, `ask.tsx`, `api.ts`, `logic.ts`,
`address.ts`, `profiles.css`), the blocks' place in `web/src/member/page.tsx`,
`web/scripts/test-profiles.mjs`, `web/scripts/e2e-profiles.mjs`.

## What a member can do

| Where | What | API |
|---|---|---|
| Someone else's profile | Follow and unfollow (a toggle, the followers' count with it) | `POST`/`DELETE /profiles/{id}/follow` |
| | Add friend; Cancel request; Accept and Decline a request they sent; Unfriend, from the menu, after a question | `POST`/`DELETE /profiles/{id}/friend` |
| | Message, when una-rs says the profile may be contacted (`can_contact`) | a link to `/messenger?profile_id={id}` |
| | The menu: Share (the system's share sheet, else the link copied), Mute or Unmute, Unfriend, Block (after a question) or Unblock, and Feature or Stop featuring for staff who hold `identity.profiles.feature` | `…/mute`, `…/block`, `PUT`/`DELETE /profiles/{id}/featured` |
| One's own profile (or any, with `identity.profiles.edit_any`) | Edit profile: the profile's form in its header's place | `GET /forms/identity.profile?id=`, `PATCH /profiles/{id}` |
| | The picture and the cover, replaced or taken off at once | `POST /uploads`, `PUT`/`DELETE /profiles/{id}/avatar|cover` |
| Any profile they may see whole | Its sections: Timeline, About, Content (posts, discussions, photos, videos, files, events, albums), Followers, Following, Friends | `GET /profiles/{id}/info`, `/{kind}?author=`, `/profiles/{id}/followers|following|friends` |
| `/people` | The site's people, page by page, and a search | the block's `GET /people`, `GET /search/profiles?q=` |

What the viewer may do is una-rs's word: `GET /profiles/{id}/connections`
answers the counts, the viewer's ties (`viewer`: following, followed by,
friends, a request either way, blocking, muting) and `can_contact`; asked
once when the header shows, and again after each press. Nothing is offered
on one's own account's profiles but Edit and Share (una-rs refuses following
or blocking them). A press shows at once (`after` in `logic.ts`: following
counts the viewer among the followers, accepting makes friends who follow
each other, a block ends follows both ways and the friendship, as
`crates/una-graph` does), then the answer to `connections` settles it; a
refusal puts back what was shown and a toast says why, in the catalog's
words. One press at a time. A button whose words change keeps focus (the
friend control is drawn anew and focus goes back to it); a press from the
menu says what it did in a toast.

A block, or its undoing, changes what the page may show (una-rs answers a
blocked profile's page as its card alone), so the page is asked for again,
and focus goes to the header's menu. Unblocking doesn't bring back the
follow or the friendship the block ended, as una-rs has it.

## The design pass

**UNA.** A profile's page is a cover with the picture and the name, the
actions beside them (Befriend or Unfriend, Follow or Unfollow, and "More":
edit, delete, notes, audit, badges, levels for admins, report, feature),
and a submenu of pages: the profile, Info, Friends, Relations, Followers,
Comments, then the modules' own (posts, photos and so on), each its own
`page.php?i=…`. Editing is a page of its own, the form with every field;
the picture and the cover are changed from the cover itself. People is
Browse: lists by kind (latest, featured, online, by location) and a search
form.

**NEO.** The layout's profile page, block by block: the header shows the
cover, the picture, the name and handle, a Follow toggle with the counts,
an edit pencil for the owner that opens the edit form's page (the form,
then the picture and the cover, each applied at once), and Feature for
staff. Mute is in an item's menu, for its author. No friend control, no
block, no connections lists. People is the layout's list block.

**The jobs.** Decide how to relate to someone (follow, befriend, keep at a
distance) where their profile is; see who they are and what they do;
keep one's own profile right without losing one's place; find someone.

### Patterns weighed

**Where the actions are.**

| | For | Against |
|---|---|---|
| **A. The common ties as buttons in the header, the rest in one menu** (built) | Follow and the friend control are one press; what is rare or undoing (mute, block, unfriend, share, feature) is out of the way but in one known place; the APG menu button the bar under items already uses | Two presses for Block |
| B. Every action a button (UNA's row) | Nothing hidden | Seven buttons on a phone; Block beside Follow invites the wrong press |
| C. Follow only (NEO) | Simplest | Leaves friends, mute and block to other clients |

**The friend control.** A button whose words say what pressing does now
(Add friend, Cancel request, Accept beside Decline), with a line that says
where things stand ("Friend request sent", "Wants to be your friend"); once
friends, a chip, and Unfriend in the menu behind a question, since it
undoes something the other person shares. A single toggle ("Friends ✓"
pressed to unfriend) was weighed and left: a press that ends a friendship
should never be the same control as the one that started it.

**Sections: one page, an address for each** (built). The layout's
`/profiles/{id}` stays the page Studio composes; a section is its
`?section=about|content|followers|following|friends` (and `&kind=` for
content), shown in place of the timeline, which stays where it was left
(hidden, not dropped), so coming back to it asks nothing and keeps every
loaded page. Links follow in the page without moving the scroll, Back and
Forward walk the sections, and the address can be shared.

| | For | Against |
|---|---|---|
| **A. `?section=` on the profile's page** (built) | Studio's page keeps deciding what surrounds it; any client, and a guest, opening the address gets the profile; no new route for the gate or the layout | The address isn't a path of its own |
| B. Paths of their own (`/profiles/{id}/followers`, UNA's separate pages) | Reads better | Pages the layout doesn't have: a guest or NEO opening a shared link gets "not found"; every one a new route in the gate |
| C. Tabs (`role="tablist"`) with no address | One pattern screen readers know | No address to share or to come back to by Back; a tab panel holding a paged list is a poor fit for the tab pattern |

The sections are a `<nav>` of links with `aria-current="page"`, the
counts beside Followers, Following and Friends.

**Editing: in place** (built). Edit profile turns the header into the
profile's form (`GET /forms/identity.profile?id=…`: one request with the
fields, their words, their choices, the site's own fields and the current
values), with the picture and the cover above it. Saved, the header is
back with what changed and focus on Edit profile; una-rs's refusals are at
their fields (focus on the first), the rest above the buttons. The picture
and the cover apply at once, as NEO does (an upload is made the profile's
as soon as it is in, or taken off with Remove), so Cancel then reads Done.

| | For | Against |
|---|---|---|
| **A. In the header's place** (built) | The profile stays the page: the timeline and the side column stay in view; nothing to navigate back from; the review's "inline editing where UNA has edit pages" | A long form of site fields makes a long header |
| B. A page of its own (UNA's, NEO's `/profiles/{id}/edit`) | Room; an address | A navigation away and back; the starting site no longer has the page (`/profiles/{id}/edit` resolves `404`) |
| C. A dialog | The page under it | A form with uploads and a dozen fields is a page in a box on a phone; UI SDK's dialog before the first keystroke |

**People.** The layout's `identity.people` block as a list of rows (the
picture, the name as a link, the handle), the block's first page as it
came with the page, "Show more" by its cursor (focus on the first new row,
said in a polite live region; `GET /people` may answer a short page and
still a cursor), and, in the main column, a search field above it: `GET
/search/profiles` 300 ms after the last keystroke, two characters at
least, the results in the list's place with their count said politely,
the list back as it was when the field is emptied. A side column's people
block (Featured people) has the list without the search. A follow button
per row was left out here: una-rs's profile rows carried no viewer ties.
Slice M1 added it the server's way: each row of People, search results and
the Followers, Following and Friends sections carries what the
`profile_row` menu Studio composes offers on it (Follow by default; Add
friend, Dismiss), drawn by `web/src/rows/` (docs/web-frame.md, "Row
actions").

## Where it is

| Part | File | Where |
|---|---|---|
| `ProfileHeader` | `profiles/header.tsx` | The main column's `identity.profile` block (`BlockView` in `member/page.tsx`), stage 3's header until its chunk comes. |
| `ProfileSection` | `profiles/sections.tsx` | After the header when the address names a section (`View` in `member/page.tsx`); the main column's other blocks are hidden meanwhile. |
| `ProfileEditor` | `profiles/edit.tsx` | In the header's place while editing. |
| `People` | `profiles/people.tsx` | Every `identity.people` block, with the search in the main column; stage 3's list until its chunk comes. |
| `Confirm` | `profiles/ask.tsx` | The question before Block and Unfriend (the dialog wrapper's `Prompt`). |

Each is a lazy chunk of its own (gzip: the header 3.9 KB, the editor
4.1, the sections 2.4, People 1.4, the question 0.5, and 2.1 shared by them
for `api.ts` and `logic.ts`, with 1.1 of CSS); the member's chunk carries
only `address.ts` and the three lazy imports (15.3 KB gzip of JavaScript in
all). A member's page with a profile asks for the header's chunk with the
page; the others come when opened.

Nothing of `web/src/blocks/` is imported by these chunks but through
`blocks/registry`: one block module imported alone splits the guests'
blocks off their chunk into one more file the takeover waits for, which
cost 0.4 KB of its 1 KB of room when tried. `test-profiles.mjs` reads the
sources for it.

## The gate

`[web] member_routes` gains `/people` (`MEMBER_ROUTES` in
`crates/una-web/src/lib.rs`, `una.example.toml`). Sections are the
profile page's query, so `/profiles/{id}` already covers them; a profile's
page by its handle has no address in the layout (open question 6). Both
pages go through the app's catch-all route, so `web/src/main.tsx` is
unchanged.

## Server changes

None. No route, schema, query or migration changed; `openapi.json` and
`.sqlx/` are as they were. `web/scripts/e2e-server.sh` takes `ADMIN_PORT`,
so runs side by side whose ports are one apart don't take each other's.

## Budgets and checks

`npm run budget`, 23 November 2026: first load 43.0 KB (42.96; 42.9
before: no module of the first load changed, only the hashed names of the
chunks its entry lists), takeover 49.0 and first view 49.4, unchanged
(gates 50, 50, 57). Nothing of this slice is in any of the three.

`npm test` runs `scripts/test-profiles.mjs` (20 tests): the friend standing
and its presses, what each press changes before the answer and that what
was shown isn't changed in place, the routes, the sections' addresses and
lists, the edit form's body (only what changed; the site's fields as typed
entries, emptied as `null`; rich text escaped; a box never ticked left
unset; an audience alone), and the sources' rules.

The browser check (`scripts/e2e-profiles.mjs`, run by `e2e.mjs` after
4c's scenarios; `E2E_ONLY=profiles` alone): 35 checks. Someone else's
header and the one request it makes; follow and unfollow by pointer and
keyboard with focus kept; a friend request, accepted by the other account,
then ended after the question (Escape gives up first); mute and unmute;
block after its question (the page asked for again, the card alone,
Unblock, focus on the menu) and unblock; every section by its address in
the page (the timeline hidden and found again as it was, nothing asked
for, Back between sections); one's own profile edited in place (the
form's values and words, a refused handle at its field with what was
typed kept, only what changed sent, focus back on Edit profile); a picture
uploaded, made the profile's and removed; People paged and searched; 390
px with nothing sideways; a guest's header with nothing to press. It
makes no account and signs the run's other member in once (their fourth
of the ten an email may in fifteen minutes); the owner signs in no more
than before. The whole run, 23 November 2026: 491 of 491 (two earlier
runs on a machine running two other checks beside it each failed one of
4b's timed checks, "Mark all as read", and a run without these scenarios
one of 4c's).

## Decisions made here

- **Message** links to `/messenger?profile_id={id}`, UNA's parameter. The
  messenger isn't the member app's, so the gate sends the member to
  `neo_url` or says it isn't here yet (open question 2).
- **Report is not on a profile**: una-rs reports content only
  (`POST /content/{id}/report`, `reports.target_id` references `content`).
  See "What the API lacks".
- **Feature** is a staff action in the menu, by the permission
  (`identity.profiles.feature` in `GET /me`'s `permissions`), not in the
  owner's editor.
- **About lists the fields only when the page has no Info block**: the
  layout's starting profile page has `fields.profile_info` in its side
  column, so About is the profile's own words and when it joined.
- **A block asks for the page again** rather than rearranging the header
  itself: una-rs decides what of a blocked profile's page remains.
- **Toasts for menu presses only.** Follow and the friend control change
  their own words and keep focus; a press from a menu that closed says
  what it did.

## What the API lacks

Nothing blocked the slice; each is left out and named so the server can
decide.

1. **Reporting a profile.** `POST /content/{id}/report` takes content only.
   UNA reports profiles. A `POST /profiles/{id}/report` (and moderators'
   queue showing profiles) would let the menu offer it.
2. **Ties in a list's rows.** Done in slice M1: rows carry their actions
   (`ProfileRow.actions`, `Connected.actions`, `Member.actions`).
3. **The profile's ties aren't in the change stream.** A follow or a
   request made in another tab, or the other person accepting, shows when
   the page is opened again.
4. **`GET /profiles/{id}/connections` is the only way to learn the ties**,
   one request per header. Answering them with the layout's
   `identity.profile` block for a signed-in viewer would make it none.
5. **Mute and unmute answer `204`**: the menu's word comes from asking
   `connections` again.

## Not done

- Reporting a profile (above).
- A follow button on People's and the connections' rows (above): done in
  slice M1.
- Pages for a profile's handle (`/u/{handle}`, `/@{handle}`): the layout
  has none; `GET /profiles/by-handle/{handle}` is there for when it does.
- Creating another profile and deleting one (UNA's "More"), and the
  account's settings: stage 4's "settings".
- The edit form's `rich_text` fields are edited as plain text (paragraphs),
  so marks a value had are dropped when that field is changed; `media`
  widgets aren't drawn.
- A picture is not cropped or moved within its frame.
- People's browse lists by kind (online, by location) and its filters by
  fields (`where`).
- Screen readers, Safari, Firefox and touch weren't tested.

## Open questions

1. **Sections as `?section=`** (built) or paths of their own
   (`/profiles/{id}/followers`, as UNA's)? The query keeps every client and
   a guest on the profile; paths read better and need the layout's pages.
2. **Message's address**: `/messenger?profile_id=` until the messenger is
   built here; what it should be is that slice's decision.
3. **Editing in place** (built) or a page of its own? The in-place form can
   also be put on a `/profiles/{id}/edit` page if a site adds one to its
   layout.
4. **Follow on each row** of People and the connections lists: answered by
   slice M1, as row actions from a menu Studio composes.
5. **Report a profile**: add the server's side (above)?
6. **Handle addresses** (`/@handle`) for profiles in the layout, which the
   app would then answer with `GET /profiles/by-handle/{handle}`?
7. **The picture and the cover apply at once** (as NEO) rather than with
   Save: keep, or hold them until Save?
