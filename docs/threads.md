# Threads

Channels in a group, where a message starts a thread and every reply can be answered in turn, heading a thread of its own. The module is `modules/threads`, its routes are under `/api/v1/threads`, and its pages in the web app are [web-member-threads.md](web-member-threads.md).

## Channels

A group's admins make channels, up to `threads.max_channels` of them, and making the first is what turns threads on in a group. A channel has a name, a slug, a purpose, a place in the list, and two rules:

- **Who reads** (`readers`): the group's members, or `everyone`, guests too, which holds only while the group itself is public.
- **Who starts threads** (`starters`): whoever may post in the group, or its admins alone, as in a channel for announcements. Whoever may post in the group replies either way.

An archived channel is read and not written in: nobody writes in it, and only staff still edit what is there.

## Who reads a message

Whoever reads its channel. The rule isn't copied onto messages: each is an item behind the gate `threads` ([architecture.md](architecture.md#who-sees-what)), which asks the channel and the group every time. Someone who leaves the group, or a group that closes, loses what is in the channels at once, and nothing is rewritten.

Two people read a message without its channel: its author, after leaving the group, and a moderator it was reported to. They get the message, with `channel: null` and nothing of what is around it.

No feed, search page, hashtag page or profile lists messages (their own list finds them, below), and staff have no way around the channel but those every item has: a report, or an elevation, both recorded.

## A message and its place

What someone said is an item (`content`) with a row for each edit (`thread_revisions`). Where they said it is another row (`thread_messages`), without words and without a name. Deleting a message, or erasing its author, takes the first and leaves the second while there are replies under it, so nobody's answer goes with somebody else's question. The API then answers the place with `message: null`.

`replies` counts what is there to list under a message. Triggers on `content` keep it, whoever changes the item: its author, a moderator, an erasure, SQL. They take the thread's first message before any other row, so two changes in one thread take turns.

An edit names the revision it was made from (`expected_revision`). When someone else was first the answer is `409 revision_conflict`, and nothing is overwritten. Whoever reads a message reads what it said before.

## Who is told

- **Of replies:** whoever follows a message above the reply, at any depth. Starting a thread follows it, and answering a message follows that message. The last choice on the way down counts, so part of a thread can be left while the rest is followed (`DELETE /threads/messages/{id}/follow`), and writing there again doesn't undo that.
- **Of new threads:** whoever follows the channel. Nobody does until they ask to.
- **Of mentions:** as everywhere, and only who reads the channel.

A follower who no longer reads the channel, or who blocks the author, isn't told. Followers are told by jobs of 500 each, so posting costs the same in a group of any size. Unread notifications of one thread are one row. They are shown in the app only: no email or push is worded for them. Whatever names a message leads to `/threads/{id}`, its own address.

## Every group's threads

`GET /threads` lists the threads of all the viewer's groups, the last answered first, each with its first message and its last reply cut short, its group and channel, and whether it is unread. `filter=unread` and `filter=following` narrow it, `context_id` to one group, and `q` to the threads in which a message, the first or a reply, has the words, where the viewer may read it; a thread found by a reply names it (`found`). Only groups the viewer belongs to are in it: a channel everybody reads is found in its group. `GET /threads/groups` lists those groups, the ones that have a channel, by name.

A thread is unread for whoever was told of something in it and hasn't read it: those who take part in it, follow it or a part of it, and, when it is new, those who follow its channel. For anyone else it is neither read nor unread, and nothing records that they opened it. `thread_marks` holds that, a row for each profile and thread, with when the profile was last told and how far it read. `PUT /threads/messages/{id}/read` moves the second on, and takes the thread's notifications with it; `POST /threads/read` does it for every thread. Marks that say nothing any more are removed daily (`threads.prune_marks`).

The change stream ([sync-design.md](sync-design.md)) sends the first page of the list as `threads`, a message as `thread_message`, and the number of unread threads as the badge `threads`, up to 100.

## Limits and removal

`threads.max_depth` is how many levels of replies a thread goes down (`409 thread_too_deep` past it), `threads.max_media` how many uploads a message shows, and `threads.review_new` holds new messages for a moderator. The permission `threads.post` has a quota, 600 an hour by default, which edits count against.

A deleted group's channels go with it, a batch at a time (`threads.delete_context`), and the group's own removal waits for that. A member's export has what they wrote, every revision of it, what they follow and what they read (`threads.json`).

## Not there yet

Unread marks in a group's list of channels, and search inside a channel.
