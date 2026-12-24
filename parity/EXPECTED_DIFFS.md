# Intentional differences from UNA

Behavior a parity check should expect to differ, grouped by area. Each one
is a fix or a deliberate simplification, not an omission.

## Security

The security differences are kept with the maintainers' notes
(`docs/private/una-php-findings.md`), not here: they describe UNA PHP
as sites run it today. una-rs's own rules are in
[docs/access-model.md](../docs/access-model.md) and the guardrails.

## Visibility

| Area | UNA | una-rs |
|---|---|---|
| Lists | filtered in PHP after the query, so pages came back short | filtered in SQL; pages are always full |
| Restricted forum categories | hidden on two pages only | hidden everywhere: lists, search, comments, notifications |
| Specific friends and membership levels (privacy groups 6 and 9) | a privacy group per item; a picked friend must still be one | the audience `selected`, the same rule; in a group only its members among the picked; imported with UNA's picks, never wider (picked people must be imported and the author's friends here, levels need a role here) |
| Relations, specific relationships, custom privacy (7, 8, 99) | relations between members; group 99 shows the item to nobody but its author and admins | no relations; imported items with them are private to their author |
| Group content after closing a group | kept its old audience | narrowed to members at once |
| Anonymous posts | author visible in some feeds and APIs | never shown, never on the author's timeline, never sent to followers |
| A timeline post on a profile's timeline | shown only to whoever may see that profile too (`BxTimelineModule::isAllowedView`) | imported never wider than the profile is here: for members on a profile for members; for the author's own friends or followers on their own profile for them; the author's alone on someone else's profile for friends or followers, or one for its owner alone (`owner_profile_narrowed`) |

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
| Blocking | none between members; a group (or another context) bans a profile | a member blocks a member, a group bans one. Member blocks are una-rs's own (`docs/api-shared.md`, "Blocks"): UNA's group bans are imported, a person's or an organization's ban, which UNA never enforced, is counted `not_enforced_in_una`, and nothing of UNA's becomes a block |
| Pictures in comments | attached to a comment | none; imported comments come without them |
| Page blocks | service calls stored as strings | typed block types, checked when saved |

## Deleted in una-rs

An imported post, discussion, event, timeline post, photo, video, file,
album or album item that its member or a moderator deletes in una-rs stays
deleted. UNA still has its copy, and a run reads that copy again when UNA
changes it or the run is `--full`; the importer then leaves the item, and
its files, as they are and counts it `deleted_in_una_rs`. No status of
UNA's becomes `deleted` here (hidden and unknown ones become `hidden`), and
what a full run removes because UNA lost it is forgotten as it is removed,
so the importer can tell the two apart: an item it removed itself comes
back when UNA has it again. An item erased for good, with its member's
account or profile (`delete_content`) or with its group, has no row here
any more; the importer remembers bringing it, and that is how it tells. A
comment deleted here stays deleted as well, one erased here gets neither
its words nor its author back, and one edited here keeps its text: the
importer never writes a comment's state, nor a text someone changed. What
UNA has on something deleted here isn't brought, and is counted
`deleted_in_una_rs` too: comments, reactions, votes, favorites, reports,
answers to an event, polls with their answers and votes, links, reposts,
an album's items and an event's talk. An answer to someone else's comment
that was erased here is brought: under it where it is still there without
its words, on its own where it isn't. A poll taken off its item here isn't
brought again either.

A profile deleted in una-rs on its own (`DELETE /profiles/{id}`) stays
deleted, incremental or `--full`: nothing UNA says of it is written
(`deleted_here`), and one UNA no longer has isn't suspended instead. What
its deletion took isn't brought again, nor what UNA gained since: its field
values, follows, friendships and requests either way, the mutes it made,
its memberships and bans in groups, its levels, its reactions, votes,
favorites and poll votes, its reactions to messages and saved ones, and its
pictures. Each is counted `deleted_in_una_rs`. The same goes for the
profiles of an account deleted here, and of one a full run deleted. What
they wrote stays erased where it was (`delete_content`), and what UNA has
of theirs that no run had brought yet (items, comments, reposts, reports,
messages) isn't brought. Items they left here, deleted without
`delete_content`, follow UNA's copy as before.

A group deleted in una-rs stays deleted too (`deleted_here`), also once its
row is gone with what was posted in it. Its members, its talk and what UNA
has posted in it since are counted `deleted_in_una_rs`.

An account UNA no longer has is deleted by a full run as `POST /me/delete`
deletes one, by the same code: its email, password, second factor, links to
sign-in providers and sessions go, its profiles are suspended with their
field values erased, and `identity.profile_deleted` is published for each,
so their ties, marks and pictures go too. What they wrote stays
(`delete_content` is false), as UNA's own deletion of it comes with its
items. A group the account made stays with its owner, as after `POST
/me/delete`. Neither the member nor the site's owners are mailed. Should
UNA have the account again, it stays deleted here. The site's last admin
and last owner aren't deleted (`last_admin_kept`, `last_owner_kept`).

## Not imported

Photos, videos, files and albums come with their files when `--files`
points at UNA's storage directory, and so do profiles (picture and cover),
posts (cover and attachments), discussions and timeline posts
(attachments). What members did to content and to each other comes too:
comments, reactions and likes, votes, favorites, follows and friendships,
groups' bans, mutes and open reports (see "Marks" below). Events come as
items with their answers, and private messages of the messenger and of
the conversations module as conversations (see "Events" and "Private
messages" below), and the pages and menu items the site made in Studio
(see "Pages and menus" below). Not imported: the pictures of comments and
of link previews, lists of favorites, star ratings, marks and comments on
profiles, relations between members, who viewed what, notifications,
settings, sessions, and every module una-rs doesn't have; the import
report counts their timeline events, and what of the first six UNA has,
and of events and messages what has no place here (`not imported`), and
what the site changed of UNA's own pages, menus and words
(`site_changes`).
Content with a custom privacy list arrives private to its author.

### Roles

UNA gives membership levels to profiles and opens Studio to operators
(accounts with `sys_accounts.role & 2`), scoped by Studio roles
(`sys_std_roles_members.role`, a mask of `sys_std_roles` ids). una-rs has
member roles on profiles, as UNA's levels are, and on the account itself
(holding whichever profile it acts as), and apart from them Studio roles of
accounts (`owner`, `operator` and a site's own), so the import maps them
never wider than UNA had them:

| In UNA | Read from | In una-rs |
|---|---|---|
| An operator with the Master Studio role (role 1, as UNA's `BX_DOL_STUDIO_ROLE_MASTER`, whatever it is named) | `sys_accounts.role`, `sys_std_roles_members` | `admin` of the account itself, and the Studio role `owner` |
| An operator with other Studio roles only | the same | no member role (`operator_without_master` under `account_role`); the Studio roles of those names (UNA's `operator` is the built-in one) |
| An operator with no Studio role | the same | nothing (`operator_without_master`; `operator_without_studio_role` under `account_studio_role`) |
| What a Studio role holds | `sys_std_roles_actions2roles`, `sys_std_roles_actions` | the Studio permissions its actions name (`use <category>` is `studio.<category>`, `manage roles` `studio.roles`, `manage apps` `studio.apps`); `use mcp` has no part here (`studio_action_unmapped`) |
| An operator of a UNA without Studio roles (no `sys_std_roles_members`), which gave every operator all of Studio | `sys_accounts.role` | `admin` (`operator_without_studio_roles`), and `owner` |
| Level 7 *Moderator* and 8 *Administrator* (staff among members, with no Studio) | `sys_acl_levels_members` | `moderator`, on the profile |
| Level 9 *Premium* | the same | `premium`, on the profile |
| Level 6 *Suspended* | the same | that profile suspended, whether or not the account is confirmed; the account stays as `locked` says |
| The level a profile holds | the same, `sys_profiles`, `sys_accounts`, `sys_account_confirmation_type` | as `BxDolAcl` computes it: only on an active person or organization (not an account's `system` profile, nor a group, event or other context; UNA's workspaces aren't imported) of an account confirmed as the site asks (none, email, phone, both or either; email when the option is missing); the row begun latest of those begun and not ended (a queued paid level isn't in effect yet; an end of zero has passed), the lower level of two begun at once; its end running on through rows of the same level that follow it. Ends after 2038 are read as they are |
| Levels of several profiles of one account | the same | each profile's role on that profile, with its own end; none on the account's other profiles |
| A level on an account's `system` profile | the same | nothing: UNA counts that profile as level 2 *Account* whatever is assigned, which una-rs gives every account acting as no profile (`account`); counted (`level_on_account_profile` under `account_role`) |

The importer writes only role rows it inserted itself, and remembers each
with its `granted_at` (`import_ids`, entity `account_role` by UNA's account
for the account's own, `profile_role` by UNA's profile for a profile's). A row of its
own follows UNA's end, and a run with `--full` removes it when UNA no longer
gives it; other runs only add. A row that was there before it (given here,
or by an earlier version), or given again here since (an admin, `una admin
grant-role`), isn't its: its end and the row stay whatever UNA does. A role
someone removed here isn't given again while UNA goes on giving it
(`role_removed_in_una_rs`). The site's last permanent admin keeps the role
(`last_admin_kept`), and its last admin of any kind, or its last permanent
one, isn't suspended or deleted when UNA locks or loses the account
(`last_admin_kept`), as for every change of them in una-rs. An account
deleted here (`POST /me/delete`) is never written again, nor its profiles
(`deleted_here`), so it can't come back active with UNA's password and the
roles it kept. A record of what the importer granted that can't be read
fails the run. A level query
that fails fails the run. Counted besides: `admin` rows on imported
accounts that UNA doesn't make Master and no account here gave
(`admin_wider_than_una`; an earlier version gave level 8 and every
operator `admin`), and a run that leaves the site with no permanent admin
(`no_permanent_admin`).

Studio roles (`studio_role` and `account_studio_role`) are kept the same
way: the importer's grants are remembered with their `granted_at`, a
`--full` run takes away what UNA took away, a grant taken away here isn't
given again, the site's last owner keeps the role and its account
(`last_owner_kept`), and the report counts the owners it gave and took
(`owner_given`, `owner_taken`); an import emails nobody. A role's
permissions follow UNA's actions while they are what the importer last
wrote, or for `operator` the built-in default; one changed here stays
(`studio_role_changed_in_una_rs`), and without the actions tables none is
written (`studio_actions_unknown`). A role a site made in UNA whose name
makes no key is skipped (`unnamed`); a `--full` run deletes a role the
importer added when UNA no longer has it and nobody holds it
(`studio_role_in_use` otherwise). A Studio role of an account that isn't an
operator in UNA is counted and not given (`studio_role_without_operator`).

In level masks (`visible_for_levels` of pages, blocks, menu items and
fields; levels picked for an item), level 8 still lets in `admin` alone,
counted as narrowed, and a mask with level 7 but not 8 lets no moderator
in, since UNA's administrators are moderators here: narrower than UNA,
never wider.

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
| `deleted_in_una_rs` | the item or comment was deleted or erased in una-rs, or the member was |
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
| `deleted_in_una_rs` | the item was deleted in una-rs. It stays deleted, with the files it had, or erased with them. Of a picture or cover: the profile or its account was, which let its pictures go; none is brought for it again |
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

The report's rows `event_cover`, `event_picture`, `message_file` and
`convo_file` count the files of events and messages the same way.

### Events

UNA's event is a profile (`sys_profiles` of type `bx_events`, with its row
in `bx_events_data`) that members join; una-rs's is an item, as a post is,
that members answer. A site without the events module has none of these
rows in its report.

| In UNA | Read from | In una-rs |
|---|---|---|
| An event | `bx_events_data` | an event (`GET /events/{id}`): `event_name` as its title (`Untitled` when empty), `event_desc` sanitized, its summary taken from it |
| Its times | `date_start`, `date_end` (UTC seconds), `timezone` | `starts_at`, `ends_at`, `timezone`: the instants UNA stored and shows, in its zone. UNA's form turns the time typed into UTC with the zone's offset at the moment of saving, not at the event's date (`BxEventsFormEntry::fixTimezone`), so an event saved in one half of the year for the other is an hour off what was typed; UNA shows that instant, and so does una-rs. UNA writes an end equal to the start when none was given: that is no end here. An empty zone is UTC, as UNA reads it; one that isn't a zone's name is UTC too (`timezone_made_utc`). An event without a start isn't brought (`no_date`) |
| Its place | `bx_events_meta_locations`, else the serialized `location` column | `location`, in one line: street and number, city, state and zip, country |
| Who sees it | `allow_view_to` | public, members, friends or the author alone, as content's; `-` and a group's profile id is the group's, with the group's audience. A closed event (`c`), whose card UNA shows to all and the rest to its fans, and a secret one (`s`), shown to its fans alone, are the author's alone here (`closed_made_private`, `secret_made_private`): una-rs has no audience of an event's answerers. Never wider |
| Its state | `status`, `status_admin`, and the event profile's `sys_profiles.status` | as content's: `awaiting` with a later `published` is scheduled. A pending profile waits for a moderator (`profile_pending`), a suspended one is hidden (`profile_suspended`) |
| Its cover and picture | `cover` and `picture`, files of `bx_events_pics` | the event's cover, and its first attachment; pictures UNA's editor put in the text follow it, as a post's do |
| Its fans | `bx_events_fans`: a row each way once a member is in (`mutual`), one row while they ask | answers, `going` (report `event_rsvp`, read from the member's row, whose `content` is the event's profile). One who asked to join an event that approves its members and wasn't let in yet isn't going (`pending_in_una`); the other side's rows aren't read. UNA has no "maybe" |
| Comments, likes, reactions, scores, favorites, reports | `bx_events_cmts`, `bx_events_votes_track`, `bx_events_reactions_track`, `bx_events_scores_track`, `bx_events_favorites_track`, `bx_events_reports_track` | as every item's (see "Marks") |
| Its timeline event | `bx_timeline_events` of type `bx_events`, `added` | the event's `posted` activity; a repost of it is a repost |

What has no place, counted in `not imported`: repeats (`event_repeats`,
`bx_events_intervals`: an event comes as its first time), sessions
(`event_sessions`), questionnaires (`event_questionnaires`), tickets
(`event_tickets`), check-ins (`event_check_ins`), invitations
(`event_invitations`), fans' roles (`event_roles`, `bx_events_admins`:
an administrator answers like anyone, and the event is its author's to
edit), moderators' notes on comments (`moderator_notes`) and lists of
favorites. Reminders have no rows. UNA's `threshold` is a radius for
checking in, not a capacity: imported events have none, and no online
link, and aren't all-day.

UNA's event is a profile, which other rows name as one. None of them
widens or vanishes unsaid:

- A follow of an event is counted `event_profile` (una-rs follows
  profiles); so is any tie between people with an event for one side. A
  ban by an event is a module's una-rs has no bans for
  (`not_imported_module`).
- Content posted in an event's context (`allow_view_to` of `-` and the
  event's profile id), and a timeline post on an event's timeline
  (`owner_id` the event's profile), is kept to its author
  (`event_context_made_private`): an item holds no items, and nothing is
  shown wider than UNA showed it.
- A messenger talk of an event (type `events`) is counted
  (`context_talk`), see below.

Later runs:

- An event follows UNA while it is as the importer wrote it: its
  `updated_at` is UNA's `changed` the importer wrote, which `import_ids`
  remembers. One edited, moderated or approved here keeps what was done
  (`changed_in_una_rs`), but never stays wider than UNA has it: when UNA
  narrows who sees it, hides it, holds it back for a moderator or rejects
  it, or suspends its profile, that is applied (`narrowed_as_in_una`) and
  its text and times stay the member's. UNA widening it again doesn't
  widen it here. One deleted here stays deleted (`deleted_in_una_rs`). Events are read again when UNA changed them;
  `--full` reads all of them and removes the importer's events UNA no
  longer has.
- Fans are read whole on every run, as bans are: one UNA lets in arrives,
  one who leaves goes, on the next run of any kind, where the answer is
  still as the importer wrote it (going, at UNA's date). An answer
  withdrawn here stays withdrawn, and a `maybe` given here stays (UNA has
  no `maybe`, so one is always the member's).
- Answers announce nothing: the event's `going_count` follows the rows.

### Private messages

UNA has two modules for them, and a site may have either, both or
neither: each is found by its tables, and one that isn't there has no row
in the report. Both become una-rs's conversations (`modules/messages`).

| In UNA | Read from | In una-rs |
|---|---|---|
| A messenger talk of type *private* | `bx_messenger_lots`, `type = 2` | a conversation (`talk`). A talk of two that isn't a thread is direct, unless the pair already has a direct conversation here (made here or from a conversation of the other module), which makes it a group of two (`direct_taken_made_group`). Any other is a group, its title the talk's (a title of UNA's own, a language key, is none), its author the owner |
| A thread | a talk with `parent_jot` | a group of its own, with its own members: UNA copies the talk's participants into it once, and the lists part ways from then on |
| A talk of a group or an event | `type` 4 (groups) and 5 (events), its `url` the item's page (`i=<page>&id=<item>`, the page's module read from `sys_objects_page` or its default page's) | the group's or the event's talk: a group conversation with `group_id` or `event_id`, no owner, its members the group's or event's author and accepted fans (`bx_groups_fans`, `bx_events_fans`), following UNA's on every run as any talk's do. Who reads it is asked of the group or the event here. One of a space or another page is counted (`context_talk`), one of a group or event the importer didn't bring (`context_not_imported`), one of a group or event that has a talk here already, made here or another of UNA's lots of it (`context_talk_taken`), and one with more members than a talk may have here (`messages.max_talk_members`, `context_talk_too_large`), with their messages (`no_conversation`). UNA's group of 12,000 fans has a talk there; here each message writes every member's row, which the bound keeps small, so a group or event that large has none, as `openGroupConversation` answers `talk_too_large`. One brought before takes the fans UNA adds only while it has room (`talk_full`), and the rest on a later run that finds it |
| Talks of a page, broadcasts, sets | `type` 1, 6, 3 | not brought (`public_talk`, `broadcast`, `other_talk`), with their messages (`no_conversation`): a page's talk has nowhere to go |
| Mentions in a jot | `<a class="bx-mention" data-id="<profile>" data-value="<name>">` in `message` | the message's mentions (`message_mention`), `text` the name: of current members other than the author whom nobody blocks either way; others are counted (`author`, `not_a_member`, `blocked`, `no_profile`), for the messages a run writes. The link is its words in the message, `@` and the name, which clients link to the profile here; UNA's link to its profile page isn't kept. Written again with UNA's edits, gone with a deletion. Nobody is notified |
| Members | `participants` (a comma list), and the talk's author, who is always one | members. A profile that wasn't imported is left out (`member_not_imported`) |
| Mute and star | `bx_messenger_users_info`: `params` (serialized, `notification` 1 is muted) and `star` | the member's mute and star |
| Messages | `bx_messenger_jots` | messages (`jot`): `message` is HTML (Quill's, `<br/>` for lines), sanitized as a message sent here is; `reply` (or an older version's `reply` attachment) is what it replies to, in the same conversation; `last_edit` is the time of edit |
| A message in UNA's trash | `trash = 1` (UNA keeps its text there) | deleted, at its `last_edit`: a tombstone without text or files, as a deletion here leaves |
| Files | `bx_messenger_files` by `jot_id` (storage `bx_messenger_files`) | the message's uploads, ten at most (`over_limit`), each only if its message's author uploaded it (`other_member`). They hold no item: only the conversation's members see them, with the message, and their uploader |
| A call, a GIF, a repost | `vc`, `attachment` (serialized: `giphy`, `repost`) | nothing here: a message that is nothing else is left out (`call`, `no_content`), and one with text is noted (`giphy_not_imported`, `repost_not_imported`) |
| What a member hadn't read | `bx_messenger_unread_jots`: none is read to the end, one is unread from `first_jot_id` on | the member's read marker, so the unread count is UNA's. After a partial read UNA writes the jot just read there, so one more message may read as unread than UNA counted |
| A conversation | `bx_convos_conversations` | a conversation (`convo`): direct when it has two collaborators (as above), else a group, its author the owner, without a title |
| Its members | `bx_convos_conv2folder`: a row in any folder is one | members. A draft (its author's row in *drafts*, whoever else has a row: editing a draft gives its recipients rows in the author's folder, which they never see) isn't brought (`draft`). One who has it only in *spam* or *trash* has it hidden, as UNA leaves those out of its unread count; one who deleted it from the trash has no row and isn't a member |
| Its messages | its `text`, by its author at `added`, and its comments `bx_convos_cmts` in order | messages (`convo_message`): the text first. A comment UNA's moderators held back or hid isn't brought (`held_in_una`): its members never saw it |
| Its files | its author's ghosts of `bx_convos_files` | the first message's uploads. Pictures in comments aren't brought |
| What a member had read | `read_comments`: `-1` none, else how many after the first | the read marker. UNA counts only the shown comments; one held back before others puts the marker one early |

Exactly who UNA showed a conversation to, and never one more:

- Members are UNA's list on every run, read whole. One who left or was
  taken out in UNA after a run brought them, or deleted a conversation
  there, has left it here on the next run of any kind: it goes from their
  list and change stream (a tombstone), and its history with it, as
  leaving does here. Someone UNA never listed is never a member, whatever
  messages they wrote while they were one (theirs stay, as in UNA).
- One who left or was removed here stays out whatever UNA says; one the
  importer took out who is back in UNA's list comes back, as UNA shows
  them the talk again.
- Once someone wrote in a conversation here, UNA's changes of who is in it
  stop applying to it, direct or group: whoever UNA adds isn't let in, and
  whoever UNA takes out stays in, with what they wrote here
  (`written_in_una_rs`). A message UNA gets later from someone who isn't a
  member here isn't brought (`not_a_member_here`); a member's comes while
  who is in it here is still UNA's list. Once the two lists part (UNA
  added or took someone out, or someone left here), none of UNA's later
  messages is brought (`diverged_in_una_rs`): they were written for UNA's
  list, and one UNA took out would read them here. Members
  read a conversation's whole history, so following UNA would show what was
  written here to someone nobody here let in, and taking a member out would
  take away what they wrote. This only happens while both sites are in use
  at once, which the runbook avoids by switching UNA off first.
- A direct conversation is between its two alone: when UNA adds someone
  to a talk of two, or one of a conversation's two leaves it there, it
  becomes a group here (`direct_became_group`), its owner the talk's
  author, whatever was written in it here. So a direct message one of the
  two sends the other here starts a direct conversation of theirs, which
  nobody else reads, and nobody is kept from one.
- A talk or conversation whose id UNA gave out again (an older MySQL does
  after a restart) is told from the one before it by its date: the new one
  is new, and the old one, gone in UNA, is taken back. So is a message
  whose id was given out again, and reading new messages goes back to the
  last one that is still the one remembered.
- Only members read a conversation (and staff with `messages.moderate`,
  as for any conversation). Messages aren't indexed for search: the
  messages module keeps no index.

Quiet: rows are written as the module's own shapes, never through its
handlers. No `messages.sent` event is published, so no email, push or
standing notification; no realtime message goes to anyone. Member rows
stamp their transaction, as every change to them does, so a member's
change stream says the conversation changed. Read markers are written in
the transaction that writes the messages, and move only forward and only
over imported messages: at every point of a run a conversation reads as
UNA showed it, and what a member read here stays read.

Later runs:

- Every message is remembered in `import_ids` (`jot`, `convo_message`)
  with the times of edit and deletion it was written with, and is the
  importer's while it still has them. Runs read the messages added since
  the last one; `--full` reads them all: edits and deletions UNA made
  since are made here, and the importer's messages UNA no longer has are
  removed, with their files let go. A message edited or deleted here
  stays as its member left it.
- Every run removes a conversation UNA no longer has, or that is no
  conversation any more (a draft again), with its messages, unless someone
  wrote in it here (`kept_written_in_una_rs`): that one loses the
  importer's messages still as it wrote them, and is its members' from
  then on.
- A member's mute, star and hidden state and a group's title follow UNA
  while they are as the importer wrote them (the conversation's record
  says what that was); a change here holds. Read markers move to where UNA
  has them, never back: with every batch of messages, and on later runs
  for the conversations whose read state in UNA changed (the record keeps
  a digest of it), or all of them on a full run.
- An older messenger without `bx_messenger_unread_jots` (none of UNA's
  versions in its repository lacks the table) had no unread state to show:
  everything is read (`no_unread_state`). Members' settings without `star`
  bring the mutes alone.
- A member UNA adds later, or lets back in, has the conversation's last
  messages and their read marker set on the same run, as UNA has them:
  their unread count is UNA's.
- Messages are read once: the next run goes on after the last row read
  while UNA still has it with its date, so rows left out (other talks'
  jots, calls, drafts) aren't read again; only when that row is gone or
  its id was given out again does a run go back, to rows older than it.
- A batch of messages costs a fixed number of statements on both sides,
  however many it holds, with their files and read markers, and the conversations' last messages and the
  members' copies of them are made equal to the messages in the batch's
  transaction.

Reactions to messages (`message_reaction`, `bx_messenger_jot_reactions`)
come as the member's reaction to the message, with UNA's date, where the
site offers the emoji (`messages.reactions`; a variation selector doesn't
tell two apart). UNA lets members pick any emoji: one the site doesn't
offer is counted (`reaction_not_allowed`), so a site whose members used
many adds them to its list before importing. Counted too: a reaction on a
jot that wasn't brought (`no_message`), on a deleted message
(`message_deleted`), by a profile that wasn't (`no_profile`), and one a
member already gave here (`already_there`). Each is remembered with who,
which emoji and when; a full run takes back what UNA took back, and a
reaction taken back here stays taken back. Nothing is announced.

Saved jots (`saved_message`, `bx_messenger_saved_jots`) come as the
member's saved messages, dated as their messages, since UNA keeps no date
of a save. Counted: one of a jot that wasn't brought (`no_message`), of a
deleted message (`message_deleted`), by a profile that wasn't
(`no_profile`), by a profile that was never a member of the conversation
here (`not_a_member`; UNA lists a talk's saves whoever saved them), and one
a member already made here (`already_there`). The table has no ids, so
every run reads it whole; each save is remembered by its jot and profile,
a full run takes back what UNA took back, and one taken back or saved
again here stays as the member left it. Nothing is announced.

Not imported, counted: the votes of UNA's reaction object on jots
(`message_reaction_votes`, `bx_messenger_jots_rvotes_track`), which its
messenger doesn't show, and calls (`calls`).

### Pages and menus

The pages and menu items a site made in UNA's Studio come; UNA's and its
modules' own don't, una-rs having its own of each, and those it ships are
never changed or moved.

| In UNA | Read from | In una-rs |
|---|---|---|
| A page the site made | `sys_objects_page` with module `custom` (Studio's page builder files its pages so) | a page at `/` and its `uri` (lower case, `_` as `-`). A path una-rs has is left to it (`uri_taken`), and so is one the app or the server answers itself (`uri_reserved`, `una_layout::model::RESERVED_PATHS`, which Studio refuses too) |
| Its title | a language key | its words in the site's default language here; where UNA words it differently in two languages the site has here, also a key of the site's own (`custom.una.page_<id>`) worded in each, as the importer's (an admin's wording of it stays) |
| Its layout | `layout_id`, with UNA's cells as it installs them | one column `single`; a centre and a bar `sidebar_left` or `sidebar_right`; a centre and two bars `three_columns`; two halves `sidebar_right`. Top, centre and bottom are the main cell, in that order |
| Who sees it, and a block | `visible_for_levels` | roles, never wider: unconfirmed, pending and suspended (4, 5, 6) are those roles here, standard members `member`; a level UNA shuts out takes the roles its members have here out (moderators, UNA's administrators among them, and premium members are members too, so a page for standard members alone is left to admins, and one for level 7 without 8 lets no moderator in), a site's own level lets no one in, and nothing left is admins' (`visibility_narrowed`) |
| Its meta description, keywords, robots and title, code injected into the head or the footer, its submenu | the page's columns | not held (`meta_not_held`, `injections_not_imported`, `submenu_not_held`) |
| HTML blocks | `type` `html` | text blocks, sanitized as every `*_html` field: scripts, styles, frames and pictures go (`pictures_dropped`). A link under `{url_root}` to one of UNA's pages (`page/<uri>`, `page.php?i=<uri>`) leads to the page here, the site's or una-rs's own; other `{url_root}` links are left (`url_root_left`), and absolute links to UNA's host too, which the importer doesn't know. A page keeps its first 40 blocks (`over_limit`) |
| Language blocks | `type` `lang`: a key | text blocks: the default language's words, and the others' as translations |
| Menu blocks | `type` `menu`: a menu object | menu blocks of the una-rs menu it is (`sys_site` main, `sys_footer` footer, `sys_add_content` add, `sys_tabbar`, `sys_account_settings_submenu` settings, `sys_homepage_submenu` explore, `sys_account_notifications` account); another `no_menu` |
| Service blocks | `type` `service`: a module and a method, as JSON or PHP-serialized | the kind showing the same list: posts' `browse_public`, `browse_featured`, `browse_popular`, `browse_top`, `browse_updated` as `posts.list` with that sort; `bx_forum` `browse_index` `discussions.list`; groups' and persons' `browse_recent_profiles` `groups.list` and `identity.people`; photos', videos', files' and albums' `browse_public` their lists; the timeline's `get_block_view_hot` and `get_block_view_feed_and_hot` `timeline.hot` and `timeline.for_you`. Any other is `no_block_kind`, and the report names the call |
| Raw, custom and creative blocks | UNA's template markup (tags, markers, service macros), scripts, styles | not brought (`raw_not_imported`): what a text block keeps of them wouldn't be what the site showed |
| Picture blocks | a file of `sys_images` | not brought (`image_not_imported`): a text block shows no pictures |
| RSS, bento grid and wiki blocks | | not brought (`unsupported_type`) |
| A block's title, the line under it, icons | `title`, `description`, `icon`, `header_icon` | as the page's title; the line in the default language; icons that are names (an SVG or a picture is dropped, `icon_dropped`) |
| A block's design | `designbox_id`, `hidden_on`, `title_hidden_on`, `bg_hidden_on`, `padding_hidden_on`, `active` | the parts of the frame its design box has (UNA's default box, with all three, is the kind's own frame), the screens it and each part are hidden on, switched on or off |
| A menu item the site added | `sys_menu_items` with module `custom`, in the sets of the menus una-rs has (`sys_site`, `sys_footer`, `sys_add_content_links`, `sys_tabbar`, `sys_account_settings`, `sys_homepage_submenu`, `sys_account_notifications`); others `no_menu` | an item after the menu's own, in UNA's order: UNA orders a site's items among its own, which una-rs mostly has no items for. A menu holds 100 items; a new one past that is `over_limit` |
| Its link | `link` | an absolute address as it is; a UNA page (`page.php?i=`, `page/`, `{url_root}`) the path the page was brought at, or of una-rs's page for one of UNA's (home, about, terms, privacy, explore, the modules' homes; logging in and joining are those actions). A page of the site's not brought is `page_not_brought`, anything else `link_not_mapped` |
| Its title, icon, levels, screens, on or off | `title`, `icon`, `visible_for_levels`, `hidden_on`, `active` | as a page's and a block's. An item with a condition of its own (`visibility_custom`) is `custom_visibility`, a sub-item `nested_item`; the new-window flag isn't held (`new_window_not_held`) |

Every run reads every such page and item. Each has an `import_ids` row
(`page`, `menu_item`) with a digest of what UNA had and the page with its
blocks, or the item, as it was written. While it is still so, a run
rewrites it only when UNA's changed; a change here (a save of the page in
Studio with anything different, an item's words or link) makes it the
admin's, on every kind of run (counted `imported`, noted
`changed_in_una_rs`), and one deleted here stays deleted
(`deleted_in_una_rs`). A save of a menu gives every item a new id: an
item is found again in its menu by what it was written as, and goes on
following UNA where it was only moved (staying where the admin put it).
`--full` removes what UNA no longer has, with its words, unless an admin
changed it; a page it removes takes the importer's menu items leading to
it, and other links to it are counted (`links_to_removed_page`). The writes are the importer's, not an admin's, so they make no
audit rows; the layout's triggers tell running servers to reload.

Counted, for an admin to do again (`site_changes`): blocks the site put
on UNA's and its modules' pages (Studio files them as deletable, which no
installed block is), installed blocks there and installed items of the
menus una-rs has that are switched off (by the site or as installed: UNA
keeps no record of which), pages of modules una-rs doesn't have, by
module, and the language keys filed under `Custom` (where Studio files
what it saves) that nothing brought uses. Moving a block or an item
leaves no trace in UNA's database, and nor does an edit of an installed
string in Polyglot, which keeps it in its category: neither can be
counted. Edited email templates are counted with the notification
settings.
