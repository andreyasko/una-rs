# The member's writes: composer, comments, reactions (web client stage 4c)

Built 23 November 2026. What a signed-in member writes in the Solid app:
a short post with its attachments, a poll and a link's preview; its edit and its
deletion; the comment thread under an item; reactions, votes, favorites,
reposts and reports on items and comments. Stage 4a builds the feeds and the
item view these sit in, 4b the notifications.

Code: `web/src/compose/` (the composer, its editor, uploads, the draft),
`web/src/social/` (the bar, the thread, the questions, what is shown before
the server answers), `web/src/app/realtime.ts` (held entities),
`web/scripts/test-compose.mjs`, `test-social.mjs`, `e2e-compose.mjs`.

## What is built, and where it is placed

Each part sits in the member's page that stage 4a builds
([web-member.md](web-member.md), "Where the writes sit";
`web/src/member/seams.tsx`). A guest's pages carry none of it: the blocks
guests see are as stage 3 left them.

| Part | File | What it takes | Where it is |
|---|---|---|---|
| `Composer` | `compose/composer.tsx` | `contextId?` (a group to post into), `edit?` (`{ item, html }`), `onDone(activity)`, `onCancel` | The form, open: since 24 November in the place of the layout's `timeline.post` block once its closed line is pressed (`PostBlock`, [web-member.md](web-member.md), "What the page draws first"), on the home, the viewer's own profile and a group they may post into, with `contextId` there. As an edit, in a feed post's own place on its card and on its page (`ItemEdit`). A chunk of its own. |
| `ItemBar` | `social/actions.tsx` | the content's `id`, `viewer` (`ItemViewer`), `stats?`, `activity?` (for reposts), `votes?`, `favorites?`, `own?`, `commentsHref?`, `onEdit?`, `remove?`, `onRemoved?` | The last row of every card and of the item view (`ItemActions`), with votes on a discussion's own page; and under every comment of a thread. Part of the member's chunk. |
| `Thread` | `social/thread.tsx` | `target` (the item), `first?` (the first page), `canComment?`, `activity?` (`{ id, version }`, for live comments), `title?` | Under the item on its page, where the layout has `social.comments` (`ItemComments`), with the activity that shows the item when the tab holds one. A chunk of its own. |

What a list needs from the writes is in `social/bus.ts`: `onItems(listener)`
hears `posted`, `changed` (an edit) and `deleted`. The member app's store
(`member/store.ts`) is the listener: a post written goes on top of every
open feed it belongs in, an edit replaces its card, a deleted item leaves
every list and its page says it is gone.

Held entities are the socket's (`web/src/app/realtime.ts`; web-member.md,
"The socket"): `hold({ type, id, version })` returns its release,
`onChange(listener)` hears each change to a held entity. The thread holds
the item's activity beside the store's own hold of it; the registry counts
both.

This slice was built beside 4a with stand-ins for what 4a had not built: a
feed block for members (`MemberFeed`), a card (`MemberActivity`), a bar for
a block that draws its own item (`MemberItemBar`), and `social/mount.tsx`,
which handed the blocks guests see over to them. The join removed all four,
and `know()` in the bus, which told a thread which activity showed its item.

## The design pass

Parity is the jobs, not the screens. For each group: what UNA and NEO do, the
job, the patterns weighed, the one built.

### Where the composer lives

**UNA.** The Timeline's "post" block sits on top of the feed, always open: a
Froala editor, and tabs under it for a link, photos, videos and files, each
with its own uploader; the audience select and Post at the bottom. Editing a
post opens the same form in a popup.

**NEO.** A row on top of the feed: the viewer's avatar, a capsule that opens
the post form in a modal, and a button that picks pictures first. The form is
plain text (turned into paragraphs), media tiles, a poll, link previews.
Editing opens the same modal with the words alone.

**The job.** Say something to the people who follow me, now, with a picture
or a question if I have one; and not lose it if I'm interrupted.

| Pattern | For | Against |
|---|---|---|
| **A. In the page, a line that opens in place** | The feed stays in view, so what is being answered or quoted can be read while writing. No focus trap, no scroll lock, nothing to dismiss by accident. The same component edits a post where the post is. On a phone it is the page itself, with the keyboard under it. | Only where a feed is. Scrolling away leaves it behind (the draft is kept, so nothing is lost). |
| B. A dialog, opened from anywhere | Reachable from every page (a "New post" button in the frame, the palette). | A modal over the feed hides what one is writing about. On a phone a dialog with an editor, uploads and a poll is a page in all but name, with a second scroll. It costs UI SDK's dialog (about 42 KB compressed) before the first keystroke. |
| C. A page of its own (`/compose`) | Room for a long post; a link to it; nothing else competing. | A navigation away and back for two lines of text. Right for the Posts module's long form (title, cover, category, schedule), not for this. |

**Built: A.** A closed composer is one line with the viewer's avatar; pressed,
it opens in place with focus in the text. A draft found for the profile shows
its start in the line (until 24 November it opened the composer as the page
came, which moved the page); pressed, the composer opens with it and says
so. Since 24 November the line is the layout's `timeline.post` block, drawn
with the page, and the form's code is asked for on intent
([web-member.md](web-member.md), "What the page draws first"). An edit is the same form in the post's own card. B stays
possible without rework: the component doesn't know what holds it, so a frame
button can put it in the dialog wrapper later (an open question below). C is
for the long post, which this slice doesn't build.

Since 19 December a plus button in the box's row (More to create) lists the
site's other kinds from its add menu, each a link to that kind's form
(`compose/kinds.ts`); in a group's box the form opens in the group. The box
stays the place for a short update, and anything longer is one press away
from where one started writing. The draft stays, as when one scrolls away.

### The editor

una-rs's sanitizer (`crates/una-content/src/html.rs`) defines the HTML: `p`,
`br`, `strong`/`b`, `em`/`i`, `u`, `s`/`del`, `a` (`href`, `title`), `ul`,
`ol`, `li`, `blockquote`, `code`, `pre`, `h2`–`h4`, `hr`; links to `http`,
`https` and `mailto` only.

| Option | Compressed size (the server's gzip 6 / brotli 4, the larger) | For | Against |
|---|---|---|---|
| **Our own: `contenteditable`, the browser's commands, our serializer** | **9.2 KB** for the whole composer chunk, the editor about a third of it | No dependency. What it writes out is held to the sanitizer's allowlist by a test that reads the Rust source. | `execCommand` is deprecated, though every browser has it; no schema, so what a command leaves is normalized on the way out instead of prevented. No collaborative editing, no slash menu, no tables. Undo is the browser's. |
| ProseMirror's core (model, state, view, transform, commands, keymap, history, schema-list; 1.25 / 1.4 / 1.43) | **66.9 KB** (208 KB minified) | A schema that can be the sanitizer's allowlist exactly; structured paste; the editor NEO web could share. | Over the 60 KB this slice was given for a lazy chunk, for bold, italic and lists in a feed post. |
| Tiptap (core and starter kit, 3.35) | 123.3 KB | Batteries included. | Twice ProseMirror for wrappers this app would mostly not use. |
| Lexical (core, rich text, list, link, html, history; 0.53) | 83.4 KB | A fresh design. | Larger than ProseMirror, and its own node model to map to the allowlist. |

Measured by bundling each with esbuild (minified, production) and compressing
as `web/scripts/budget.mjs` does.

**Built: our own, for the short post.** The marks: bold, italic,
strikethrough, bulleted and numbered lists, a quote, a link. Ctrl/⌘+B and +I
are the browser's; Ctrl/⌘+Enter posts. **ProseMirror's core is the editor for
the long post** (the Posts module's form, with headings, code blocks and
images in the text), where 67 KB on a page that is all editor is a fair price
and a schema earns its keep. When it comes, the short post can take it too,
or keep this one; `compose/rich.ts`'s output is what either must produce.

How it holds the line:

- **Out.** `serialize` (`compose/rich.ts`) walks the editor's nodes and writes
  only the tags above, text escaped, every attribute dropped but a link's
  `href`, and that only for the three schemes. `<b>` is written `<strong>`,
  `<div>` lines are paragraphs, `<span style>` leaves its words.
  `scripts/test-compose.mjs` reads `TAGS`, the schemes and the link's
  attributes from the Rust source and fails when the editor writes a tag the
  sanitizer would drop; `scripts/e2e.mjs` sends every mark through the real
  server and reads it back unchanged.
- **In.** A post's `body_html` being edited, or a kept draft, is parsed into a
  document where nothing runs (`DOMParser`), written out by the same walk,
  parsed again and copied into the editor node by node. The editor never sets
  a string as markup.
- **Paste and drop** are taken as plain text; files among them become
  attachments. Markup from another page never reaches the editor. Where
  files aren't taken (uploads are off for the site or the member, a post is
  being edited, a form's field has none), text that comes with a picture of
  itself, as office apps copy it, is taken as text, and a file alone is
  answered with "Files can't be added here."
- Mentions and tags are una-rs's to find in the text (`@handle`, `#tag`).
  While a handle is typed, people who match are offered under the editor
  (`GET /search/profiles`), chosen with the arrows and Enter.

### Comment threading

**UNA.** Comments nest to any depth, each level indented, with "Reply" under
each and the replies loaded under a "Replies (n)" link; a flat view is a
setting. Newest or oldest first is a setting too.

**NEO.** The first page of comments under the item with a box below; a reply
names its parent.

**The API.** `GET /content/{id}/comments` is the top level, oldest first, a
page at a time; each comment says how many `replies` it has, and
`GET /comments/{id}/replies` reads them, to the depth the site allows
(deeper replies attach to the deepest level).

| Pattern | For | Against |
|---|---|---|
| **A. Nested as the API nests, each comment's replies opened where the reader asks** | A reply sits under what it answers. A long thread costs what is opened. It is the API's own shape: no reordering on the client. | Deep nesting on a phone runs out of width. |
| B. Flat, each reply quoting its parent | Reads top to bottom on any screen. | The API doesn't answer a flat thread with replies in time order; building one needs every level read. |
| C. Two levels shown, deeper ones flattened under the second | The usual phone compromise. | Hides structure the site chose to allow. |

**Built: A,** with the indentation narrowed from the second level (a line at
the start edge, 16 px then 12 px a level), so three levels fit 390 px.

- **Writing is optimistic.** A comment is in the thread at once, marked as
  being sent; the answer takes its place in the same row. A refusal takes it
  out, puts the words back in the box and says why at the box.
- **Others' comments arrive live without moving the reader.** While the whole
  thread is loaded, the thread holds the item's activity on the socket; its
  comment count is part of its version, so a comment anywhere changes it, and
  the thread reads its newest page again (and the newest page of each opened
  reply list). New comments that would land below the fold are put in at once;
  ones that would land in view, or while focus is in the thread, wait behind
  "Show n new comments", in a polite live region. Nothing on screen moves
  until the reader asks.
- **Deleting** asks first; the comment leaves and focus goes to the thread.
  una-rs keeps one that has replies as "Deleted comment", with no words and
  no author, until its last reply goes, so the replies can still be read.
- Bodies are plain text in the API and are shown as text.

### Reactions

**UNA.** A "Like" button whose hover opens a strip of emoji; a counter that
opens who reacted. Votes (up and down) are a separate control on kinds that
have them.

**NEO.** A button that gives the first kind; a long press (or the count)
opens the others.

| Pattern | For | Against |
|---|---|---|
| **A. A button that gives the first kind; resting on it or holding it opens the others over the page** | One press for the common case; the bar is as short as it can be and never moves; familiar from UNA and NEO. | Nothing on screen says a long press does more, and the keyboard and a screen reader each need a way in of their own. |
| B. A button that gives the first kind, and a small button beside it that opens the others in the page | The second button is a real control, one path for touch, mouse and keyboard. | 32 px more in every bar, and the page moves when it opens. |
| C. Every kind always shown | Nothing to open. | Six buttons under every item and every comment. |

**Built: A** (B was built first and replaced in December 2026). A mouse
resting on the button opens the others, as does holding a finger or a pen on
it; ArrowDown or ArrowUp opens them with focus inside, and Escape gives it
back; a screen reader on a touch screen meets "Choose a reaction" beside the
button. The timings and the looks are in [web-controls.md](web-controls.md),
"An item's actions". A finger or a key that asks for the choice when it can't
be loaded gets a toast; a resting mouse gets nothing.

Buttons are toggles (`aria-pressed`). A press shows at once; the counts are
then the server's (`GET /content/{id}/social`, as the writes answer nothing);
a refusal puts back what was shown and a toast says why. One write at a time
per bar: a press meanwhile shows too and waits for its turn, and of several
about the same thing only the last is sent (Like, then Love, sends Love).
While it writes the bar's buttons say `aria-busy` and look as they did.
The score and the viewer's vote come with the item; a vote is told to the
open lists (`voted`, `social/bus.ts`), so a row and the item's page agree.

**The report** is a dialog with una-rs's reasons as radio buttons and a note;
a second report of the same item is refused in the dialog, in the catalog's
words. One's own content offers no Report.

## Stage 4f: polls and who reacted

Built 23 November 2026. Code: `web/src/social/poll.tsx` (in the member's chunk, as
every card may carry a poll), `web/src/social/reactors.tsx` (a chunk of
its own, loaded on the first press), the pure parts in
`web/src/social/state.ts` (`pollMode`, `followed`, `tabsOf`), the checks in
`web/scripts/test-social.mjs` and `web/scripts/e2e-links.mjs`.

### Polls

**UNA** (`modules/boonex/polls`, and the polls in timeline posts). A poll's
answers are its "subentries"; a menu switches the block between the
answers and "View Results"; results can be hidden until one votes
(`hidden_results`); the author edits or deletes the poll from the entry's
menu. **NEO** on una-rs (`packages/app/components/una-rs/attachments.tsx`,
`RsPoll`). Each answer is a button: a press votes at once (optimistic, put
back if refused), then the results show, with "Results show after you vote"
for a hidden poll; no removing.

**The API.** `PUT /polls/{id}/vote` counts one answer, once and for good
(`409 already_voted` after; no change, no retraction) and answers the poll;
`GET /polls/{id}`; `DELETE /polls/{id}` for the item's author or
`social.moderate`. A poll has no closing date. Votes change the activity's
version (`polls_items_voted`), so a held card's poll follows the stream.

**The job.** Answer the question, once; see how others answered, when the
poll lets me; as its author, take it back.

| | For | Against |
|---|---|---|
| A. Each answer a button that votes (NEO) | One press | A slip of the finger or a stray Enter is a vote that can't be undone; a screen reader hears a row of buttons, not a question with one answer |
| **B. Radio buttons and a Vote button** (built) | A choice, then a deliberate press, for a vote that is final; the native radio group (one Tab stop, the arrows choose); the form says the vote can't be changed | Two presses |
| C. Results always, answers as bars to press (Twitter's) | Results at a glance | Shows how others voted before one chooses, which a poll hiding its results forbids; the same final-press problem as A |

**Built: B**, with UNA's switch between answers and results: "See results"
where the poll shows them to everyone, and "Back to voting".

### Who reacted

**UNA.** The reactions' counter opens a popup with a menu of tabs: "All"
(each person with the reaction they gave) and one per reaction, each a
list of people, read whole. **NEO** on una-rs: not built.

**The API.** `GET /content/{id}/reactions`, newest first, a page at a time,
`kind` for one reaction; people blocked either way are left out. The
counts by kind are `GET /content/{id}/social`'s `reaction_counts`.

| | For | Against |
|---|---|---|
| **A. The count is a button that opens a dialog of people, with tabs for all and each kind** (built) | UNA's shape, so its members know it; a sheet on a phone, a dialog in the middle of a wide screen; the list pages by cursor inside it | One more press than a popover |
| B. A popover under the count | Lighter; the page stays in view | A list that pages and scrolls in a popover is cramped, and on a phone it is a sheet anyway |
| C. A page of its own (`/…/reactions`) | An address | A navigation away from the item for a glance |

**Built: A.** The count left the reaction button (where it was a part of
the button's name) to be a button of its own, "3 reactions: see who
reacted", so the reaction button does one thing. The tabs are a tab list
(arrows, Home and End; mirrored right to left), each read when first
shown; "Show more" moves focus to the first person it added; following a
person closes the dialog.

### Decisions made here

- **No optimistic vote.** A vote is final and the results it shows may be
  hidden until the answer: the Vote button says "Voting…" and the results
  are the answer's. A refusal is said in the poll; `already_voted` (voted
  in another tab) shows the poll as it is now.
- **After voting**, focus goes to the results and "Your vote is counted."
  is said once (a polite status).
- **Live polls** follow the page's copy of the item (the stream's activity),
  unless it hasn't heard of the viewer's own vote yet (`followed`). An
  item's page that holds no activity (a post, a discussion) has its poll as
  it loaded, as its other counts.
- **Remove poll** is for the item's author (`own`), after the delete
  question (ask.tsx, "Remove this poll?"); focus then goes to the item.
- **The count by kind** for the tabs is the bar's when it has them, else
  one `GET /content/{id}/social` when the dialog opens.
- `Sheet` (`ui/dialog.tsx`) takes a class and `onSettled`, so this sheet
  can be a centred dialog on a wide screen and leave the page once it has
  closed.

### Not done

- Removing a poll as a moderator (`social.moderate` may; the app offers it
  to the author only, as it can't tell who holds the permission).
- Adding a poll to an item after posting (`POST /content/{id}/poll`).
- Who voted for what: una-rs doesn't answer it.
- A poll on an item's page that holds no activity isn't live.
- Who reacted to a comment shows the count only once known, as the bar
  does (comments carry no reaction count, "What the API lacks" 2).

## What a refusal looks like

Every refusal is worded from the catalog by its code, never from the server's
English: a field's error at its field (`aria-invalid`, described by the
message, focus moved there), anything else above the buttons.

| Where | Codes seen there |
|---|---|
| the text | `empty`, `too_long` |
| an upload's row | `too_large`, `unsupported_type`, `storage_full`, `network` (with Try again) |
| the attachments | `too_many`, `unknown_media` |
| the poll | `invalid_length` (question), `invalid_count` (answers) |
| the audience | `selected_empty`, `selected_not_friend` |
| above the buttons | `spam`, `quota_used_up`, `permission_denied`, `email_unverified`, `profile_required`, `polls_not_allowed` |
| a comment's box | `empty`, `too_long`, `comments_closed`, `spam`, `quota_used_up` |
| a toast (the bar) | `unknown_reaction`, `not_repostable`, `permission_denied` |
| the poll (4f) | `already_voted`, `unknown_option`, `permission_denied` |
| the report dialog | `already_reported`, `own_content`, `too_long` (note) |

Codes the modules' catalogs don't word (`empty`, `spam`, `quota_used_up`,
`too_large`, `unsupported_type`, `polls_not_allowed`, `own_content`,
`invalid_length`, `invalid_count`, `selected_empty`, `unknown_media`, and
4f's `already_voted` and `unknown_option`) are
worded by the app as `web.problem.<code>`, in English and Russian.

## Drafts

A post being written is kept in `localStorage` as
`una.draft.<account>.<profile>.<slot>`: the text as the editor writes it out,
the audience and the poll. Not the uploads: una-rs deletes one that isn't
attached within the site's time limit. It is written 400 ms after the last
change and removed when the post is sent or discarded.

- **Per profile.** Switching the profile a session acts as shows that
  profile's draft; one profile's words are never posted as another.
- **On a shared computer.** Signing out removes every draft
  (`app/auth.ts`). Another account signing in removes the drafts that aren't
  its own (the composer does, when it opens). A draft older than thirty days is
  dropped when read.
- **Read back safely.** A draft is put in the editor the way a post's
  `body_html` is: parsed where nothing runs, through the allowlist, node by
  node. Storage that someone else wrote to gains nothing.

## Budgets

Compressed as the server sends them (`npm run budget`'s measure), 23 November.

| | Before | After | Budget |
|---|---|---|---|
| First load | 42.0 KB | 42.1 KB | 50 KB |
| Takeover of a rendered page | 47.6 KB | 48.3 KB | 50 KB |
| First view | 48.5 KB | 48.6 KB | 57 KB |

What a member's page adds, beyond what every member page loads:

| A page with | Adds |
|---|---|
| an item and its bar | 7.3 KB |
| a feed block | 8.2 KB |
| a comment thread | 9.6 KB |
| the composer (when a feed that takes posts is shown) | 15.9 KB |
| the first press on a bar's menu | UI SDK's menu, as the account menu loads it |
| Delete or Report | UI SDK's dialog, as the confirm dialog loads it |

Those are the slice's own figures. Joined with 4a and 4b the takeover no
longer carries anything of this slice (`mount.tsx` and the blocks'
hand-over are gone): first load 42.9 KB, takeover 49.0, first view 49.4.
The bar is in the member's chunk (16.2 KB gzip in all); the composer is 9.1
and the thread 3.6, each asked for where one is shown.

## Security notes

- **HTML.** The app renders HTML only from the API's `*_html` fields. The
  editor's content goes out through `serialize` and comes in through `fill`;
  comments, names, file names and link previews are text nodes.
- **Links.** `safeHref` lets through `http`, `https` and `mailto`; the link
  field refuses anything else at the field. The server's sanitizer is the
  authority and adds `rel`.
- **Uploads** go to `/api/v1/uploads` on this origin (a fixed path, and the
  page's CSP holds `connect-src` to it), with the session's CSRF token. A
  link preview's picture is shown only from a path under `/api/`.
- **CSRF.** Every write is same-origin with the session cookie and carries
  `X-CSRF-Token`; una-rs checks `Origin`. Nothing here is a form post a
  third-party page could make.
- **Idempotency.** Every JSON write carries a key made once for the press, so
  a retry after a dropped answer doesn't post twice (checked in the browser).
  Uploads carry none; a failed one is retried by the person.

## What the API lacks

Nothing here blocked the slice; each is worked around or left out, and named
so the server can decide.

1. **A held post can't say so.** `POST /feed-posts` answers an `Activity`,
   and neither it nor its `Item` carries `moderation` (a `Post` does). The
   composer says "waiting for a moderator's review" when the answer has
   `object.moderation == "pending"`, which no answer has today. `Comment` has
   no `moderation` either.
2. **Comments carry no counts.** `Comment` has `viewer.reaction` but no
   `stats`, so a comment's reaction count is unknown until the viewer reacts
   (the count then comes from `GET /content/{id}/social`). A `reactions` count
   on `Comment` would show it for everyone at no extra request.
3. **Comments have one order.** Oldest first, with no `sort`. UNA offers
   newest first and "top".
4. **Comment threads aren't in the change stream** ([sync-design.md](sync-design.md),
   "Not yet in the stream"). The thread learns of new comments from the
   item's activity changing and reads its newest page again. An item that
   isn't shown as an activity on its page (a post, a discussion, a photo) has
   nothing to hold: there the thread catches up when the tab comes back.
   Holding an item by its content id, or a `comment` hint to the item's
   viewers, would close this.
5. **Reactions and votes answer `204`.** Each press costs a second request
   for the counts. Answering the `Summary` would halve it.
6. ~~A feed's item has no vote or score~~: `ItemStats` and `DiscussionStats`
   carry `score`, and `ItemViewer` the viewer's `vote`. Votes are still shown
   on discussions alone ("Open questions", 5).
7. **Editing a feed post takes the text alone** (`FeedPostChanges`): its
   audience, attachments and poll can't be changed after posting.
8. **The audiences a viewer may pick** come from the form's schema, which
   lists every `Audience`; what a particular viewer or group allows is found
   out by posting.
9. **Uploads have no Idempotency-Key** (documented in sync-design.md): a
   retry may leave an orphan, which una-rs cleans up.

## Not built in this slice

- The long post (Posts module: title, cover, category, scheduling, the
  server's own drafts and revisions) and its editing. A post's page has the
  bar (react, save, delete, report), not Edit.
- Picking friends for the audience "specific friends and levels": roles can
  be picked; friends need a people picker.
- ~~Voting in a poll~~ and ~~who reacted~~: stage 4f, above.
- Mentions and tags as links in a shown post: the server's HTML has them as
  text, and the app builds no HTML from text.
- Comment drafts: a comment being written is kept only while the page is open.
- Pinning, featuring and moderators' tools.

## Open questions

1. **A composer reachable from everywhere?** A "New post" in the frame that
   opens this composer in a dialog (pattern B beside A). Cheap to add; it
   costs the dialog's code on first use.
2. **A draft after the session ends by itself.** Signing out clears drafts;
   a session that expires leaves the draft so that signing in again finds
   it, readable in this browser's storage until then (thirty days at most).
   Stricter: clear on any loss of session, and lose the words with it.
   Or keep drafts in `sessionStorage`, which a closed tab ends.
3. **Live comments in view.** They wait behind a button. Putting them in at
   once when the reader isn't typing is the alternative; it moves the box.
4. **ProseMirror for the long post**: confirm before that slice starts, since
   NEO web would share it.
5. **Votes**: shown on discussions only. Which other kinds?
6. **The server's build must carry the new words.** The catalog is compiled
   into `una`; a binary built before this slice shows the keys. The browser
   check's first check now fails for such a binary, and nothing is stood in.
7. **Polls without a vote button** (NEO's press-to-vote) once una-rs lets a
   vote be changed? Votes are final today, which is why B was built.
8. **Who reacted for votes**: discussions' up and down votes have no list
   of voters in the API. Wanted?
9. **The reaction count as its own button**: it was part of the reaction
   button's name; now "3 reactions: see who reacted" is a second Tab stop
   in every bar. Keep, or open the list from a long press as well?
