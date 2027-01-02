# The member app: threads

The pages of the threads module ([threads.md](threads.md)) in the web app's
member app ([web-member.md](web-member.md)): a group's channels, what is
said in one, and an open thread beside it; and the threads of every group in
one list. The code is `web/src/threads/`.

For a group's page three layouts were weighed: columns side by side, one page a level as posts
and comments have, and a feed whose cards open in place. The first was
chosen: whoever answers a thread keeps the channel in view, and going from
one thread to the next is one press.

## Addresses

| Address | What it is |
|---|---|
| `/groups/{id}/threads` | The group's channels; side by side, with the first one open |
| `/groups/{id}/threads/{channel}` | A channel |
| `/groups/{id}/threads/{channel}/{message}` | A message at the head of its thread, beside its channel |
| `/threads` | The threads of every group of the viewer's |
| `/threads/new` | A thread being started, beside that list |
| `/threads/{message}` | A message at the head of its thread, beside that list |

A message has the third address and the last, at any depth, so a reply's own
replies are a thread like any other. The last is what notifications, emails
and reports link to, who know a message's id and not its group
(`una_social::kind::Paths`); it shows a message whose channel its reader
isn't told of too, by itself. The list's filters are in the query of each,
`?filter=unread` or `following` and `?group={id}`, so opening a thread, or
starting one, leaves the list as it was.

They are a member's: a guest is sent to sign in and comes back
(`crates/una-web/src/settings.rs`). One whose session has ended still has
its cookie, so the app opens and asks them there (`pages/missing.tsx`), as
it does for the messenger, settings and payments. A group that isn't there, or that the
viewer can't see, is "Page not found"; a channel or a message that isn't
there says so in its column, with the others as they were.

A group's page leads to its threads with the Threads button beside Group
chat, shown to its members. The button shows before the group has a channel
too: its admins make the first one there, and everybody else reads that
there are none yet. Every group's threads are in the main menu and the
application's, as Threads with the number unread (`20261231000170_layout_threads_menu.sql`);
Studio moves it or hides it as any other item.

## Every group's threads

One row a thread: its group and channel, what it began with, and the last
reply with who wrote it. The last answered is first. Nothing is opened by
itself, since opening a thread reads it.

The column has the sections' header ([list-navigation.md](list-navigation.md))
at its own width: the title, Search and New thread, both as icons, and a line
with Display and the filters All, Unread and Following. Display is the menu
the sections' lists have (`lists/view-menus.tsx`), at the line's start, where
filters that don't fit scroll by it. It has the group, for a member of more
than one with channels, and the list's view. A chosen group is counted on the
button and Reset takes it away. There are no saved views: those belong to the
lists of a page in the layout, which this isn't.

The list has two views: extended, as above, and compact, without the last
reply, two lines a thread. The browser keeps which (`list-view.ts`). It is not
the app's density, which changes the size of everything.

Search opens a field in the title's place (`lists/search.tsx`) and narrows the
list as it is typed in, with the filter and the group. It finds a thread by
any message in it that the reader may read, and a row found by a reply shows
that reply in the last one's place, in either view. The words are `q` in the
address, kept while a thread is opened from the list. The list stays as it was
until the one for the new words has come, and only the one shown is kept.

A thread is unread for whoever takes part in it, follows it, or follows the
channel it was started in ([threads.md](threads.md), "Every group's
threads"). Others in the group find it in the list with no mark: a busy
channel nobody asked to hear of stays quiet.

An open thread is read, in the tab the reader is looking at, and again with
each reply that comes while it is open. The row and the menu's count say so
at once, before the server has answered. Under Unread a thread that was
opened stays in the list, as read, until the filter is chosen again, so the
one after it doesn't move under the pointer. "Mark all as read", beside the
filters under Unread, reads them all.

## Starting a thread

A channel's composer starts one there. From the list, New thread opens a form
beside it: the group, the channel, and the composer. A thread is always in a
channel, so both have to be chosen before it is sent; whichever is the only
one is chosen already, and so is the group the list shows. The groups are those
that have a channel (`GET /threads/groups`), and a channel where the viewer
can't start a thread is listed but can't be picked. What was written stays
while they are changed, and is kept until it is sent, one draft for the form.
The thread then opens in the form's place.

Nothing is made before it is sent, so there is nothing to discard.

## The columns

The screen's own width decides, not the window's (a container query): from
960 px the channels, the channel and the thread; from 680 px the channels
beside the channel or the thread; below, one at a time, each leading back to
the one before it. The third column is there with no thread open too, so
opening one moves nothing. Every group's threads have the list and the
thread, side by side from 680 px. What isn't shown keeps its place, hidden, and a
channel is where its reader left it when they come back to it.

A thread that fills the screen, or that took its channel's place, has an arrow
back to where it was opened from. Beside it there is none, and nothing to close
it with: that would only leave an empty column.

The edges between the columns are dragged as a page's are
([web-frame.md](web-frame.md), "The columns' edges"; `widths.tsx`), and the
browser keeps each width: the list of every group's threads from 240 to 480 px
(360, or 280 in a narrow window, until it is dragged), a group's channels from
180 to 360 (220), and the thread beside an open channel from 320 to 720 (38%).
A width kept on a wide window is held to a share of a narrower one, so what is
read has the most room, and the channel between two columns never has less
than 320 px.

On a phone the composer of a channel or a thread takes the phone bar's
place, as a conversation's does.

## What the page holds

`store.ts` keeps each message once, under its id. The channel's list and the
open thread draw the same copy, so an edit, a reaction or a reply shows in
both. Lists hold ids, joined by id, never by when an answer came. A page read
again takes what it has and keeps what is older; a channel with more news
than a page holds starts again from its newest page.

## Live updates

Nothing asks on a timer: the change stream ([sync-design.md](sync-design.md),
section 2) says what changed.

- Every message on show is held as `thread_message`, so an edit, a reaction,
  a reply more or a deletion shows wherever the message does. When a message
  gets more replies than its open thread has, the thread reads them.
- The first page of the list is held as `threads` (`live.ts`). It takes the
  place of the rows it covers, and what is older stays as it was read. When
  more happened than a page holds, the list starts again from it. A filtered
  list is read again when that page or the number unread changes.
- A group's page holds the same list, and learns from it of threads others
  start in the open channel. Whoever reads an open channel without being a
  member has no such list, and sees them when they come back to the tab.

An answer asked for before a change arrived is older than it, and doesn't
undo it. A channel and a thread are also read again when they are opened and
when the reader comes back to the tab, for what a closed laptop missed.

## A message

Who wrote it, when, what it says and shows, and the bar every item has
([web-member-compose.md](web-member-compose.md)): a reaction, Reply with how
many there are, and the menu with Edit and Delete for one's own and Report
for anyone else's.

- An edit names the revision it was made from. When somebody else was first,
  the editor keeps the words and says so: saving again replaces what the
  message says now, and closing the editor shows it.
- A deleted message leaves its place while there are replies under it, and
  goes from the page otherwise.
- One held for a moderator says so to its author, and can't be answered yet.

## A channel

Its name and purpose, a bell to follow it, and for the group's admins its
settings. The newest thread is at the foot, by the composer; older ones are
read as the reader scrolls up, and what was in view stays where it was.

The composer is the messenger's (`messages/writer.tsx`): the same editor,
uploads, and words kept until they are sent, here one draft a channel and
one a thread. Enter sends. Where the viewer can't write it says why instead:
the channel is archived, only the group's admins start threads there, or
their role doesn't allow it.

## Making channels

The group's admins make and change channels in one dialog: the name, the
purpose, who reads it and who starts threads. A channel's name in the API
(`slug`) is made from its name, with a number after it when the group has one
of that name. Archiving is there too; an archived channel is listed apart, for
the admins, and can be opened again.

## Not there yet

Unread marks in a group's list of channels, search, what a message said before
its edits, threads kept for reading offline, and saying who is typing.

## Checks

`web/scripts/test-threads.mjs` has the addresses, how pages join and the rules
the screens keep. `web/scripts/e2e-threads.mjs` does it all in a browser
(`E2E_ONLY=threads`), at 1440 px and on a phone, with another member writing
through the API meanwhile.
