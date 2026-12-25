# The member app: groups (stage 4e)

Built 23 November 2026 for stage 4 of the web client track ([review.md](private/review.md),
"Web client track", "Stage 4: the member app" and "A design pass in every
stage"), on the member app of [web-member.md](web-member.md) (the gate, the
feeds, the item view, the socket) and the writes of
[web-member-compose.md](web-member-compose.md). Before it, `/groups/{id}` was
in the gate's list for its timeline under stage 3's read-only header, and a
member on `/groups` or `/groups/new`, which the rail and the account menu
link to, was told "Not here yet".

A signed-in member can now find groups and see their own, create one, join,
ask to join, cancel a request, accept or decline an invitation and leave;
share a group; invite people; open the group's conversation; read a group's
About, Members and Content; and, as the group's moderators, admins and
owner, answer requests, change roles, remove, ban and lift bans, withdraw
invitations, make and revoke an invite link, edit the group, give it away
and delete it, all on the group's own page.

## What's where

| Path | What |
|---|---|
| `web/src/groups/routes.ts` | Which address is which: a group's sections and its invite link's landing (`screenAt`, `sectionPath`); `/groups/new` is the layout's. The member's page reads it on every address, so it is apart from the rest. |
| `web/src/groups/model.ts` | Everything decided without the page, which Node runs as it is: the viewer's standing and what the header offers (`standing`, `groupMay`), what each member's row offers by the viewer's role (`memberActions`, the server's rules), the content lists' routes and rows, a list's pages, what a form sends (`changes`). |
| `web/src/groups/store.ts` | The groups this tab was answered, one copy each, as the acting profile sees them: the header on every section, the composer's right to post and the list's cards read it. |
| `web/src/groups/api.ts` | Every route of the groups the app calls; writes through `app/send.ts`. |
| `web/src/groups/header.tsx`, `groups.css` | The header: name, count, who may see it, the viewer's role, the join button, Invite, Group chat, Share, Leave, Report (social/ask.tsx's dialog), and the sections. |
| `web/src/groups/dialogs.tsx` | Leave's question, Share, and Invite with its invite link: UI SDK's dialog, loaded when asked. |
| `web/src/groups/confirm.tsx` | "Are you sure?" before remove, ban, giving the group away and deleting it (a name to type for the last). |
| `web/src/groups/screen.tsx` | A group's About, Members, Content and Settings (`GroupSection`), which the group's page shows in its timeline's place; the app's own page: the invite link's landing. |
| `web/src/groups/members.tsx` | Members, and for moderators Requests, Invited and Banned with the row's tools. |
| `web/src/groups/content.tsx` | What was posted in the group, by kind. |
| `web/src/groups/settings.tsx` | A group's Settings: the layout's `groups.edit` form (`GET /forms/groups.edit?id=`), which stays in Settings after a save and keeps the answer so the header says the new name at once, and deleting the group under it. A new group is the layout's form too, `groups.new` ([web-member-forms.md](web-member-forms.md)). |
| `web/src/groups/list.tsx` | The list of groups (`groups.list` in a page's main column). |
| `web/src/member/page.tsx` | Puts them in the member's page: `groups.view` is the header, a section under it in the timeline's place, `groups.list` in the main column the list; the invite link's landing is shown before the layout is asked. |
| `crates/una-web/src/lib.rs` | `MEMBER_ROUTES` gains `/groups`, `/groups/new`, `/groups/{id}/about`, `/members`, `/content`, `/edit` and `/join`. |
| `crates/una-web/i18n/{en,ru}.json`, `modules/groups/i18n/{en,ru}.json` | `web.groups.*`; `form.groups.handle` and its help, `problem.group_limit` and `problem.invalid_handle` in the groups module's catalog. |
| `modules/groups/src/api.rs` | `ViewerMembership` says what the role allows (below, "Server changes"). |
| `web/scripts/test-groups.mjs`, `web/scripts/e2e-groups.mjs` | The checks. |

## What UNA and NEO do

**UNA.** A group is a profile page (`view-group-profile`) with an actions
menu: Join (or "Pay and join"), Leave, Subscribe, and a "More" popup with
Manage, Edit, Edit settings, Invite, Delete, Notes and Audit. Its submenu has
the timeline, Info (`group-profile-info`), Comments and Fans
(`group-fans`). "Manage" (`group-manage`) is a page of its own: a grid of
fans with checkboxes and bulk actions, tabs for admins and requests, and per
row "Make admin", "Remove". Invite is a page (`invite-to-group`) that picks
people from the site; Edit and Settings are form pages; Delete is a page
that asks. The list is `groups-home` with Top, Search, Joined, Followed and
Manage as tabs of a submenu. A request to join is answered from a
notification or the Manage page.

**NEO web.** The group's page renders `groups.view` with a Join button (Join,
Ask to join, Cancel request, Leave; nothing for an invitation, a ban, the
owner, or an invite-only group), an Edit link to the layout's
`/groups/{id}/edit` form, and a staff "feature" toggle. The list is the
`groups.list` block, cards with the member count. There is no members list,
no requests, no roles, no bans, no invitations and no invite links: those
are the API's alone.

**The jobs.** Find a group worth joining and get in; know where you stand in
it (member, waiting, invited, out); see what it is, who is in it and what was
posted there; bring people in; and, for those who run it, keep it: answer
who asks, give people roles, put out who must go, change what the group is,
hand it on or end it.

## Patterns weighed

### Where a group's admin tools are

| | For | Against |
|---|---|---|
| **A. On the group's page: the Members section is the admin's list too** (built) | The job is about people, and the list of people is where they are; one place for the member and the moderator; a request is answered where the member is seen; what a row offers is what the viewer's role allows, nothing else | A moderator looking for requests opens Members, then Requests (the count isn't in the header; below, "Open questions") |
| B. Studio screens for groups | Staff's tools in one place | A group's owner isn't staff and has no Studio; two places to keep in step |
| C. UNA's "Manage" page: a grid with checkboxes and bulk actions | Many rows at once | A second list of the same people; bulk actions on a few dozen rows a week buy little and make a mistake larger |

### A group's sections

| | For | Against |
|---|---|---|
| **A. Each section an address of its own under one header** (built: `/groups/{id}`, `/about`, `/members`, `/content`, `/edit`) | Back, a shared link and a notification lead to the right one; the timeline stays the layout's page, as Studio built it | Until 24 November the sections were the app's own pages, so moving between the timeline and a section drew the header again and asked for the timeline's page anew ("One page per group" below) |
| B. Tabs inside `/groups/{id}` (`?tab=members`) | One page | A query the layout doesn't know; a tab's state lost by a reload unless written to the address anyway |
| C. Everything stacked on one page (UNA's blocks) | No navigation | The members and the content of a large group push the timeline away; nothing to link to |

The lists in a section (Requests, Banned; Posts, Events) are addresses too
(`?status=pending`, `?kind=events`).

### One page per group

**The report (24 November).** Going between Timeline, About, Members and the
rest worked, but every return to Timeline drew the group's header again, and
its height changed: the header showed the group's description on the
timeline alone. The timeline was the layout's page (`/groups/{id}`, its
`groups.view` block the header), the sections a screen of the app's own
(`GroupScreen`, with a header of its own), so a switch took one tree down
and put the other up, and coming back asked for the layout's page again.

| | For | Against |
|---|---|---|
| **A. A group's sections are sections of its layout page, as a profile's are since slice 4g** (built) | One render path: the page and its header stay, only what is under the header changes, as on a profile's page (`/people/{id}/followers`); Studio's page for groups is the page of every section; the timeline is kept as it was left while a section is shown | A section's first load asks for the group's page (the server's shell doesn't resolve a section's address for groups yet), one request it didn't make before |
| B. A frame of the app's own per group, kept by the group's id, with the layout's page inside it for the timeline | Sections never touch the layout | Two things own the header again: the layout's `groups.view` block and the frame; Studio's page for groups stops deciding what is above the timeline |

**Built: A.** `groupSectionAt` (`groups/routes.ts`) says which section of
which group's page an address is; `member/page.tsx` shows the address by
that page (`pageFor`), keeps it while the address moves between its
sections (as it does between a profile's), gives the header the section it
is on, and shows the section (`GroupSection`, `groups/screen.tsx`, a chunk
the page waits for on a first load of a section, docs/web-member.md, "What
the page draws first") under the header in the timeline's place, the
timeline and the composer kept hidden meanwhile. A section names the tab
after itself and the group. `GroupScreen` is left with the invite link's
landing. A profile's sections already worked this way; the
browser check holds both (`scripts/e2e-layout.mjs`: Timeline → About →
Timeline keeps the header the same element, in the same place and size, and
asks for no page).

Since 24 December 2026 the header is the page's own
([web-controls.md](web-controls.md), "A context's header"), as a person's and
an event's, and its admins may add tabs to it (docs/list-navigation.md, "Tabs
on a profile's page"); Settings has the group's picture and cover.
Its menu starts with Edit group, at both sizes, which is Settings, for those who may edit
it, and its cover has Change cover on it (`profiles/cover-button.tsx`). The
form that makes a group takes both pictures too. A group with no cover has
no band for the button: its first is chosen in Settings.
Scrolled, the header is compact: an invited person has Accept in its line
and Decline in its menu, and on a phone Group chat is in the menu too.

**The header no longer shows the description**, on any section: it is on
About, whole, and a block can show it where a site wants it (there is no
group information block for the side column yet: "Not done").

**Coming back to a page by a link** (the home, a group, a profile, from
anywhere) draws the copy this tab holds at once, its feeds as they were left
as by Back, and asks for the page again behind it: what is new in its feeds
waits behind "N new posts" (`refreshed` in `member/store.ts`), and only a
page whose blocks or whose other blocks' answers changed (Studio changed it)
is drawn anew; the group itself, its name or its count, changes in the header. The copies
are the viewer's: another profile or another person signing in forgets them
(`claim`).

### The join button

| | For | Against |
|---|---|---|
| **A. One button saying what it does now; an invitation, a ban and an invite-only group in words** (built) | Nothing is offered that would fail; the owner sees no Leave they can't use; an invitation is visible (NEO shows none) | — |
| B. NEO's button with nothing for an invitation | Fewer states | An invited member can't accept from the group's page |

Leaving asks first and says what coming back takes (by the join policy);
cancelling a request and declining an invitation don't ask, as both are
undone by pressing again.

### The group's content

Over each kind's list, a member who may post in the group gets a button
for that kind's new form with `?context_id=` (Write a post, New event…),
which the form takes as the group (18 December 2026).

| | For | Against |
|---|---|---|
| **A. Each kind's own list in the group's context** (built: `GET /posts?context=`, and the same for discussions, events, photos, videos, files, albums) | A page is one request with whole items, and only what the viewer may see; each kind in its own order (events coming first, discussions by activity) | Seven tabs, some of them empty in most groups; a site without a module has a tab that fails |
| B. `GET /groups/{id}/content` | One list of everything | It answers ids and kinds only: a page of twenty would be twenty-one requests, which the guardrails forbid |

### Inviting

| | For | Against |
|---|---|---|
| **A. A dialog from the header: people found by name, Invite on each; an invite link under it for moderators** (built) | Done from where the group is; several people in one go | — |
| B. UNA's invite page | Room for a long list | A navigation away for a moment's job |

Someone who is in the group already can't be invited: una-rs answers
`already_member`, said at their row.

An invite link is shown once (`x-una-secret`: una-rs keeps only its hash),
in a field that selects itself, with Copy; it can be revoked while the dialog
is open. Its address, `/groups/{id}/join?token=`, is a page of the app's
that names the group (when the viewer may see it; a secret group's link
names none) and has Join.

The people found are Members' rows (`rows/person-row.tsx`), with Invite at
the end; what una-rs refused is said under the row it is about, until the next
press. Invite, Make a link and Revoke each go once they are done, so focus
goes to what stands in their place: the row's "Invited", the link made, Make a
link. These changes have no view transition: a status, or one field, in an open
dialog.

### Finding groups

| | For | Against |
|---|---|---|
| **A. The layout's `/groups` page with the list block as a finder: search, All groups and Your groups, Create a group** (built) | Studio still decides what is on the page; the first page comes with it; Your groups is the job a member has most | — |
| B. A screen of the app's own | Designed as a whole | Studio's page for groups would mean nothing to members |

A card shows the group's cover, filling a 16:9 room, or its own
picture or first letter without one (docs/web-controls.md, "A context's
header"). It offers Join or Ask to join by the group's policy, and shows the
viewer's role in groups they are in (by `GET /me/groups`, asked once). Search, the tabs and Create a group are the
page's header's since 24 December 2026, as in every section
(docs/list-navigation.md, "One header").
Since slice M1 the way in is the card's row actions: what the `group_row`
menu Studio composes offers on it, as `GET /groups` answers each group's
`actions` (Join, Ask to join, a request to withdraw by pressing Requested
again, an invitation to accept; nothing for a member, someone banned, or a
group joined by invitation without one). A member's row in Members has the
`profile_row` actions (Follow by default) beside the moderators' menu.
docs/web-frame.md, "Row actions", has the design.
Creating is the page `/groups/new`, which the account menu and the Create
button link to, not a dialog: the form has six fields and help, and a link to
it is shareable. Since 19 December it is the layout's form block
(`groups.new`), drawn by the same renderer as every other kind's
([web-member-forms.md](web-member-forms.md)); its button says Create group
(`form.groups.new.submit`).

### Destructive actions

Remove, ban and giving the group away ask in a dialog that opens on Cancel,
naming whom and where. Deleting the group asks for its name to be typed (the
pattern of tools where one press loses everything posted in it); the button
waits until it is. A role change doesn't ask: it is undone the same way.

## Decisions made here

- **What the header and the rows offer is the API's word** where the API says
  it (`viewer.can_*`), and the server's rules otherwise (`memberActions`:
  roles act only downwards, only the owner names admins and gives the group
  away; `model.ts` names the server's file). Every write is checked there
  again; a refusal is shown on the row or in the dialog, in the catalog's
  words.
- **After every membership write the group is asked for again**, so the
  header is the server's, not a guess; when the viewer's membership changed
  on the timeline (they joined, left or were let in), the page is read
  again, because what a closed group's timeline shows changed with it. Focus
  goes to the button that took the place of the one pressed, also in the
  header drawn anew.
- **The composer follows the group as it is now**: joining shows it above the
  timeline at once (the header's store, read by `member/page.tsx`).
- **Approve and Decline are on the request's row**, the job done most; every
  other action of a row is in its menu, which loads UI SDK's menu on intent.
- **A row a write takes out leaves the list, and focus goes to the row that
  took its place** (or the list's tabs), also after a dialog.
- **The about text is shown whole on About**, and nowhere in the header
  since 24 November ("One page per group"); the facts (who may see, join
  and post, the count, the day it was made) are on About.
- **Group chat opens the group's conversation** (`PUT
  /groups/{id}/conversation`, which makes it the first time) and goes to
  `/messages/{id}` (`/messenger/{id}` until 4g), the messenger's conversation (4h).
- **An edit sends only what changed**, so two admins changing different
  fields don't undo each other. Since 19 December the form is the layout's
  `groups.edit`, drawn by the shared renderer, which compares with what the
  form opened with (and, after a save, with what was saved). Emptying the
  handle takes it away (`"handle": null`, which una-rs took as "unchanged"
  until then).

## Server changes

`ViewerMembership` (a group's `viewer`) gains three fields, in the groups'
own types: `can_moderate` (moderators and above: requests, the other member
lists, remove and ban below their role, invite links), `can_invite` (any
member of an open group, moderators and above otherwise) and `can_delete`
(the owner: delete, give away), computed where `can_post` and `can_edit` are
(`modules/groups/src/api.rs`). A new test,
`the_viewer_is_told_what_its_role_allows`, holds each to what the routes
answer for an owner, an admin, a moderator, a member, an outsider and a
pending request, before and after the group's policies change. Not breaking
(fields added to an answer); in `docs/api-changelog.md`. `openapi.json` and
the client's `schema.ts` are regenerated. No route, query or migration
changed.

The groups module's catalog gains `form.groups.handle` (the form spec names
the field and had no words for it) with its help, and words for two codes
its routes give that had none: `group_limit`, `invalid_handle`.

## Budgets and checks

`npm run budget`, 23 November 2026: first load **43.0 KB** (42.9 before; the
entry's list of lazy chunks grew), takeover **49.0** (49.0), first view
**49.4** (49.4). Nothing of groups is in any of them: the member's chunk
(`page`, 16.8 KB gzip, 16.2 before) gained the routes, the store and the
placements; the header is a chunk of 4.6 KB with its CSS of 1.2, the
sections (`screen`) 7.7, the list 2.6, the dialogs 2.9, the confirm 1.0.

`npm test` runs `scripts/test-groups.mjs` (26 tests: the addresses and the
gate's list, the header's states, every role against every member's status,
the content rows, what the forms send, and the sources: no markup, no
timers, writes only through `api.ts`). `cargo test -p una-groups`: 18,
with the new one.

The browser check (`scripts/e2e-groups.mjs`, run by `e2e.mjs` after the
notifications; `E2E_ONLY=groups` alone): 40 checks, and the whole run 496
of 496 on 23 November 2026. It makes no account: the
run's other member joins, its writer owns the groups, its first member is
invited. The two sign in once each in the browser, and the scenario moves
between them and back to the owner's session by their cookies, so the owner
signs in no more than before and no sign-up is added.

## Not done

- **A group's information as a block.** The description left the header
  (24 November) and is on About; a block that shows it (for a side column,
  as UNA's group info block) needs a block kind of its own.
- **A section's first load in the server's shell.** The member's shell
  carries the page for `/people/{id}/about` but not for `/groups/{id}/about`,
  whose page the app then asks for: the server's resolve would answer a
  group's section as it answers a profile's.
- **Staff on a group they don't run.** `groups.manage_any` lets staff act as
  the owner, audited; `viewer` is the profile's own membership, so staff who
  aren't in a group see a member's page of it (open question 2).
- **The invite links a group has.** una-rs lists none (`POST` and `DELETE`
  only), so a link can be revoked only while the dialog that made it is
  open.
- **An invite link for a guest.** `/groups/{id}/join` is a member's page; a
  guest who opens one is shown guests' not-found page, not asked to sign in
  and brought back (the guests' pages are stage 3's, and the takeover has no
  room for a route of its own).
- **The invitation on a list's card.** `GET /me/groups` answers active
  memberships only, so a card doesn't say "Invited"; the group's page does.
- **Pictures for groups.** The API has them since 24 December 2026:
  `Group` answers `avatar` and `cover`, which the group's admins set (`PUT`
  and `DELETE /profiles/{id}/avatar|cover`), and `createGroup` takes
  `avatar_media_id` and `cover_media_id`.
- **A request's count in the header**, and a notification of a request
  leading to `?status=pending` (the notifications' targets are 4b's
  `logic.ts`).
- **Guests' pages** of a group's sections: `/groups/{id}/about` and the
  others are member pages; a guest gets the not-found page.
- Screen readers, Safari, Firefox and touch weren't tested.

## Open questions

1. ~~**Report a group**~~: answered 23 November: reports cover groups,
   people and messages (docs/api-shared.md, "Reports"); the header has
   Report for everyone but the group's owner.
2. **Staff's tools on the group's page**: say staff's powers in the group's
   answer (a field beside `viewer`) and offer them there, audited as they
   are, or keep staff's work on groups in Studio (which has no groups screen
   yet)?
3. **Requests in the header**: show "3 requests" to moderators on the
   group's header (needs a count in the group's answer), or leave them in
   Members?
4. **Content's kinds**: seven tabs always, or only the kinds the group has
   (needs a count by kind, or `GET /groups/{id}/content` answering whole
   items)?
5. ~~**The messenger's address**~~ for a group's conversation:
   `/messages/{id}`, by the user's rule that addresses go by the content's
   name (4g).
6. **Deleting a group asks for its name.** Keep, or a plain "Are you sure?"
   as for the rest?
