# Intentional differences from UNA

Behavior a parity check should expect to differ, grouped by area. Each one
is a fix or a deliberate simplification, not an omission.

## Security

| Area | UNA | una-rs |
|---|---|---|
| Passwords | `sha1(md5(password) . salt)` | argon2id; an imported UNA hash works once and is replaced at sign-in |
| Sessions | `mt_rand` ids, not rotated at sign-in | 256-bit random tokens, new on every sign-in, stored hashed |
| Two-factor | could be skipped through the API | required for every client; admin APIs need it by default |
| CSRF | off in API mode; many changes were GETs | checked on every cookie request; changes are never GETs |
| Posting into groups | membership checked when the form rendered | checked when the post is submitted |
| Realtime | public channels anyone could subscribe to | a connection gets only its own profile's messages |
| Rich text | stored as typed | sanitized to an allowlist when saved |
| Pictures in rich text | `<img>` anywhere in a body, pointing at any address | none in the text; an imported body's pictures that are files of UNA's editor become attachments of the item |

## Visibility

| Area | UNA | una-rs |
|---|---|---|
| Lists | filtered in PHP after the query, so pages came back short | filtered in SQL; pages are always full |
| Restricted forum categories | hidden on two pages only | hidden everywhere: lists, search, comments, notifications |
| Selected friends, relations, custom privacy | supported | not yet; imported items with them are private to their author |
| Group content after closing a group | kept its old audience | narrowed to members at once |
| Anonymous posts | author visible in some feeds and APIs | never shown, never on the author's timeline, never sent to followers |

## Features

| Area | UNA | una-rs |
|---|---|---|
| Notifications | computed on every read | written when the event happens, grouped ("A and 5 others") |
| Discussion subscribers | listed but never notified | notified of new replies |
| Unread replies | not tracked | per-person read position, unread counts |
| Hot feed | table truncated and rebuilt (empty meanwhile) | recomputed in place every five minutes |
| Home feed | built on read from up to nine queries, offset paging | written on post, keyset paging; large accounts read on demand |
| Post edit history | none | every revision kept |
| Group roles | bitmask whose meaning depended on a site option | fixed ladder: owner, admin, moderator, member |
| Friends in the home feed | friends subscribed to each other | follows only; friends who don't follow don't appear |
| Posting on another person's timeline | allowed by their privacy | not yet; imported ones move to the author's timeline |
| Discussion cover | a picture of its own (`thumb`) | none; an imported one is the discussion's first attachment |
| Attachments on discussions | photos, videos and files | shown on imported discussions; ones started here take none yet |
| Order of a post's attachments | photos, videos, sounds, files; in each the newest upload first | the order they were attached in; imported ones keep UNA's |
| Likes and reactions | two things with a counter each: a like ("vote") and up to five reactions of one member on one item | one reaction of a profile on an item, a like being the reaction `like`; one counter, of the people who marked it |
| Lists of favorites | a member files favorites in lists of their own | favorites only |
| Blocking | none between members; a group (or another context) bans a profile | a member blocks a member, a group bans one. UNA's group bans are imported; nothing of UNA's is a block |
| Pictures in comments | attached to a comment | none; imported comments come without them |
| Page blocks | service calls stored as strings | typed block types, checked when saved |

## Deleted in una-rs

An imported post, discussion, timeline post, photo, video, file, album or
album item that its member or a moderator deletes in una-rs stays deleted.
UNA still has its copy, and a run reads that copy again when UNA changes it
or the run is `--full`; the importer then leaves the item, and its files,
as they are and counts it `deleted_in_una_rs`. No status of UNA's becomes
`deleted` here (hidden and unknown ones become `hidden`), and what a full
run removes because UNA lost it is forgotten as it is removed, so the
importer can tell the two apart: an item it removed itself comes back
when UNA has it again. A comment deleted here stays deleted as well, and
one edited here keeps its text: the importer never writes a comment's
state, nor a text someone changed. Marks on what was deleted here
(reactions, votes, favorites, reports) aren't brought, and are counted
`deleted_in_una_rs` too.

## Not imported

Photos, videos, files and albums come with their files when `--files`
points at UNA's storage directory, and so do profiles (picture and cover),
posts (cover and attachments), discussions and timeline posts
(attachments). What members did to content and to each other comes too:
comments, reactions and likes, votes, favorites, follows and friendships,
groups' bans, mutes and open reports (see "Marks" below). Not imported: the pictures of comments and of
link previews, lists of favorites, star ratings, marks and comments on
profiles, relations between members, who viewed what, notifications,
events, messages, settings, pages and menus (the starting site stays),
sessions, and every module una-rs doesn't have; the import report counts
their timeline events, and what of the first six UNA has (`not imported`).
Content with a custom privacy list arrives private to its author.

### Marks

| In UNA | Read from | In una-rs |
|---|---|---|
| Comments on a timeline post | `bx_timeline_comments`, which names the event | the post's comments, replies under their comments. The event of a module's item, where UNA keeps comments when the module's own are switched off, is that item. A comment on a repost has no place (`on_a_repost`): a repost is an activity here |
| A comment a moderator held back or hid | `sys_cmts_ids.status_admin` (`pending`, `hidden`) | held back or rejected, for every kind of comment: when it is first brought, and on a run with `--full` when it is shown here and no moderator here has decided about it: nobody approved, rejected or deleted it, and no report of it was dismissed or acted on (`held_as_in_una`). Only that way: a comment UNA approves later stays held here until a moderator here approves it, and what a moderator here decided stays |
| Likes | `*_votes_track` of posts, discussions, photos, videos, files, albums and album items, `bx_timeline_votes_track`, and `sys_cmts_votes_track` for comments | the reaction `like` |
| Reactions | `*_reactions_track` of the same, the timeline's and `sys_cmts_reactions_track` | the reaction of the same meaning (`love`, `joy` as `laugh`, `surprise` as `wow`, `sadness` as `sad`, `anger` as `angry`); a name una-rs has no kind for, a site's own or a freely picked emoji, is `like` (`unknown_made_like`) |
| Scores, up and down | `*_scores_track` of the same, the timeline's and `sys_cmts_scores_track` | votes, 1 and -1 |
| Favorites | `*_favorites_track` of posts, discussions, photos, videos, files, albums and album items | favorites. Something a member filed in two lists is one favorite, with the later date |
| Follows | `sys_profiles_conn_subscriptions` | follows |
| Friendships and requests | `sys_profiles_conn_friends`: a row each way once accepted (`mutual`), one row while asked | a friendship (one row for the two; the other side's row is counted `other_side`) or a request. A request UNA has since turned into a friendship is a friendship |
| A group's ban of a profile | `sys_profiles_conn_bans` whose first party is a group | the profile's row in the group, `banned`, whatever it was before (a member, a request); the group's items leave the profile's home feed, as when a group bans someone here; any moderator of the group may lift it |
| A ban whose first party is a person or an organization | the same table | nothing (`not_enforced_in_una`). UNA's groups and jobs make and check bans; nothing checks one of a person's or an organization's, which its connections endpoint lets a member write, so making it a block here would shut someone out who never was. A job's ban is counted `not_imported_module`, una-rs having no jobs, and a ban whose first party's profile row is gone `no_profile` |
| Muting someone's posts | `bx_timeline_mute` | a mute |
| Open reports | `*_reports_track` of the same kinds, the timeline's and `sys_cmts_reports_track`, status new or in process | open reports in the moderators' list: `spam` as spam, `scam` and `fraud` as illegal, `nude` as sexual, anything else as other, with the reporter's note |
| Views | the `views` of an item's own row, and of a timeline post's event | the item's view count, never lowered. Who viewed what (`*_views_track`) isn't kept |
| Featured | an item's `featured` | featured, as before |
| Pinned, sticky, promoted | the item's timeline event | on the item's activity. A module item's follow UNA on every run; a timeline post's are read once, with the post |

One reaction of a profile on an item is what una-rs holds. Where UNA has a
like and a reaction of one member on one item, the reaction is kept; of
several reactions, the latest, which is what UNA's own button showed; the
other rows are counted `one_per_member`. Someone who liked or reacted in
UNA finds their mark here, and the count on an item is the people who
marked it: UNA's two counters are one, less by those who gave both.

Marks on timeline events are routed as comments are: a timeline post is
its event, the event of a module's item is that item. Marks on comments
name UNA's own ids of comments (`sys_cmts_ids`), which say whose system
the comment is of.

The report has a row for each kind (`feed_comment`, `reaction`, `vote`,
`favorite`, `follow`, `friend`, `friend_request`, `group_ban`, `mute`,
`report`). Of each, every row a run reads is counted brought or left out
for one reason:

| Reason | Meaning |
|---|---|
| `no_target` | the item or comment wasn't imported: it doesn't exist, was left out, or is of a module una-rs doesn't have |
| `no_author`, `no_profile` | the profile wasn't imported; a guest's mark has none |
| `on_a_repost` | a comment or mark on a repost |
| `one_per_member` | another mark of the same member on the same item is the one kept |
| `other_side` (`friend`) | the other party's row of a friendship that is one row here |
| `blocked` (`follow`, `friend`, `friend_request`) | one of the two blocks the other in una-rs: nothing ties them |
| `not_enforced_in_una` (`group_ban`) | a person's or an organization's ban, which does nothing in UNA |
| `not_imported_module` (`group_ban`) | a ban of a context of a module una-rs doesn't have (a job) |
| `changed_in_una_rs` | the member has a mark of their own here, or changed or removed the imported one: it stays as they left it |
| `deleted_in_una_rs` | the item or comment was deleted in una-rs |
| `not_between_members` | a group's ban of a group, or a mute of or by a group |
| `self` | a ban or mute of oneself |
| `unknown_value` | a score that is neither `up` nor `down` |
| `handled_in_una` (`report`) | UNA's moderators had dealt with the report |
| `already_reported` (`report`) | the member has reported the item here, or twice in UNA |
| `id_out_of_range` | one of the two ids is over 268 million, more than the importer's record of a mark holds |

Later runs:

- Reactions, votes, favorites, follows, friendships and comments are read
  once, by the id of UNA's row, so a run with nothing new in UNA reads and
  writes nothing of them. Bans and mutes are read whole on every run (a
  row per ban and per mute, few beside the reactions), and a row that is
  there as it was written costs no write.
- Counters (an item's comments, reactions by kind, favorites, votes, a
  comment's replies) are made equal to the rows in the transaction that
  writes each batch of comments or marks, so a run that stops leaves none
  behind; a full run goes over all of them once more.
- A mark follows UNA while it is as the importer wrote it. The importer
  remembers each mark it wrote (`import_ids`, under the kind's name: the
  UNA row it came from and the time it was written with), and una-rs
  stamps a mark with the moment someone makes or changes it, so the two
  are told apart exactly. A reaction changed in UNA changes here on the
  next run; `--full` takes back the marks whose rows UNA no longer has,
  an unlike there being an unlike here, an unfollow an unfollow.
- UNA still has a row when a row with its id is there with the same
  member and the same date. An id alone doesn't say so: MySQL before 8.0
  and MariaDB before 10.2.4 give the highest ids out again after a
  restart.
- A member who, in una-rs, changes or removes a mark, or makes one UNA
  doesn't have, keeps what they did on every later run, incremental or
  full: a like taken back stays taken back, a reaction changed stays as
  changed, a follow made here or ended here stays so, and a ban placed
  here is never removed because UNA lacks it. A write says what it
  expects to find, so a mark made while a run is under way isn't written
  over either.
- A ban a group placed in UNA holds here after the next run of any kind,
  and one it lifted is lifted by the next run of any kind, where nobody
  here placed it again. A ban of someone a later run imports arrives with
  them. Someone banned from a group, in UNA or here, isn't made a member
  again by UNA's list of members.
- Open reports come once. One a moderator here dealt with stays dealt
  with; `--full` takes back the ones still open here that UNA has closed
  or lost.
- What the importer remembers of a mark is a row of about 170 bytes with
  its index entries, as much as the mark itself. Once UNA is switched off
  for good the rows can go (`docs/upgrade.md`).

Not done:

- A timeline post's pinned, sticky and promoted flags are read with the
  post and not again; a module item's are written from UNA on every run,
  also over a change made here.
- A like or reaction that gave way to another (`one_per_member`) and is
  the only one left in UNA afterwards arrives with the next `--full`, or
  at once when it is a new row.
- Marks by a profile, or on an item, that an earlier run left out and a
  later one brings arrive with the next `--full` (bans and mutes at
  once).
- A comment's moderation follows UNA only where that hides the comment,
  and only on `--full`. A moderator here decided about a comment when its
  row's `updated_at` moved (approved, rejected, deleted) or a report of
  it was resolved (dismissed or acted on); one they never looked at is
  held as UNA holds it.

### Files

`una import --files <UNA's storage directory>` reads each file from
`<directory>/<storage>/<path>`, as UNA's local storage keeps them, and
stores it like an upload: the type is sniffed again, pictures get their
copies and videos their MP4 from the worker.

The run stops before anything is imported when `--files` isn't UNA's
whole `storage/` directory: not a directory, none of UNA's storages in
it, or a storage that keeps its files locally and has any (its engine in
`sys_objects_storage` is `Local`) without its directory there. The error
names the storage and the path. A storage with another engine (S3 and the
like) has no directory to look for and isn't read: its files are counted
`not_local_storage`, and come only once they are copied to a directory
laid out the same way and the storage's engine says `Local`.

| In UNA | Read from | In una-rs |
|---|---|---|
| A person's, organization's or group's picture and cover | `picture` and `cover` of `bx_persons_data`, `bx_organizations_data`, `bx_groups_data`: files of `bx_persons_pictures`, `bx_organizations_pics`, `bx_groups_pics` | the profile's avatar and cover. UNA keeps the picture as its member cropped it, and that file is brought |
| A post's cover | `bx_posts_posts.thumb`, a file of `bx_posts_covers` | the post's cover |
| A post's photos, videos, sounds and files | `sys_storage_ghosts` rows of `bx_posts_photos`, `bx_posts_videos`, `bx_posts_sounds`, `bx_posts_files` with the post's id and its author for `profile_id` (the one behind an anonymous post too) | the post's attachments, in UNA's order. Anyone can upload a file naming someone else's post; UNA lists the author's alone, and only those are read |
| A discussion's cover, photos, videos and files | `bx_forum_discussions.thumb` (`bx_forum_covers`) and its author's ghosts of `bx_forum_photos`, `bx_forum_videos`, `bx_forum_files` | the discussion's attachments, the cover first |
| A timeline post's photos, videos and files | `bx_timeline_photos2events`, `bx_timeline_videos2events`, `bx_timeline_files2events`, which UNA writes only for its author's uploads | the post's attachments. A post that was only files, or only a poll, is a post without text |
| A picture uploaded in UNA's editor and shown in a text | `<img>` in the body of a post, discussion or timeline post whose address is the image transcoder's (`image_transcoder.php?o=sys_images_editor&h=<id>`) or the stored file's (`s/sys_images_editor/<name>`) | an attachment of the item, after its own, when the item's author uploaded it (any profile of the same account). UNA serves the transcoder's address only with its signature, so a bare id in someone else's text brings nothing (`other_member`). una-rs's text holds no pictures, so the text itself comes without it |

The report has a row for each (`profile_picture`, `profile_cover`,
`post_cover`, `post_attachment`, `discussion_attachment`,
`feed_post_attachment`, `embedded_picture`) with what the source has, what
was brought and why the rest wasn't:

| Reason | Meaning |
|---|---|
| `no_files_dir` | the run had no `--files`. The next run that has it brings the file |
| `not_local_storage` | the storage's engine isn't `Local`: UNA keeps its files elsewhere |
| `no_stored_file` | UNA's storage table has no row for the file |
| `file_missing` | the file isn't in the directory, or is empty. Read again by a run with `--full`, or when UNA changes the item |
| `invalid_path` | the storage row's path would leave the directory; nothing outside it is read |
| `too_large` | larger than an upload may be (`[media] max_upload_mb`). Read again by a run with `--full` once the limit is raised |
| `unsupported_type` | not a type uploads accept |
| `not_an_image` | a picture or cover that isn't an image |
| `over_limit` | the item already holds as many files as una-rs lets one hold (posts: the `max_attachments` setting; discussions 20; timeline posts 10). The first ones in UNA's order are brought; a run with `--full` brings more once there is room |
| `no_profile`, `no_item` | the profile or item wasn't imported |
| `deleted_in_una_rs` | the item was deleted in una-rs. It stays deleted, with the files it had |
| `in_another_item` | the file is already another item's: a file belongs to one. Said on every run that reads the second item. When the first item no longer names it in UNA, a full run takes it off that item and the next run gives it to the one that still does |
| `changed_here` | someone changed the picture, the cover or the item's files in una-rs; they stay as they are |
| `other_member` (`embedded_picture`) | a picture of UNA's editor that the item's author didn't upload |
| `id_taken` | two files of one storage stored in the same second with ids 64,000 apart get one id here; the second is left out |
| `not_una_storage`, `other_storage`, `other_item` (`embedded_picture`) | a picture in a text that isn't a file of UNA's editor: another site's, another storage's, or a file of the module that isn't the item's own. It is left out, as the text's `<img>` is |

Later runs:

- A file is stored once. Its una-rs id comes from its storage row, and its
  row is written together with a record of which file it is and what holds
  it (`import_ids`, entity `upload`), so a run reads no file it has
  brought. A file left out is tried again when its profile or item is next
  read: a profile on every run, an item when UNA changed it or the run is
  `--full`.
- A picture, a cover or an item's files follow UNA while they are as the
  importer left them. A member who replaces or removes their picture, or
  attaches or removes a file of a post, keeps what they made of it on every
  later run, incremental or full.
- Another picture in UNA replaces the imported one; a new attachment joins
  the ones an item holds, after them.
- `--full` also removes what UNA no longer has: the picture or cover is
  cleared where it is still the one the importer set, the attachment
  detached from the item it was brought for where nobody changed that
  item's files, and the upload cleanup deletes the file an hour later. The
  report's `removed` counts those. A file its member moved to another item
  stays there. A file counts as UNA's while the item that holds it names
  it: another item naming it too, or someone else's text, doesn't keep it.
- A picture or cover its member removed stays removed: the importer keeps
  what it remembers of it, so the next one UNA gets isn't set over the
  removal.
- Posts and discussions are looked at again when UNA changed them
  (`changed`). Timeline posts are read once, by id; the first run with
  `--files` goes back over the ones read without it.
- Files are read and put in the store before a transaction is opened for
  their rows. A run that fails in between leaves an object without a row,
  under the key its id gives it, and the next run puts it there again.

Not done:

- A member can't add files to a discussion or remove the ones an imported
  one came with: discussions have no attachment edit yet.
- A file uploaded in UNA's edit form and never saved with its item doesn't
  change the item's `changed`, so an incremental run doesn't see it once
  it is saved without another change; `--full` does.
- UNA storages kept in S3 or another engine aren't read; their files are
  counted `not_local_storage`.
- A timeline post of a link alone keeps UNA's sentence about it ("…
  added a post") for a text: una-rs has no post without text, file or
  poll.
- A post's cover follows UNA apart from its other files: a member who
  only changed the attachments still gets UNA's new cover, and loses the
  one UNA drops.

An attachment is shown to whoever may see its item, and to nobody else: its
address is signed for a while each time the item is sent. A profile's
picture and cover have a lasting address (`/api/v1/images/{id}`) that asks
for no sign-in, as UNA's are public files; a profile that isn't public
doesn't name its cover to those it is closed to, and the address still
answers whoever has it.
