# A profile's page and People (web client stage 4d)

Built 23 November 2026 ([review.md](private/review.md), "Web client track", stage 4:
"profiles"). What a signed-in member does on a profile in the Solid app:
follow it, ask to be its friend and answer a request, end a friendship,
mute and block it, write to it, share it; read its sections (about, its
content by kind, its followers, who it follows, its friends); edit their own
profile, picture and cover in its own header; and find people. Stage 4a
built the page these sit in ([web-member.md](web-member.md)): the layout's
profile page with stage 3's read-only header and the profile's timeline.
Slice 4g (below, "Types of profile and their addresses") put a profile's
type in its address, `/people/{id}` and `/organizations/{id}`, and gave
each section a path of its own, `/people/{id}/followers`.

Code: `web/src/profiles/` (`header.tsx`, `sections.tsx`, `edit.tsx`,
`people.tsx`, `people-list.tsx`, `ask.tsx`, `api.ts`, `logic.ts`,
`address.ts`, `profiles.css`), the blocks' place in `web/src/member/page.tsx`,
`web/scripts/test-profiles.mjs`, `web/scripts/e2e-profiles.mjs`.

## What a member can do

| Where | What | API |
|---|---|---|
| Someone else's profile | Follow and unfollow (a toggle, the followers' count with it) | `POST`/`DELETE /profiles/{id}/follow` |
| | Add friend; Cancel request; Accept and Decline a request they sent; Unfriend, from the menu, after a question | `POST`/`DELETE /profiles/{id}/friend` |
| | Message, when una-rs says the profile may be contacted (`can_contact`) | a link to `/messages/new?to={id}` |
| | The menu: Share (the system's share sheet, else the link copied), Mute or Unmute, Unfriend, Block (after a question) or Unblock, Report (the dialog items are reported with, a reason and a note), and Feature or Stop featuring for staff who hold `identity.profiles.feature` | `…/mute`, `…/block`, `POST /reports` (`subject_type: profile`), `PUT`/`DELETE /profiles/{id}/featured` |
| One's own profile (or any, with `identity.profiles.edit_any`) | Edit profile: the profile's form in its header's place | `GET /forms/identity.profile?id=`, `PATCH /profiles/{id}` |
| | The picture and the cover, replaced or taken off at once | `POST /uploads`, `PUT`/`DELETE /profiles/{id}/avatar|cover` |
| Any profile they may see whole | Its sections: Timeline, About, Content (posts, discussions, photos, videos, files, events, albums), Followers, Following, Friends | `GET /profiles/{id}/info`, `/{kind}?author=`, `/profiles/{id}/followers|following|friends` |
| `/people` | The site's people, page by page, and a search | the block's `GET /people?q=` |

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
profile page (`/people/{id}`) stays the page Studio composes; a section is a
path under it, `/people/{id}/about|content|followers|following|friends`
(and `?kind=` for content), shown in place of the timeline, which stays
where it was left (hidden, not dropped), so coming back to it asks nothing
and keeps every loaded page. Links follow in the page without moving the
scroll, Back and Forward walk the sections, and the address can be shared.
4d built them as the page's `?section=`; 4g made them paths, as the user
asked ("profile sections should have own paths"), which una-rs now
redirects the query to.

| | For | Against |
|---|---|---|
| A. `?section=` on the profile's page (4d) | Studio's page keeps deciding what surrounds it; any client, and a guest, opening the address gets the profile; no new route for the gate or the layout | The address isn't a path of its own |
| **B. Paths of their own (`/people/{id}/followers`, UNA's separate pages)** (built in 4g) | Reads better; UNA's shape | Was: pages the layout doesn't have, so a guest or NEO opening a shared link got "not found". Now `GET /layout/resolve` answers a section with no page of its own as the profile's page and names the section, so nobody does; the gate lists each |
| C. Tabs (`role="tablist"`) with no address | One pattern screen readers know | No address to share or to come back to by Back; a tab panel holding a paged list is a poor fit for the tab pattern |

The sections are a `<nav>` of links with `aria-current="page"`, the
counts beside Followers, Following and Friends.

Since 24 December 2026 they are the page's header's tabs
([web-controls.md](web-controls.md), "A context's header"), and the profile's
owner may add tabs of their own after them (docs/list-navigation.md, "Tabs on
a profile's page"). Scrolled, the header is compact: on a phone its More menu then
also has Message, the friend actions and, on one's own, Edit profile.

**Editing: in place** (built). Edit profile opens, under the header, the
profile's form (`GET /forms/identity.profile?id=…`: one request with the
fields, their words, their choices, the site's own fields and the current
values), with the picture and the cover above it. Saved, the header is
back with what changed and focus on Edit profile; una-rs's refusals are at
their fields (focus on the first), the rest above the buttons. The picture
and the cover apply at once, as NEO does (an upload is made the profile's
as soon as it is in, or taken off with Remove), so Cancel then reads Done,
and Cancel again while something typed isn't saved, which that press drops.
Formatted text (`rich_text`) is written in the composer's editor
(`compose/editor.tsx`), so its links, marks and lists stay. An optional choice
drawn as radios has Not chosen before the others, as a select does.
Save sends nothing while a field holds what can't be read
(`forms/unfinished.ts`: half a date, a mistyped number, a range with one
end): `FormData` has those as empty, which would erase the value. Each says
so at its field, focus on the first, and the form stays open.
Info (`fields.profile_info`) shows every type of field, a date and a time in
the reader's language and time zone; guests' pages write them as every
date there ([web-public.md](web-public.md), "The block kinds").
A cover that is there has Change cover on it as well, for the profile's own
account (`profiles/cover-button.tsx`).
A tab followed meanwhile closes the form.
A newer copy of the page that comes meanwhile (the profile changed elsewhere, or
its picture here) waits until the editor is closed, which stays with what is
written in it, as a group's settings do; then the page is drawn from it.

| | For | Against |
|---|---|---|
| **A. In the header's place** (built) | The profile stays the page: the timeline and the side column stay in view; nothing to navigate back from; the review's "inline editing where UNA has edit pages" | A long form of site fields makes a long header |
| B. A page of its own (UNA's, NEO's `/profiles/{id}/edit`) | Room; an address | A navigation away and back; the starting site no longer has the page (`/profiles/{id}/edit` resolves `404`) |
| C. A dialog | The page under it | A form with uploads and a dozen fields is a page in a box on a phone; UI SDK's dialog before the first keystroke |

**People.** The layout's `identity.people` block as a list of rows (the
picture, the name as a link, the handle), read as every list is
(`web/src/lists/controls.tsx`: the first page as it came with the page, the
next by its cursor; `GET /people` may answer a short page and still a
cursor). Its search is the page's header's (docs/list-navigation.md, "One
header"), `GET /people?q=`. A side column's people
block (Featured people) has the list alone. A follow button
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
| `ProfileEditor` | `profiles/edit.tsx` | Under the header while editing. Its picture and cover (`profiles/pictures.tsx`) are a group's Settings' too. |
| `People` | `profiles/people.tsx` | Every `identity.people` block; stage 3's list until its chunk comes. |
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
`crates/una-web/src/lib.rs`, `una.example.toml`), and since 4g a person's
and an organization's page and each of their sections (`/people/{id}`,
`/people/{id}/about`, … `/organizations/{id}/friends`) in place of
`/profiles/{id}`, which una-rs redirects before the gate is asked. A
profile's page by its handle has no address in the layout (open question
6). The pages go through the app's catch-all route, so `web/src/main.tsx`
is unchanged.

## Types of profile and their addresses (slice 4g)

Built 23 November 2026, from the user's rule: "in UNA profiles can have
types - so they're not /profiles, they are people, orgs, could be other
types, so the type name goes into url", and "profile sections should have
own paths".

| Before | Now |
|---|---|
| `/profiles/{id}` (a person) | `/people/{id}` |
| `/profiles/{id}` (an organization) | `/organizations/{id}` |
| `/profiles/{id}` (a group) | `/groups/{id}`, as before |
| `/profiles/{id}?section=about` (`content`, `followers`, `following`, `friends`) | `/people/{id}/about` (and so on) |
| `/profiles/{id}?section=content&kind=photos` | `/people/{id}/content?kind=photos` |
| `/people` (People) | `/people`, unchanged: the list has one segment, a person's page two |
| `/profiles/new`, `/profiles/{id}/edit` (the layout's form pages, NEO's) | unchanged: not a profile's page |

**Old addresses keep working.** una-rs answers `/profiles/{id}`,
`/profiles/{id}/{section}` and `?section=` on a profile's page with a `301`
to the page of the profile's type, for guests and members alike, before the
gate (`crates/una-web/src/redirect.rs`), and so a profile's page under
another type's segment (`/people/{id of an organization}` goes to
`/organizations/{id}`), keeping the rest of the query. A profile's kind
never changes, so the answer is cached for a day like UNA's addresses; it is
read from `una_identity`'s profile cache, so a page view asks the database
nothing when it is warm. A deleted profile, an id that isn't one and a kind
no module declares aren't redirected. The app's router leaves
`/profiles/{id}` links to the server (`SERVER` in `app/router.ts`), as it
leaves UNA's `.php` addresses. NEO, which asks the layout for
`/profiles/{id}`, is answered the page of the profile's type: `GET
/layout/resolve` treats the old address as the profile's own.

**Every address una-rs writes is typed**: the guests' pages
(`profile_href` in the templates and `profileHref` in their components),
the sitemap's profiles, notification emails' and pushes' links to a person,
the dashboard's Followers and Friends tiles (`/people/{id}/followers`), and
the redirects from UNA's `view-persons-profile` and the others.

**The registry.** A type of profile is declared by the module that owns it
with `Registrar::profile_type(ProfileType::new(kind, segment)
.with_sections(&[...]))` (`crates/una-kernel/src/profile_type.rs`): its
`kind` as `profiles.kind` names it, the first segment of its pages' paths,
and its page's sections. Identity declares `person` → `people` and
`organization` → `organizations`, each with `about`, `content`,
`followers`, `following` and `friends`; groups declares `group` →
`groups` with `about`, `members` and `content`. `AppState::profile_types()`
answers a profile's path (`path(kind, id)`, `section_path`) and reads one
(`read(path)`); everything above asks it, so no other code lists the types.
A kind or a segment declared twice, a segment the server or the app keeps
(`api`, `studio`, `profiles` …) or a section that isn't one word stops the
registry. The app learns the segments with every page: the gate's data
(`una-web`) carries `profile_paths` (`{"person": "people", …}`), which
`profilePath` in `app/embedded.ts` reads, the platform's three when a page
carried none.

**Each type has its own layout page.** A migration
(`20261123000417_layout_typed_profile_pages.sql`) moves the starting
site's profile page to `/people/{id}` and adds `/organizations/{id}` as a
copy of it, blocks and all (title `page.organization`), so Studio composes
the two apart, as UNA has a page for each. A section with no page of its
own is answered by `GET /layout/resolve` as its profile's page, with the
section named in the answer's new `section`; a page Studio adds at
`/people/{id}/about` takes its place there (for guests and NEO: the member
app shows its own sections, on the profile's page, whatever the layout
has at a section's path). So a guest, NEO or a crawler opening a
section's address gets the profile, not "not found": for guests the page is
rendered as the profile's page (its header and the side column's Info,
which is About's fields; the timeline in the main column), with the
profile's page as its canonical link, since that is what it shows.

**The app.** `profiles/address.ts` reads a section from the path
(`sectionAt`: `/people/12/followers` is `/people/12`'s Followers) and
writes it (`sectionHref`); the member's page asks the layout for the
profile's page (`pageOf`) once and moves between sections in it, as 4d did
with the query. Shared links (`shareUrl`), People's rows, the palette's
people, the account menu's "Profile" and notifications' links to a person
write the typed path.

**A module's own type.** What a module that adds one (UNA's other profile
modules) does:

1. `Registrar::profile_type(ProfileType::new("company", "companies")
   .with_sections(&["about", ...]))` in its `register`.
2. A layout page for it, `/companies/{id}`, with the `identity.profile`
   block, from its migration or composed in Studio.
3. Its paths in the site's `[web] member_routes` (`/companies/{id}` and
   each section), so the member app answers them.
4. The kind itself in `profiles.kind`, which is still the platform's
   `profile_kind` enum and `una_identity::ProfileKind`: adding a kind is a
   platform migration (`ALTER TYPE profile_kind ADD VALUE`) and a variant
   today, which a module outside this repository can't make (open question
   8). The test module in `crates/una-layout/tests/layout.rs`
   (`a_profiles_page_is_its_types`) declares one and resolves its pages.

## Server changes

4d: none. No route, schema, query or migration changed; `openapi.json` and
`.sqlx/` were as they were. `web/scripts/e2e-server.sh` takes `ADMIN_PORT`,
so runs side by side whose ports are one apart don't take each other's.

4g: the registry (`Registrar::profile_type`, `AppState::profile_types`),
the redirects, `ResolvedPage.section` and the layout's answers for
`/profiles/{id}` and a section's path, the migration above, `page.organization`
in the layout's catalog (English and Russian), `[web] member_routes`'
default, and the gate's `profile_paths`. No new query: the kind is read
from `una_identity::load_profiles_by_ids`' cache. See
[api-changelog.md](api-changelog.md) and [upgrade.md](upgrade.md).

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

### Slice 4g

`npm run budget`, 23 November 2026: first load 43.2 KB, takeover 49.2,
first view 49.7 (43.0, 49.0 and 49.4 before): `profilePath` and the
gate's `profile_paths` in `app/embedded.ts`, which the first load and the
guests' blocks share. Left to itself the bundler cut `embedded.ts` into a
chunk of its own (0.3 KB more and one more request); `vite.config.ts` now
keeps it with the app's other small modules every page loads.

Rust: the registry's own tests (`profile_type.rs`), the redirects read
from a path (`redirect.rs`) and answered (`a_profiles_old_addresses_lead_to_its_types_pages`:
`/profiles/{id}`, a section under it, `?section=`, another type's
segment, for guests and members; a deleted profile, an id that isn't one,
`/profiles/new` and `/profiles/{id}/edit` left alone), guests' pages at a
section's path (`a_profiles_sections_are_its_page_for_guests`), the
layout's typed pages, old address, sections and a module's own type
(`a_profiles_page_is_its_types`, `a_type_of_profile_is_declared_once`),
the gate's default list and data, the dashboard's tiles, and every test
that wrote `/profiles/{id}` (emails, pushes, the sitemap, UNA's
redirects). `npm test`: `test-profiles.mjs` (21) reads sections from the
path, `test-notifications.mjs` leads to a person's page by its type. The
browser check gains two in `e2e-profiles.mjs` (37): the old address lands
on `/people/{id}` for a member, and on a section's path with the
profile's page for a guest; the sections are checked by their paths.

## Decisions made here

- **Message** links to `/messages/new?to={id}`, the messenger's new
  conversation with the profile, which is the one they have when they have
  one (docs/web-member-messenger.md, "Starting a conversation"). 4d wrote
  `/messenger?profile_id=`, 4g `/messages?profile_id=` (addresses go by the
  content's name), and 4h, which built the messenger, settled it; the
  server sends the old `/messenger…` addresses there.
- **Report is on a profile's menu** since R1 (`POST /reports`,
  `subject_type: profile`).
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

1. ~~**Reporting a profile.**~~ Built 23 November: `POST /reports` takes
   a profile (`subject_type: profile`), and the menu offers Report; Studio's
   Moderation lists it (docs/api-shared.md, "Reports").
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

- A follow button on People's and the connections' rows (above): done in
  slice M1.
- Pages for a profile's handle (`/u/{handle}`, `/@{handle}`): the layout
  has none; `GET /profiles/by-handle/{handle}` is there for when it does.
- Creating another profile and deleting one (UNA's "More"), and the
  account's settings: stage 4's "settings".
- The edit form's `media` widgets aren't drawn. Its `rich_text` fields keep
  what the editor writes: a heading or a rule una-rs would keep, from another
  client, is dropped when that field is changed.
- An avatar is not cropped or moved within its circle; a cover is placed in
  its frame since 24 December ([web-controls.md](web-controls.md), "Placing a
  cover"). Nothing turns a picture, as UNA's cropper can: a photo that says
  which way up it is taken is upright in the frame.
- People's browse lists by kind (online, by location) and its filters by
  fields (`where`).
- Screen readers, Safari, Firefox and touch weren't tested.

## Open questions

1. ~~**Sections as `?section=`** or paths of their own?~~ Paths, decided by
   the user and built in 4g (`/people/{id}/followers`), with the layout
   answering a section as the profile's page so no client gets "not found".
2. ~~**Message's address**~~: `/messages/new?to=`, the messenger's (4h),
   in place of 4g's `/messages?profile_id=`.
3. **Editing in place** (built) or a page of its own? The in-place form can
   also be put on a `/people/{id}/edit` page if a site adds one to its
   layout.
4. **Follow on each row** of People and the connections lists: answered by
   slice M1, as row actions from a menu Studio composes.
5. ~~**Report a profile**~~: built 23 November (above).
6. **Handle addresses** (`/@handle`) for profiles in the layout, which the
   app would then answer with `GET /profiles/by-handle/{handle}`?
7. **The picture and the cover apply at once** (as NEO) rather than with
   Save: keep, or hold them until Save?
8. **Open `profiles.kind`** (4g): the URL side of a type is a module's
   declaration, but the kind is the `profile_kind` enum and the closed
   `ProfileKind`, so a module outside this repository can't add one. Make
   it `text` with a check of its form and the registry as the list (a
   rewrite of `profiles`, every `kind: ProfileKind` decode and the API's
   `ProfileKind` enum, which becomes a string), or keep it closed until a
   site needs a type of its own?
9. **Guests' sections** (4g): a guest on `/people/{id}/followers` gets the
   profile's page (header, Info, timeline), not the list. Render the
   connections for guests (a block kind per list, which the guests'
   renderers and the takeover's components would need), or keep the
   profile's page there?
10. **People in the rail** (4g): the rail's People (`/people`) is now
    highlighted on a person's page, which is under it (`isCurrent`), and
    not on an organization's. Keep, or highlight only `/people` itself?
