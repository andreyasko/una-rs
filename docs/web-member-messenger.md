# The member app: the messenger (stage 4h and 4i)

A plan, 23 November 2026, for the messenger in the Solid app's member app.
The server slice, stage 4h and stage 4i are built (24 November; "The server slice, built", "Stage 4h, built" and
"Stage 4i, built" below). It is the design
pass the track asks for before a group of screens: what UNA and NEO do, the
job each screen does, the patterns weighed with one proposed, and the
questions the user answers before it's built. It sits on the member app of
[web-member.md](web-member.md) (the gate, the socket), the writes of
[web-member-compose.md](web-member-compose.md) (the editor, uploads, drafts),
and the frame of [web-frame.md](web-frame.md) (the rail, the phone bar).

The user's words (23 November): "plan messenger next, use /messages - we
generally go by the content type name - /posts /groups /messages /events ...
like folders". So every address of the messenger is under `/messages`.

## What una-rs gives a client today

The messages module (`modules/messages`):

| Job | Routes | Notes |
|---|---|---|
| The inbox | `listConversations` (`filter` all, unread, starred, saved; `q` title or another member's name or handle) | Keyset pages, newest message first. A `Conversation` has up to 10 members (the viewer last), `member_count`, the last message's excerpt, `unread` and `mentions` (each capped at 99), `context` (a group's or an event's talk), the viewer's `role`, `muted`, `starred`, `last_read_message_id`, `cleared_message_id`, and a `version` for the stream. |
| Start one | `startConversation` (`member_ids`, `title`, `text`, `media_ids`) | One other member is a direct conversation, unique per pair: an existing one answers `200` and spends no quota. Two or more is a group with the viewer as owner (`max_members`, 50 by default). `contactable_by` and blocks refuse (`403 contact_restricted`, `blocked`). `messages.start`, 60 an hour. |
| A group's or an event's talk | `openGroupConversation`, `openEventConversation` (`PUT`) | Made the first time a member asks; its members follow the group's or the event's; nobody owns, renames or adds to it (`409 context_conversation`); up to `max_talk_members` (500). |
| Read | `listMessages` (`from`, `order` older or newer), `getMessage` | Pages of 20, a cursor that remembers its way; history opened at a message either way. |
| Write | `sendMessage` (`text`, `media_ids` up to 10, `reply_to_id`), `editMessage` (text only), `deleteMessage` (leaves a tombstone) | Sanitized rich text (the content sanitizer); `messages.send`, 600 an hour; `403 admins_only` in a talk whose group lets only its admins post. |
| React | `listMessageReactions` (the site's 1 to 20 emoji), `PUT`/`DELETE /messages/{id}/reactions/{emoji}` | `Message.reactions`: emoji, count, mine. |
| Mentions | in the text (`@handle`) | `Message.mentions` says what to link; resolved to the conversation's members. |
| Search | `searchMessages` (one conversation, `q` 2 to 100 characters), `listConversations?q=` | No search across conversations. |
| Saved | `PUT`/`DELETE /messages/{id}/save`, `listSavedMessages` (all, or one conversation's) | The viewer's own; `MessageViewer.saved`. |
| Mute, star | `updateConversation` (`muted`, `starred`; `title` for a group's owner) | |
| Members | `addConversationMembers`, `removeConversationMember` | A group's owner; anyone removes themself. |
| Leave, hide, clear | `hideConversation` (a direct one hidden until the next message; a group or talk left), `clearConversation` (the viewer's history starts after the newest message) | Leaving a talk sticks until it's opened again. |
| Read state | `readConversation` (`message_id`), `unreadConversations` | The `messages` badge of the stream is the count of conversations with unread messages. |
| Typing | `typingInConversation` | Passed on at most every 2 s per member. |
| Staff | `listMessages`, `getMessage` under an open elevation of `messages.moderate`, each read audited ([access-model.md](access-model.md), "Messages") | Staff never search, react, save or write in it, and `getConversation` stays `404`. |

**Live.** `conversation` is a sync type: the stream sends held
conversations that changed or are gone, and the viewer's conversations that
changed since the cursor, held or not; the badge `messages` comes in every
`sync` frame. Messages are not a type. Members get hints on their topic,
ids only: `messages.created` (with `author_id`), `messages.updated`,
`messages.deleted`, `messages.reacted`, `messages.read` (who read up to
which message), `messages.typing`, `messages.conversation`, and to the
viewer's own devices `messages.cleared` and `messages.saved`
([sync-design.md](sync-design.md), section 2).

## What UNA and NEO do

**UNA** (`modules/boonex/messenger`). One page, `page.php?i=messenger`, a
three-column app inside the site: a menu of sections (Inbox, Direct,
Groups, Threads, Saved, Starred, Reactions and mentions), the list of
"lots", and the talk. A member toolbar icon (`notifications-messenger`) and
the account menu carry the unread count; NEO's tab bar has it third. A
profile's "Message" action opens `page.php?i=messenger&profile_id=`.

| Screen | What it does |
|---|---|
| Lots list | Avatars or initials, title or names, the last jot's brief, time, unread count; a search box over titles, participants and content (`bx_messenger_search_criteria`); a "create" menu: standard, friends, followers, broadcast. |
| Talk | A header with participants and a menu: add participants, info, files, media, settings, star, mute, clear (the whole history, for everyone), leave, delete, video call (Jitsi). Jots with avatars, a date divider, "viewed" marks, a typing line, threads of replies, reactions (any emoji), and a jot menu: reply, reaction, edit, remove, save, share, thread. |
| Composer | Quill with a toolbar (bold, italic, underline, strike, link, quote, code, colours), emoji, Giphy, files up to 5, video recording, mentions. |
| Info panel | Participants, files, media of the talk. |

**NEO** (`neo/packages/app/components/elements/messenger*`,
`lib/una-rs/messenger.ts`). The block `messenger` on the page
`/messenger/{section}/{id}` (`inbox`, `direct`, `favorites`, `saved`).
Desktop: the list beside the talk; phones and native: a stack, list then
talk, with the page's header. A "+" opens a modal that picks people
(`SelectUsers`) and starts the talk. The talk's header has a search toggle
(the field replaces the title) and a gear with UNA's lot menu (star, mute,
edit participants, info, leave, delete, files, clear, settings). A jot has
Reply, the reactions molecule and a menu (edit in its own composer, remove,
save), a "N new messages" line above the first unread, and a reply quoted
above it. Saved lists talks holding saves, then each one's saved jots. On
una-rs `messenger.ts` maps all of it onto the routes above; a group's or an
event's talk can't be opened from NEO yet.

**The jobs.**

1. Write to a person, or to a few people at once, from wherever I meet them
   (their profile, a list, the inbox).
2. Talk with a group or an event's people where they already are.
3. Know what's new without opening everything: which conversations, how
   many, whether someone mentioned me; in the tab when it's in the
   background.
4. Read a conversation from where I left off, and go back further.
5. Reply: to the conversation or to one message, with words, pictures and
   files, mentioning people.
6. React, edit and delete what I wrote.
7. Find a message again: by its words, or because I saved it.
8. Keep a conversation in its place: mute it, star it, clear my history,
   leave it, and for a group I made, name it and choose who is in it.
9. See that the other side is there: typing, and (if wanted) seen.
10. For a talk's moderators, take out what doesn't belong; for staff,
    handle a reported message.

## The proposed layout

The messenger is the app's own screen, not a layout page: Studio has no
blocks for it, as UNA's `messenger` page has one block that is the whole
app. It fills the main column under the frame's bar and beside its rail,
with no side column, and is as tall as the window: on wide screens each
pane scrolls on its own, so the composer and the list stay put.

### Wide screens (the messenger 680 px or wider)

Two panes: the inbox (320 px, 280 under 900) and the open conversation.
Details (members, the conversation's settings, its saved messages and
search hits) open as a third pane at the inline end when the messenger is
1100 px or wider, and over the conversation below that.

```
1280: rail expanded
+------------------------------------------------------------------------------+
| [mark] Site       [ Search              Ctrl K ]          [bell 3] [Ana v]   |
+----------+-----------------------------+-------------------------------------+
| Home     | Messages        [New]       | (B) Bo Lee                [?][i][..]|
| People   | [Search conversations    ]  |     typing...                       |
| Posts    | (All) (Unread) (Starred)    |-------------------------------------|
| Groups   |-----------------------------|           --- Yesterday ---         |
| Messages | (B) Bo Lee       12:04  [2] | (B) .------------------.            |
|   2      |     Are you in?             |     | Are you in?      |            |
| ...      | (#) Hiking club  11:30  [@] |     '------------------' [+1 thumb] |
|          |     Ana: see you at 8       |          .----------------------.   |
|          | (C) Cy, Di, Ed   Mon        |          | Yes, see you there   |   |
|          |     You: [picture]          |          '----------------------'   |
|          |                             | ------ 2 new messages ------        |
|          |                             |-------------------------------------|
|          |                             | [+] [ Write to Bo...       ] [Send] |
+----------+-----------------------------+-------------------------------------+
```

With details open at 1440, the third pane takes 320 px and the
conversation keeps at least 480; below 1100 the details cover the
conversation as a sheet from the inline end, and Escape or Back closes them.

### Tablets (641 to 1023 px)

The rail is icons alone (64 px), so the messenger has 577 to 959 px: two
panes from 680, the inbox at 280; one pane below, as on phones. The test is
the messenger's own width (a container query), not the window's, so a
folded or unfolded rail changes nothing else.

### Phones (640 px and less)

One pane at a time. The inbox is the page, with the phone bar under it.
Opening a conversation is a navigation (`/messages/{id}`): the bar's Back
arrow, the browser's Back and the edge swipe return to the inbox where it
was. In a conversation the phone bar gives way to the composer (proposed,
variant 4 below), which sits at the bottom over the safe-area inset.

```
390: inbox                         390: a conversation
+--------------------------------+ +--------------------------------+
| [mark] Site         [Ana v]    | | [<] (B) Bo Lee        [?][..]  |
+--------------------------------+ |     typing...                  |
| Messages               [New]   | +--------------------------------+
| [Search conversations       ]  | |        --- Yesterday ---       |
| (All) (Unread) (Starred)       | | (B) .-----------------.        |
|--------------------------------| |     | Are you in?     |        |
| (B) Bo Lee          12:04 [2]  | |     '-----------------'        |
|     Are you in?                | |        .--------------------.  |
| (#) Hiking club     11:30 [@]  | |        | Yes, see you there |  |
|     Ana: see you at 8          | |        '--------------------'  |
| (C) Cy, Di, Ed      Mon        | | ----- 2 new messages -----     |
|     You: [picture]             | |                                |
|                                | +--------------------------------+
+--------------------------------+ | [+] [ Write to Bo...  ] [Send] |
| Home  Messages 2  ...  More    | +--------------------------------+
+--------------------------------+
```

On phones the conversation is the document's own scroll and the composer
is `position: sticky` at its bottom, so the browser's handling of the
on-screen keyboard and of scroll restoration works as on any page; on wide
screens the panes scroll inside. The phone bar is hidden by the
messenger's own stylesheet (`body:has()` with a `thread` or a
`new-conversation`), which loads with it, so the frame's code doesn't change.

### The inbox

Rows: the picture (a direct conversation's other member, a group's first
two members, a talk's group or event initial), the name (a group's title,
else the other members' names; a talk's title), a chip for a talk ("Group
chat", "Event chat"), the time of the last message, then the excerpt with
"You:" or the author's first name in groups, "Message deleted", or
"[picture]" for media alone. Unread is the count in a badge and the row in
bold; mentions an `@` badge; muted a bell-off icon (and the count in grey);
starred a star. A row is a link to `/messages/{id}`, `aria-current="page"`
when open. Filters are chips under the search field: All, Unread, Starred
and Mentions (gap 7, built in 4i). The list pages by its cursor
as it scrolls, with a "Show more" button as the feeds have.

### The conversation

- **Header.** The picture and name, a line under it that says who is
  typing, else the members ("Bo Lee, Cy and 4 others") or, for a direct
  conversation, nothing; Search, Details, and a menu with Mute, Star, and
  the rest (below, "Details").
- **Messages.** Bubbles (variant 2): mine at the inline end, others' at the
  inline start with the author's picture and name on the first of a run in
  groups and talks; runs within five minutes join. Day dividers. A reply
  shows the quoted message above it, a link that opens history at it. A
  deleted message stays as "Message deleted". Edited ones say "edited"
  with the time in `title`. Mentions are links to the profile (`Message.
  mentions`), the viewer's own highlighted. Pictures in a grid that opens
  the media viewer of the item view (its chunk); video and sound with the
  browser's controls; files as download links with their size. Reactions
  under the bubble as toggles with counts (`aria-pressed` for mine).
- **Message actions.** On pointer, a small toolbar on hover or focus: three
  quick reactions, Reply, and More. On touch, a long press opens the same
  as a sheet. More: React (the site's emoji, `GET /messages/reactions`,
  asked once), Reply, Edit and Delete when `viewer.can_edit` and
  `can_delete` say so (a talk's moderators delete others'), Save or
  Unsave, Copy text, Copy link. Each message is an `article` with its
  author and time as its name; its actions are reachable by Tab from it,
  and a menu is UI SDK's menu loaded on intent, as the item's bar does.
- **Where it opens.** At the first unread message, with the "N new
  messages" line above it and the newest in view when they fit; at the
  bottom when nothing is unread; at a message when the address names one
  (`#message-{id}`, from search, saved, a reply's quote, a link). Older
  messages load as the top comes within 600 px, and by a "Show older"
  button that is always there, with the scroll anchored so nothing moves;
  newer ones the same way at the bottom when history was opened in the
  middle. Scrolled up, a "Jump to latest" button with the count of what
  arrived meanwhile; nothing being read moves.
- **Read.** When the newest message is in view, the tab is shown and the
  window has focus, the app posts `readConversation` with it, at most once
  a second; the row's unread and the badge drop at once, and the stream
  settles them.

### The composer

At the bottom of the conversation. It is `compose/editor.tsx`, the post
composer's editor (the marks the sanitizer keeps, paste as plain text, the
`@` suggestions), with what a message needs and nothing of a post's: no
audience, poll or link preview.

- One line that grows to eight, then scrolls. Enter sends, Shift+Enter is a
  new line (question 6); on touch the keyboard's Enter is a new line and
  Send sends. The marks are a toolbar that opens from a button, not shown
  by default.
- Attach: `compose/upload.ts` as the post composer uses it, up to ten,
  each with its progress, Remove and Try again; drop and paste of files
  onto the conversation attach them. Send waits for them. For a member who
  may not upload, or with uploads off, there is no Attach, and a pasted or
  dropped file is answered as the post composer does
  ([web-member-compose.md](web-member-compose.md)).
- Reply: Reply on a message shows "Replying to Bo: excerpt" above the field
  with a close button; Escape takes it off.
- Edit: Edit on my message, or Arrow Up in an empty field for my last one,
  puts its text in the field with "Editing" above it; Enter saves
  (`editMessage`), Escape gives up. Attachments can't be changed (the API
  takes text alone).
- Mentions: the `@` suggestions come from the conversation's members, not
  the whole site (only members are mentioned), which needs the editor to
  take its source as a prop (the post composer keeps `/search/profiles`),
  and the members list for conversations of more than ten (gap 4).
- The draft is kept per conversation (`compose/draft.ts`, slot
  `message-{id}`), removed when the message is sent.
- Typing: `typingInConversation` on input, at most every three seconds,
  never sent again on failure (it is the one write that isn't worth a
  retry).
- When the viewer may not write (a talk for its admins, a direct
  conversation across a block or a closed `contactable_by`), the composer
  is a line saying why, from `viewer.can_send` (gap 3).

### Sending, and what offline means here

A sent message shows at once as mine, "Sending" in its time's place, under
the newest. `sendMessage` carries an Idempotency-Key (`app/send.ts`, which
sends it again with the same key twice on a lost answer), so it is never
sent twice. The answer (`201 Message`) takes its place; the
`messages.created` hint for it, from this or another device, finds the id
already shown and changes nothing. Refused (`403`, `422`, `429`), it says
why in the catalog's words under the bubble, with Edit and Discard; lost
after the retries, "Not sent" with Try again (the same key) and Discard.
The draft is removed only after the `201`, so a reload while it was on its
way loses nothing typed.

Stage 5's outbox ([web-offline.md](web-offline.md)) is where messages
written offline wait across a reload and a closed tab; this slice
keeps a message that is on its way in memory only, and says so when the
socket is down ("You're offline. Messages will be sent when you're back."
with the button disabled, rather than queued). The pending bubble and its
states are the shape the outbox will fill, so stage 5 changes where a
pending message is kept, not how it looks.

### Details

A pane (wide) or a sheet (narrow) at `/messages/{id}/details`, so Back
closes it on phones:

- **Members**: the list (all of them, by gap 4) with each member's role;
  for a group's owner, Add people (the same picker as a new conversation)
  and Remove on each row; for a talk, a line saying its members are the
  group's or the event's, with a link there.
- **Name**: a group's owner renames it in place.
- **Saved here**: this conversation's saved messages
  (`listSavedMessages?conversation_id=`), each opening history at it.
- **Mute**, **Star**: switches (`updateConversation`).
- **Clear history for me**, after a question that says the others keep
  theirs.
- **Leave**: a group "Leave" (its owner is told the longest-standing
  member takes over), a talk "Leave chat" (opened again from the group or
  the event), a direct conversation "Hide" (until the next message). After
  a question; the inbox then shows without it.

### Starting a conversation

`/messages/new` (proposed, variant 5): a "To" field that finds people
(`GET /search/profiles`, two characters, as the palette's people search),
each chosen a chip; with two or more, a Name field; and the composer. The
conversation is made when the first message is sent (`startConversation`
with `text` and `media_ids`), and the address is replaced with
`/messages/{id}`. `/messages/new?to={profile_id}` comes from a profile's
Message: when a direct conversation with that profile exists, the app goes
to it instead (gap 2), so Message always lands where the two already talk.
A first message sent with no one chosen says to choose someone, with the To
field focused, until someone is chosen.

### Live updates

Everything comes through `app/realtime.ts`; nothing is asked on a timer.

| What | How |
|---|---|
| The inbox | Its first page from `listConversations`; each row held (`hold({type: 'conversation', id, version})`). `onChange` replaces a held row (a new message moves it to the top by its last message's time) or takes it out (`gone`). `onFrame` brings the viewer's conversations that changed and aren't shown (a new one, one further down): put in place when it falls within the pages shown, otherwise left for the next page. A `reset` reads the first page again. |
| The badge, the rail and the bar | `badges.messages` from every `sync` frame, which the rail's and the bar's items already show once the item's target is `/messages` (gap 1). |
| The open conversation | `onFrame` hints for it: `messages.created` reads `listMessages?from={newest shown}&order=newer` (one request catches up whatever arrived, also a gap); `messages.updated` and `messages.reacted` read `getMessage` for a message shown (gathered per frame); `messages.deleted` marks it deleted with no request; `messages.typing` shows the name for six seconds; `messages.cleared` drops what it names; `messages.saved` sets `saved`; `messages.read` updates "Seen" (question 7). |
| After the socket opens again | The first frame after `hello`: the open conversation reads newer messages from the newest shown, and its newest page again, so edits and reactions missed meanwhile on what's in view come back; older pages stay as they were until opened again. |
| Announcing | A polite live region says "New message from Bo" for messages that arrive in the open conversation while focus is in it, once a burst, never for my own; the list itself isn't a live region. |
| The tab's title | `(3) Messages · Site`, leading with notifications and unread conversations together (question 5). |

### Variants

**1. The layout on wide screens.**

| | For | Against |
|---|---|---|
| **A. Inbox and conversation side by side; details as a third pane on demand** (proposed) | The inbox stays in view while reading, as every messenger on a desktop does; one switch between conversations is one press; details take room only when asked | The rail, the inbox and a details pane at 1280 leave the conversation narrower than a feed |
| B. Three panes always (UNA's) | Members and files always in view | At 1280 with the rail, a conversation of about 500 px; details are rarely what one is reading |
| C. One pane everywhere: the inbox is a page, a conversation another | One layout to build and test; full width for reading | Switching conversations is Back and another press; the inbox's live counts aren't in view while reading |

**2. How messages look.**

| | For | Against |
|---|---|---|
| **A. Bubbles, mine at the inline end** (proposed) | What private messaging looks like everywhere (and NEO's); whose is whose at a glance; reads well on a phone | Long messages and pictures take narrower room; a talk of 500 is a long column of other people's bubbles |
| B. Flat rows, every message at the inline start with its author (Slack, UNA's talk) | Uses the width; long text, files and reactions sit well; suits talks | Mine look like everyone else's; less familiar for one-to-one |
| C. Bubbles in direct and group conversations, flat rows in talks | Each where it fits | Two looks to build, test and keep in step |

**3. Where Messages sits in the frame.** There is no menu item for it
today: the seeded menus have none (gap 1).

| | For | Against |
|---|---|---|
| **A. An item in the rail (`main`) and in the phone bar (`application`), for members, with the count** (proposed) | One place on every size, with its count, as the feeds and groups are; the user's "folders": Posts, Groups, Messages | The rail is the site's menu of content; a site's admin may move it (that is also a For) |
| B. An icon beside the bell in the bar (UNA's member toolbar), and the phone bar | Notifications and messages together, as UNA had them | The bar grows on tablets; on phones the bell is gone anyway, so it's the phone bar either way |
| C. The account menu only | No new chrome | Hidden; a messenger is used many times a day |

**4. The phone bar in a conversation.**

| | For | Against |
|---|---|---|
| **A. Hidden in a conversation, shown in the inbox** (proposed) | The composer at the bottom, where thumbs are, as in every messenger app; 56 px more for messages | Leaving a conversation is Back first |
| B. Always there, the composer above it | The bar never moves | Two bars at the bottom, and the keyboard over both |

**5. Starting a conversation.**

| | For | Against |
|---|---|---|
| **A. A page, `/messages/new`, made on the first message** (proposed) | An address a profile links to; nobody gets an empty conversation; on phones a page is the natural size for a picker and a composer | A navigation for a moment's job on desktop |
| B. A dialog over the inbox (NEO's modal) | The inbox stays under it | A profile's Message still needs an address; a picker and a composer in a dialog on a phone |
| C. Made at once, empty (`startConversation` with no text) | The conversation's own page at once | The other person gets an empty conversation in their inbox; a quota spent on a look |

**6. Saved messages.**

| | For | Against |
|---|---|---|
| **A. `/messages/saved`: saved messages from every conversation, the latest saved first, each opening its conversation at it** (proposed) | The job is "that message I kept", not "which conversation was it in"; one request a page (`listSavedMessages`) | Messages from different conversations in one list need their conversation's name on each |
| B. NEO's: conversations holding saves (`filter=saved`), then each one's saved messages | Grouped by who said it | Two steps to a message; a second list to keep in step |

A conversation's own saves are in its details either way.

**7. Search.**

| | For | Against |
|---|---|---|
| **A. The inbox's field finds conversations by name now (`/messages/search?q=`), messages across all of them once the server can (gap 8); in a conversation, Search lists its hits in the details pane, each opening history at it** (proposed) | Each search is the API's, a page at a time; a hit opens where it was said, with what came around it | Two searches to learn |
| B. In a conversation, hits highlighted in place with Previous and Next (Telegram) | One stays in the conversation | Each Next may be a page of history to load; hard to make clear to a screen reader |

## Addresses

| Address | What |
|---|---|
| `/messages` | The inbox; on wide screens with an empty conversation pane ("Choose a conversation"), not the first one opened by itself, so the badge isn't read away. |
| `/messages?filter=unread` (`starred`) | The inbox filtered. |
| `/messages/{id}` | A conversation (its id), with the inbox beside it on wide screens. |
| `/messages/{id}#message-{message_id}` | The conversation opened at a message, as `#comment-{id}` opens a thread (stage 4f). |
| `/messages/{id}/details` | Its details pane or sheet; `?tab=search&q=` for its search, `?tab=saved` for its saves. |
| `/messages/new` | A new conversation; `?to={profile_id}` (repeatable) with people chosen. |
| `/messages/saved` | Saved messages. |
| `/messages/search?q=` | Conversations by name (and messages, gap 8). |

Ids are numbers, so `new`, `saved` and `search` never clash with one.
`MEMBER_ROUTES` (`crates/una-web/src/lib.rs`, `una.example.toml`) gains
`/messages`, `/messages/new`, `/messages/saved`, `/messages/search`,
`/messages/{id}` and `/messages/{id}/details`; the gate's fixtures move
`/messages` from "not answered" to "answered".

**How the app answers them.** Through the catch-all, as a group's sections
are (`web/src/groups/routes.ts`): `member/page.tsx` sees a `/messages`
address before asking the layout and shows the messenger's chunk, so the
entry and the takeover gain nothing (the takeover has about 1 KB left). A
guest on a `/messages` address is sent to `/sign-in?next=` by the server
(gap 1), which costs the app nothing and brings someone who followed an
email's link back to the conversation after signing in.

**Links into it.**

- A profile's Message: `/messages/new?to={id}` (today `/messenger?profile_id=`,
  `web/src/profiles/logic.ts`), shown when `connections.can_contact`.
- A group's Group chat: `PUT /groups/{id}/conversation`, then
  `/messages/{id}` (today `/messenger/{id}`, `web/src/groups/header.tsx`).
- An event's page: Event chat, new, for its organizer and those who
  answered going or maybe (`viewer.rsvp`, `can_edit`), the same way with
  `PUT /events/{id}/conversation`; `409 talk_too_large` said in words.
- Email and push: `/messages/{id}` and `/messages` (gap 1; today
  `/messenger/inbox/{id}` and `/messenger`).

## Budgets

- First load and takeover: nothing (the catch-all; the guest's redirect is
  the server's). First view: nothing (the rail's count is already there).
- The member's chunk (`page`, 16.8 KB gzip): only `messages/routes.ts` (which
  address is which) and the lazy import, about 0.3 KB.
- `messages` (the inbox, the conversation, a message, the composer's
  shell, the store): about 12 KB gzip with its CSS, loaded on the first
  `/messages` address and, on intent, when the pointer or focus reaches
  the rail's Messages item. The editor and `upload.ts` become a chunk the
  post composer and the messenger share, rather than two copies.
- On demand: details, new conversation, search, saved (2 to 4 KB each),
  the reaction picker and the message menu (UI SDK's menu, already shared
  with the item's bar), the media viewer (the item view's).
- `test-messages.mjs` reads the sources: no `blocks/` import (which split
  the guests' blocks off their chunk in 4d), writes only through
  `messages/api.ts`, no request on a timer.

## What the API lacks

Each is server work, with what it needs; 1 to 4 are wanted before 4h, the
rest can follow.

1. **The frame and the links.** `messages` in the layout's
   `RESERVED_PATHS` (beside `messenger`), so no Studio page takes it;
   `count_of` gives the `messages` badge to `/messages` and below; a
   migration seeding Messages (`menu.messages`, Lucide `message-circle`,
   `visible_to` member) in `main` after Home and in `application` after
   Home, where a site's menus are still as seeded; the paths of
   `messages.message`, `messages.mention` and their digests
   (`modules/messages/src/notify.rs`) as `/messages/{id}` and `/messages`;
   una-web answering a guest's `GET` of a `/messages` address with `302
   /sign-in?next=`, and `/messenger`, `/messenger/inbox/{id}` and
   `/messenger?profile_id=` with a `301` to their `/messages` addresses
   when `/messages` is in `member_routes` (emails already sent link
   there). Tests in `una-layout`, `una-web` and the messages module's
   notification tests.
2. **The direct conversation with someone, without making it.** `GET
   /conversations/direct/{profile_id}` (`404` when there is none; one the
   viewer hid is answered, and sending into it shows it again), one indexed
   read of `(direct_low, direct_high)`, so `/messages/new?to=` goes to it.
   Alternative: `listConversations?with=`.
3. **Whether the viewer may write.** `ConversationViewer.can_send` and,
   when not, `send_refusal` (`admins_only`, `blocked`,
   `contact_restricted`), worked out where `role` is, so the composer says
   why before a write fails. Part of the conversation's digest, so a ban or
   a policy change reaches an open conversation by the stream.
4. **A conversation's members.** `GET /conversations/{id}/members`, a page
   of profiles with each one's role, for groups of up to 50 and talks of up
   to 500 (`Conversation.members` has ten); the details pane and the `@`
   suggestions read it. A list route: a guardrail budget and seeded data.
5. **Others' read state** (if question 7 says yes). For a direct
   conversation, `Conversation.other_read_message_id`, the other member's
   marker, in the digest; `messages.read` already carries changes.
6. **Who refused, in a group.** `403 contact_restricted` from
   `startConversation` doesn't say which of the people named refused, so a
   chip can't be marked; a field error naming the profile, which the
   handler knows (it already doesn't say when that would reveal a block).
7. ~~**Mentions as a filter**~~: `filter=mentions` on `listConversations`,
   built in 4i: conversations with unread messages that mention the viewer,
   the same query with one more condition, so its cost is the inbox's.
8. **Search across conversations.** `searchMessages` reads one
   conversation's words (`message_search` keys words by conversation). A
   search of all of the viewer's would need words keyed another way, or a
   walk over the viewer's conversations bounded by count; worth its own
   design and measurement (`load/results.md`).
9. ~~**Reporting a message, and its moderation.**~~ The server's side
   came with reports of everything people write (R1, merged 24 November):
   `POST /reports` with `subject_type: message`, by a current member of
   its conversation, into Studio's Moderation, where its words need an
   open elevation of `messages.moderate` (recorded per member) and Delete
   leaves a tombstone (docs/api-shared.md, "Reports"). What's left is the
   messenger's: Report in a message's menu, with the dialog items are
   reported with.
10. **Who reacted to a message.** Counts and mine only; a page of who gave
    an emoji, as content's reactions have, if wanted.
11. **A talk's title follows its group.** Set at opening and not followed
    (MS4's "not done"); the inbox shows the old name after a rename.
12. **A kind filter** (direct, groups, talks) on `listConversations`, only
    if question 13 wants chips for it.

## The server slice, built (24 November 2026)

Gaps 1 to 5, as the plan has them:

- **The frame and the links (1).** `migrations/*_layout_messages_menu.sql`
  puts Messages (`menu.messages`, `message-circle`, members only) after
  Home in `main` and in `application`, where each is still as seeded (a
  site that changed its menu keeps it). `count_of` gives the `messages`
  badge to `/messages` and under it, as to NEO's `/messenger`.
  `messages` is in `RESERVED_PATHS`. The emails and pushes of
  `messages.message` and `messages.mention` lead to `/messages/{id}`, their
  digests to `/messages`. una-web (`crates/una-web/src/messenger.rs`), where
  `member_routes` answers `/messages`: a guest's `GET` of an address under
  it is `302 /sign-in?next=` (with no session cookie: an ended session gets
  the app, which signs in); `/messenger`, `/messenger/{section}`,
  `/messenger/{section}/{id}` and `/messenger?profile_id=` are `301` to
  `/messages`, `?filter=starred` (favorites), `/messages/saved`,
  `/messages/{id}` and `/messages/new?to=`.
- **The direct conversation (2).** `GET /conversations/direct/{profile_id}`
  (`findDirectConversation`): the one indexed read of `(direct_low,
  direct_high)`, then the conversation as `getConversation` answers it,
  hidden or not; `404` when there is none, and asking makes none.
- **Whether the viewer may write (3).** `viewer.can_send` and
  `viewer.send_refusal` (`admins_only`, `blocked`, `contact_restricted`),
  worked out in the conversation's own query beside `role`, so they are in
  its `version`. Connections holding a conversation look at it again when
  a block is made or lifted between a direct conversation's two
  (`una_notify_items`), and when a group's post policy or a member's role
  changes (`migrations/*_messages_talk_writers_changed.sql`, triggers on
  `groups` and `group_members`).
- **Members (4).** `GET /conversations/{id}/members`
  (`listConversationMembers`): `Page<ConversationMember>` (`profile`,
  `role`, `moderator`, `joined_at`), the first to join first, by a keyset on
  a new index (`conversation_members_joined`, built concurrently); for its
  members, `404` for anyone else. Budget: 2 queries warm, 4 cold.
- **Others' read state (5).** `Conversation.other_read_message_id`, the
  other member's marker in a direct conversation (null in groups and
  talks). A read in a direct conversation stamps the other member's row
  for their stream and tells connections holding it to look again.

Not done: gaps 6 to 12 (who refused in a group, Mentions as a filter,
search across conversations, reporting, who reacted, a talk's title
following its group, a kind filter). Since then reporting came with R1 and
Mentions as a filter with 4i.

## Stage 4h, built (24 November 2026)

`web/src/messages/`: `routes.ts` (which address is which, read by the
member's page on every address: the only part outside the messenger's
chunk), `api.ts` (every request, writes through `app/send.ts`, which now
takes the caller's Idempotency-Key), `model.ts` (the rules, pure),
`store.ts` (the inbox and the open conversation, live), `messenger.tsx`,
`inbox.tsx`, `thread.tsx`, `message.tsx`, `writer.tsx`, `parts.tsx` and
`messages.css`; `new.tsx`, `saved.tsx` and `details.tsx` are chunks of
their own. A member now:

- finds Messages in the rail and the phone bar with the count of
  conversations with unread messages, and the tab's title leads with it
  and the unread notifications together;
- reads the inbox, a page at a time, the newest message first, each row
  live by the stream (held conversations, and the viewer's others that
  changed), with All, Unread and Starred, and finds conversations by name
  (`/messages/search?q=`); on wide screens with nothing chosen the pane is
  empty;
- writes to someone from their profile (`/messages/new?to=`, which goes to
  the conversation the two have when there is one), or to several people,
  naming the group, from `/messages/new`: the first message makes the
  conversation, and the address becomes its own;
- opens a group's chat from its header and an event's from its page (its
  organizer and those who answered going or maybe);
- reads a conversation from the first unread, the "N new messages" line
  above it, or from the end, or at `#message-{id}` (a reply's quote opens
  history at what it answers); older messages come as the top nears and by
  "Show older", the scroll kept; "Jump to latest" counts what came while
  they read further up;
- sends with Enter (Shift+Enter a new line; on touch Enter is a new line),
  shown at once as "Sending…"; a lost answer is sent again with the same
  key and shown once; lost after the retries it says "Not sent" with Try
  again (the same key) and Discard; refused, it says why under its bubble;
  the draft is kept per conversation; offline, the composer says so;
- attaches files (up to ten, with progress, Remove and Try again; dropped
  or pasted into the field too), replies to a message, reacts with the site's three
  first emoji from its toolbar or any of them from More and takes it back,
  edits (Arrow Up in an empty field for the last one), deletes after a
  question, saves, copies the text or a link;
- sees who is typing, "Seen" under their newest message the other member
  of a direct conversation has read, and, in a talk whose group's posts
  are its admins', the composer's line saying so (`viewer.can_send`);
- reads the read marker posted for the newest message once it is in view,
  the tab shown and the window focused;
- on a phone, has the inbox as a page and a conversation as another, the
  phone bar giving way to the composer.

Saved messages (`/messages/saved`, one list of messages) and a
conversation's details (`/messages/{id}/details`: members a page at a
time with their roles, Mute and Star) are there in a first form; 4i
completes them.

Decisions taken while building: messages are keyed by id in the
conversation, so an edit or a reaction updates the bubble in place and
keeps focus and an open menu; what the store reads back at once after a
write is kept beside its signal (a Solid 2 signal reads as it was until
the change has settled); a message of the viewer's that the stream brings
while one is being sent is shown once the answer has come, so a message
is never on screen twice; the delete question ignores focus leaving it as
the message's menu closes; the inbox's heading is the page's `h1` only
while the inbox is the page.

Not done in 4h: Edit on a refused message (Discard only), a long press on
touch (a tap shows the toolbar), the media viewer for pictures (they open
in a tab), the members' `@` suggestions past the first fifty, the
"Mentions" chip (gap 7), and 4i's details, search in a conversation and
saved messages in full.

**Checks.** `scripts/test-messages.mjs` (32 tests, in `npm test`): the
addresses, ids, the inbox's merge, the conversation's merge and
tombstones, where it opens, the read rule, pending messages, the hints'
plan, Seen, runs and days, the bodies, Enter, and the sources' rules.
`scripts/e2e-messages.mjs` (`E2E_ONLY=messages`; in the whole run after
the groups, in the owner's session): 33 checks, the other side writing,
reacting, reading and typing from Node with its token.

## Stage 4i, built (24 November 2026)

**Server.** `listConversations` takes `filter=mentions` (gap 7): the
conversations with unread messages that mention the viewer (`mentions`
above 0), in the inbox's order and pages, `q` as with the other filters.
It is one more condition in the inbox's query, whose mention count it
already makes, so the list's budget is unchanged. No migration. Test:
`the_mentions_filter_lists_where_the_viewer_is_mentioned_unread`
(`modules/messages/tests/clear_mentions_talks.rs`), with the pages, a
search, read past it, a block and a guest.

**The app** (`web/src/messages/`: `details.tsx` in full, `found.tsx` and
`people.tsx` new, chunks of their own shared where two screens use them).
A member now:

- filters the inbox by Mentions, a chip beside All, Unread and Starred
  (`/messages?filter=mentions`), live as the others: a change that brings
  a mention puts the row in;
- opens a conversation's details (`/messages/{id}/details`), with three
  tabs that are addresses: About; Search (`?tab=search&q=`); Saved
  (`?tab=saved`). About has a group's name, renamed in place by its owner;
  Mute and Star; the members a page at a time with the owner's and the
  moderators' roles; for a group's owner Add people (the new
  conversation's picker, now `people.tsx`) and Remove on each row after a
  question; for a talk a line linking to its group or event; Clear
  history for me after a question saying the others keep theirs; and
  Leave (a group: the member who joined first takes it over), Leave chat
  (a talk) or Hide (a direct conversation), after a question, back to the
  inbox without it. Moderators are shown, not chosen: the API has no route
  to name one (a talk's follow its group's or event's ranks);
- searches a conversation from the header's Search, which opens the
  details at Search with the field focused: the hits newest first, a page
  at a time, each opening history at it (`#message-{id}`): beside the
  details when they are a pane (1100 px of messenger and wider), in place
  of the sheet when they cover the conversation. The last hits are kept,
  so opening one, which opens the conversation again, shows the same list
  without asking again;
- reads Saved messages (`/messages/saved`, a bookmark beside New in the
  inbox) as one list, the latest saved first, each saying which
  conversation it is in when that isn't its author's own name ("in
  Crew"), opening history at it, with Unsave; the same in a conversation's
  Saved tab. Both follow the viewer's other devices (`messages.saved`): an
  unsave takes the row out, a save reads the message in on top, and each
  time the stream starts (a page just opened reads the list before its
  stream is live) the first page is read again, so a change made in
  between isn't missed;
- reports another's message from its menu (Report, not on their own), in
  the dialog items and comments are reported with (`social/ask.tsx`,
  `POST /reports` with `subject_type: message`);
- edits a refused message: Edit beside Discard gives its words, files and
  reply back to the composer, to change and send again;
- opens a message's pictures in the item view's media viewer
  (`member/viewer.tsx`, loaded when first pressed) instead of a tab; a
  press with a modifier still opens the file;
- on touch, opens a message's menu with a long press (half a second, the
  finger still), which the browser's own menu doesn't cover;
- mentions anyone in a talk of hundreds: `@` reads every page of the
  members (100 a page, up to 5 for a talk of 500) once, when first typed.

The messenger's chunk loads on intent: one listener on the document in the
member's chunk warms it when the pointer or focus first reaches a link
under `/messages` (the rail's and the phone bar's Messages), so the frame
gains nothing. First load 43.2 KB, takeover 49.2, first view 49.8, as
before; the messenger's chunk is 15.6 KB gzip, details 4.1, the lists and
their rows (`found`) 1.8, the picker 1.4, saved 0.8.

**Checks.** `scripts/test-messages.mjs`: 36 tests (the details' tabs and
their addresses, the Mentions filter's merge, who may rename, add, remove
and leave, `@` past the first page, a refused message given back, the
intent listener). `scripts/e2e-messages.mjs`: 21 more checks, 54 in all
(`E2E_ONLY=messages` passes 57 of 57 with the catalog's and the pages'
errors; the whole run 631 of 631 in one run): a refused message's Edit, the viewer, Report in
another's menu and not in one's own (and the server's `409` for a second),
saved from the menu in the details' Saved and in Saved messages, another
device's unsave and save live, Unsave, the Mentions chip, search with its
address and a hit opening history at it, words found nowhere, mute and
star kept and shown in the row, rename seen by the others, add with the
picker and remove after a question, clear for me with the other side's
history kept, leaving a group (the next member owns it) and a talk (its
details linking to the group), the chunk warmed by the rail's Messages,
and a long press at 390 px with touch.

**Not done.** Choosing a talk's moderators (no route; ranks come from the
group or event); a sheet of its own for the long press (the menu opens
beside the message, as with a mouse); who reacted (gap 10); search across
conversations (gap 8); a talk's title following its group (gap 11).

**Open questions.** None new. The user confirmed (24 November) that "you
can't write here" after a block is the composer's line as built.

## The build

**Server slice, before 4h** (gaps 1 to 4, and 5 if question 7 says so):
`una-layout`, `una-web`, the messages module; a migration for the menus;
`openapi.json`, `.sqlx/` and the client's types regenerated; guardrail
budgets for the members list.

**4h: the inbox, a conversation and writing.** `web/src/messages/`
(`routes.ts`, `api.ts`, `model.ts`, `store.ts`, `inbox.tsx`, `thread.tsx`,
`message.tsx`, `writer.tsx`, `new.tsx`, `messages.css`), the editor's
mention source as a prop, `member/page.tsx`'s placement, the profile's and
the group's links, the event's Event chat, `MEMBER_ROUTES`. Jobs 1 to 6, 9
(typing; Seen if wanted) and 3's counts and title.

**4i: finding and keeping.** Details (members, rename, add and remove,
mute, star, clear, leave), search in a conversation and of the inbox,
saved messages, the Mentions chip if gap 7 is done. Jobs 7 and 8.

**Later.** Reporting a message and its moderation (gap 9), search across
conversations (gap 8), the outbox (stage 5), browser push (stage 4's "not
built"), calls (not in una-rs).

## Checks

**Unit** (`scripts/test-messages.mjs`, run by `npm test`): which address is
which; the inbox's merge of a page, a held change, a change not held and a
tombstone, ordered by last message; where the "new messages" line goes and
where a conversation opens; the read marker's rule (in view, shown, focus;
not twice for the same message); a pending message's states and its
replacement by the answer and by the hint, in either order; hints for
another conversation ignored; what each hint asks for (at most one request
a frame per kind); the composer's body (text, media ids, reply) and edit
body; the sources' rules above.

**Browser** (`scripts/e2e-messages.mjs`, `E2E_ONLY=messages`, run by
`e2e.mjs` after the groups). The run is at its ten sign-ups an hour, so it
makes no account: the member and the other member talk, the writer is the
third in a group, and the group of the groups' scenario has the talk. The
browser holds the member; the other side writes through the API from Node
with its own session (cookies kept from its earlier sign-in, or a token),
so live delivery is checked without a second browser or a sign-in more.

- 4h: the rail's and the bar's Messages with the count from the stream;
  the profile's Message to `/messages/new?to=`, the first message making
  the conversation and replacing the address, Message again landing in it;
  the group's Group chat; a message from the other side arriving with no
  request but `listMessages?from=`, moving its row to the top, the badge,
  the tab's title, said once in the live region; opening at the first
  unread with the line; scrolling up for older with nothing moving; Enter
  and the Send button; a lost answer sent again with the same key and
  shown once (CDP Fetch); a refusal under its bubble; reply, react and
  take back, edit with Arrow Up, delete after its question; a picture
  attached and shown; typing from the other side; the read marker posted
  when in view and not when the tab is hidden; a talk whose group posts
  are its admins' with the composer's note; another's conversation by its
  address is not found; a guest on `/messages/{id}` sent to sign in and
  back; keyboard alone through a message's actions; 390 px (one pane, the
  bar hidden in a conversation, nothing sideways) and right to left.
- 4i: search in a conversation opening history at a hit; the inbox's
  search; save and unsave, the saved list, the other device's
  `messages.saved`; mute and star; clear for me with the other side's
  history kept; rename, add and remove in a group; leave a group and a
  talk.

`cargo test` for the server slice; the guardrails for the new list.

## Not in this plan

Calls (UNA's Jitsi), broadcasts to followers or friends (UNA's create
menu), threads of replies as their own view (a reply quotes its message
here), Giphy and video recording, colours in the editor, the conversation
settings UNA lets an owner set, browser push and sounds, and staff's
reading of conversations under an elevation (Studio).

## Open questions

**Decided 23 November 2026: the recommendations.** The user's words: "go
with the recommendations", for each question below and each variant above:
the fragment (1), bubbles everywhere (2), Messages in the rail and the
phone bar with its count (3), the phone bar hidden in a conversation (4),
notifications and unread conversations together in the tab's title (5),
Enter sends on a keyboard and is a new line on touch (6), "Seen" in direct
conversations only (7), a conversation made by its first message with the
direct one looked up first (8), saved as one list of messages (9), search
across conversations later, as its own server design (10), reporting a
message as a server slice after 4i (11), old `/messenger` addresses
redirected one way and NEO answering `/messages` (12), the filters All,
Unread and Starred, Mentions once the server has it, with no split of
direct and group conversations (13), and an empty pane on wide screens
with nothing chosen (14).

1. **A message's address**: `/messages/{id}#message-{message_id}` as
   comments have it (proposed), or `?message=`, which the server sees?
   Recommended: the fragment, for one way across the app.
2. **How messages look** (variant 2): bubbles everywhere, flat rows, or
   both by kind? Recommended: bubbles everywhere (A).
3. **Where Messages sits** (variant 3): the rail and the phone bar, or an
   icon beside the bell? Recommended: the rail and the phone bar (A), as a
   folder beside Posts and Groups.
4. **The phone bar in a conversation** (variant 4): hidden or kept?
   Recommended: hidden (A).
5. **The tab's title**: lead with notifications and unread conversations
   together, "(4) …", or notifications only as now? Recommended: together;
   a message is what a background tab most needs to say.
6. **Enter sends** on a keyboard (Shift+Enter a new line), or Ctrl/Cmd+Enter
   sends and Enter is a new line? Recommended: Enter sends, as in UNA, NEO
   and every messenger; on touch Enter is a new line.
7. **"Seen"**: show when the other side of a direct conversation has read
   my message (needs gap 5)? Recommended: yes, direct conversations only,
   no read state in groups or talks; a setting to hide it can follow if
   members ask.
8. **Starting a conversation** (variant 5): made with the first message on
   `/messages/new`, with a lookup of an existing direct one (gap 2)?
   Recommended: yes (A).
9. **Saved** (variant 6): one list of messages at `/messages/saved`, or
   NEO's conversations first? Recommended: one list of messages (A).
10. **Search across conversations' messages** (gap 8): now, or after 4i
    with the inbox's search finding conversations by name until then?
    Recommended: after, as its own server design.
11. ~~**Reporting a message**~~ (gap 9): the server takes it since R1;
    Report in a message's menu is the messenger's to add.
12. **Old `/messenger` addresses and NEO**: the server redirects
    `/messenger…` to `/messages…` when the Solid app answers them (gap 1);
    when NEO answers the messenger, it would need to answer `/messages…`
    too, or the gate send `/messages/{id}` there as `/messenger/inbox/{id}`.
    Recommended: NEO answers `/messages` (its coordinator's change), and the
    gate keeps no table of rewrites.
13. **Filters in the inbox**: All, Unread, Starred (and Mentions after gap
    7), or NEO's split of direct and group conversations as well?
    Recommended: All, Unread, Starred, Mentions; a talk's chip in its row
    is enough to tell kinds apart.
14. **The inbox on wide screens with nothing chosen**: an empty pane, or the
    newest conversation opened? Recommended: empty, so opening the inbox
    doesn't mark anything read.
