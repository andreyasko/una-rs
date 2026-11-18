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
when UNA has it again. A comment deleted here stays deleted as well: the
importer never writes a comment's state.

## Not imported

Photos, videos, files and albums come with their files when `--files`
points at UNA's storage directory, and so do profiles (picture and cover),
posts (cover and attachments), discussions and timeline posts
(attachments). Not imported: the files of comments, the pictures of link
previews, timeline posts' own comments and reactions, blocks, votes,
favorites, notifications, events, messages, settings, pages and menus (the
starting site stays), sessions, and every module una-rs doesn't have; the
import report counts their timeline events. Content with a custom privacy
list arrives private to its author.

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
