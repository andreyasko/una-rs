# UNA fixture for the importer tests

A small UNA MariaDB database for `tests/import.rs`: `schema.sql` has the tables the importer reads, `seed.sql` has synthetic rows (invented people, text and files, nothing from a real site) for every kind of row it imports, plus some it should skip and explain, and `storage/` has the files of its photos, files and album media, of its profiles, posts, discussions and timeline posts, and of its events and messages.

Load it into the compose file's MariaDB (`docker compose up -d --wait`) and point the tests at it. Loading again starts it over.

```bash
docker compose exec -T mariadb mariadb -uroot -proot -e "DROP DATABASE IF EXISTS una; CREATE DATABASE una; GRANT ALL ON una.* TO una"
cat crates/una-importer/tests/fixture/{schema,seed}.sql | docker compose exec -T mariadb mariadb -uuna -puna una
UNA_IMPORT_SOURCE=mysql://una:una@localhost:53306/una UNA_IMPORT_FIXTURE=1 \
  UNA_IMPORT_FILES=$PWD/crates/una-importer/tests/fixture/storage \
  cargo test -p una-importer --test import
```

CI loads it the same way and runs the whole workspace's tests with these variables.

Tests that change the source, or need one without the notifications module, import from a copy of the fixture in a database of their own (`una_scratch_<pid>_<test>`), dropped when the test ends, also when it fails. The `una` user may not create a database, so they make it, and the importer reads it, as the MariaDB's root, with the password the compose file and CI give it (`root`); no grant is left behind.

`UNA_IMPORT_FIXTURE=1` also checks that every entity imported something, except those the fixture leaves empty on purpose (listed in the test).

## Languages

`sys_localization_languages` has four, for the cases of the languages step (`src/languages.rs`):

| Language | In UNA | Imported as |
|---|---|---|
| 1 `en` English | enabled | not written: una-rs has it built in (`served`), and remembered as not the importer's |
| 2 `ru` Русский | enabled | a row of `i18n_languages`, `ltr` |
| 3 `de` Deutsch | switched off | not written (`disabled`) |
| 4 `he` עברית | enabled, `Direction = 'RTL'` | a row, `rtl` |

Tests add the odd ones to a copy: two names that are one tag (`pt_BR`, `pt-br`: the second is a `duplicate`), an empty title, a title with a direction override and a `Direction` UNA doesn't name, which take the tag's own.

`sys_options` has `lang_default = 'ru'`, which the importer doesn't set in una-rs: the report says `default_language_differs: ru`.

Accounts carry `lang_id`: Brook's is Russian and Eli's Hebrew, which they keep; Flo's is German, which the site doesn't serve, and Cyrus has none (`0`), so both get una-rs's default. The captions of profile fields are in English and Russian and both come; the one German caption (`_custom_input_hobbies`) is skipped as `unserved_locale` until a test switches German on in a copy of the fixture.

## Roles

Who holds what in UNA, and what the importer makes of it (`people::roles`), never wider than UNA and where UNA gives it: Master's `admin` on the account itself (`account_role`), a level on the profile it is on (`profile_role`), never on the account's other profiles:

| Account | In UNA | Imported as |
|---|---|---|
| 1 Ada | an operator (`role` 3) with the Master and Operator Studio roles (`sys_std_roles_members.role` 3) | `admin` of the account; the Studio roles `owner` and `operator` |
| 2 Brook | profile 2 premium (level 9) until 2099; his organizations 11 and 12 no level | `premium` on profile 2 until 2099; nothing on 11 and 12 |
| 3 Cyrus | profile 3 an administrator (level 8: staff among members, with no Studio); his email unconfirmed, his phone confirmed | `moderator` on profile 3, as level 7 is: the site counts an account confirmed by email or phone (`sys_account_confirmation_type` `email_or_phone`) |
| 4 Dana | a premium level that ended in 2020; the account `locked` | nothing; the account suspended |
| 5 Eli | an operator with UNA's `operator` Studio role alone (2); premium (level 9) on his `system` profile (90), which nobody acts as and UNA counts as level 2 whatever is assigned | no member role (`operator_without_master` and `level_on_account_profile` under `account_role`); the Studio role `operator` |
| 7 Flo | profile 10 suspended (level 6) | the profile suspended, the account active |

`sys_std_roles` has UNA's two installed roles, `master` (1) and `operator` (2), and one the site made, `editors` (3), which nobody holds and which becomes a Studio role of its name; a member's `role` is a mask of role ids, bit `1 << (id - 1)`. `sys_std_roles_actions` and `sys_std_roles_actions2roles` are UNA's install's: Master holds every action, the operator the seven `use` categories and `use mcp` (which una-rs has no part of Studio for, counted), `editors` `use appearance` and `use content`. A level counts, as in UNA, only for an active person or organization of a confirmed account (level 6 suspends the profile whatever the account), from the time its row begins (`DateStarts`), and its end runs on through rows of the same level that follow it. Tests change a copy for the rest: other confirmation types, queued, back-to-back and zero-ended levels, a role named `master` that isn't id 1 (Master is id 1), an operator with no row in `sys_std_roles_members`, a UNA without the Studio roles tables (every operator `admin`), a moderator (level 7), several profiles of one account with their own levels and ends (each profile holds its own, and `--full` takes one away from that profile alone), levels UNA takes away on a later run, and a level query that fails.

## Profile privacy

`bx_persons_data` and `bx_organizations_data` carry `allow_view_to` and `allow_contact_to`, which the importer turns into a profile's `visible_to` and `contactable_by`, never wider than UNA had them. The rows cover every case:

| Profile | `allow_view_to` | `allow_contact_to` | Imported as |
|---|---|---|---|
| 1 Ada, 7 Quill & Co | `3` (default) | `3` (default) | public, public |
| 2 Brook | `5` friends | `5` friends | friends, friends |
| 3 Cyrus | `3` | `2` me only | public, private |
| 4 Dana | `6` selected friends | `9` selected levels | private, private (both counted as `privacy_made_private`) |
| 5 Eli | `2` me only | `3` | private, public |
| 10 Flo | `4` members | `3` | members, public |
| 11 Night Bakery | `c` closed | `3` | friends (`closed_made_friends`), public |
| 12 Tide Table Society | `s` secret | `c` | private (`privacy_made_private`), friends (`closed_made_friends`) |

Only `3` is public. A value that is NULL, empty or of a type the importer can't read is private and counted, as UNA refuses a setting it can't make out; a number column is read as its decimal text; a table without the column (an older UNA) leaves the profile public. The fixture's columns are all `varchar` and set, so `tests/import.rs` changes a copy of it for those cases (`profile_privacy_reads_whatever_the_column_holds`).

Organization 12's row has `changed = 0`, as rows UNA never edited have, so that a second run is shown not to rewrite it for the time it was imported at.

Organizations 11 and 12 are Brook's and exist for this alone; their privacy also keeps their one field value (asking to approve members) out of the fields import. `allow_post_to` ("Who can post to my profile") is in the schema and isn't read: una-rs has no posting on someone else's timeline. Groups' `allow_view_to` is their `visibility`, as before.

## Specific friends and levels

Post 8 is Ada's for "Specific friends" (`allow_view_to` 6): its group in `sys_privacy_groups_custom` names Brook, her friend, Cyrus, who only asked to be one, and Ghost, who isn't imported. It arrives `selected` with Brook alone (`picks_narrowed`). `specific_friends_and_levels_come_as_picks` adds, in a copy, posts for specific levels (9), a custom group (99) and specific relationships (8), and changes them in UNA and in una-rs.

## Files of profiles, posts, discussions and timeline posts

`sys_objects_storage` says every storage keeps its files locally, so each one that has files has its directory in `storage/`: `bx_posts_videos` and `bx_videos_videos` hold nothing but a placeholder, the one video of each being a file that is missing on purpose.

`storage/<storage table>/<path>` holds small real files (PNGs a few pixels wide, a PDF, an MP3 and an MP4 of under two kilobytes); several storage rows may name one file. UNA's own paths have three levels and no extension; the fixture's are `a/b/<name>`, which reads the same way.

| What | Rows | Imported as |
|---|---|---|
| Pictures and covers | `picture` and `cover` of the data tables, files of `bx_persons_pictures`, `bx_organizations_pics`, `bx_groups_pics` | Ada, Brook and Quill & Co have both, the walkers a picture, the bakers a cover. Skipped: Cyrus's file isn't in `storage/` (`file_missing`), Dana's is a PDF (`not_an_image`), Eli's path leaves the directory for a picture that exists (`invalid_path`), Ghost isn't imported (`no_profile`), Flo's has no storage row (`no_stored_file`) |
| Post 1 | `thumb` 1 (`bx_posts_covers`); ghosts of two photos, a video, a sound, a PDF and a text file | cover and attachments in UNA's order: the photo uploaded later first, then the sound and the PDF. The video's file is missing and a text file is no upload |
| Posts 2, 3, 7 | a photo; a cover; a cover and a photo | post 2 is for members and post 3 in the closed group, so their files are too; post 7 isn't imported (`no_item`) |
| Posts 4, 6 | a photo each | post 4 waits for a moderator, and so does its photo; post 6 was left without a name (`author` -3) and its owner is still Cyrus, whose ghost it is |
| An upload that names someone else's post | photo 8, Cyrus's, with `content_id` 1 (Ada's post) | nothing: UNA lists a post's files of its owner alone, and the totals don't count it |
| An upload never saved | photo 5, whose ghost has `content_id` 0 | nothing: UNA shows it nowhere |
| Discussion 1, 3, 4 | `thumb` (`bx_forum_covers`) and ghosts of a photo and a PDF; a photo; a cover | attachments, the cover first; discussion 3 is in the closed group; discussion 4 isn't imported. Forum file 2 is a reply's (`bx_forum_files_cmts` shares the table) and isn't read |
| Timeline post 4, 9 | two photos, a video, a PDF (`bx_timeline_*2events`); a photo | attachments; post 9 is in the closed group |
| Timeline posts 20, 21 | a photo and no text; a video and no text, the file missing | post 20 is a post without text; post 21 has nothing to show (`empty`) |
| Pictures in a text | `<img>` with the editor's transcoder link (`h` is the file's id in `sys_images_editor`) or the stored file's address: file 1 in Ada's post 1 (beside a photo of the post itself and another site's picture) and again in her timeline post 4; file 2 in Brook's discussion 2; file 3 in Cyrus's timeline post 22; file 4, uploaded as Ada's organization, in Ada's discussion 1; file 5 in Brook's post 9 for friends (its `alt` holds a `>`), and named by Cyrus's public post 22 without a signature | an attachment each of post 1, discussions 1 and 2, post 9 and post 22. The photo is one already, the other site's is `not_una_storage`, the one Ada shows twice stays post 1's (`in_another_item`), and Brook's picture isn't brought for Cyrus (`other_member`) |

## What members did

| What | Rows | Imported as |
|---|---|---|
| Comments on timeline events | `bx_timeline_comments` 1 to 9 | 1 to 3 on Ada's timeline post 4 (2 a reply; 3 held back, `sys_cmts_ids` says `pending`), 4 on the post in the closed group, 5 on the event of post 1, which is post 1's. Skipped: 6 on a repost, 7 on another module's event, 8 by Ghost, 9 on a post that wasn't imported |
| Likes, reactions, scores | `bx_posts_votes_track`, `bx_posts_scores_track`, `bx_timeline_votes_track`, `bx_timeline_reactions_track`, `bx_timeline_scores_track`, `sys_cmts_votes_track`, `sys_cmts_reactions_track`, beside the reactions each module had | one reaction of a member on an item: Brook's like of post 1 and of timeline post 4 give way to his reactions, Ada's like of a comment to her reaction, the earlier of Cyrus's two reactions to the later; an emoji una-rs has no kind for is a like; a reaction to the event of post 1 is post 1's. Scores are votes; one is of no known type |
| Favorites | `bx_posts_favorites_track`, `bx_forum_favorites_track`, a list in `bx_posts_favorites_lists` | Brook keeps post 1 (twice in UNA, once in a list), Ada post 3, Cyrus discussion 1; the list is counted |
| Bans | `sys_profiles_conn_bans` | the walkers ban Dana and the bakers Cyrus. Skipped: a ban of Ghost, and the three rows whose first party is a person (Eli's of Flo, Ghost's, Ada's of a group), which do nothing in UNA |
| Mutes | `bx_timeline_mute` | Dana mutes Cyrus; Ghost's is skipped |
| Reports | `bx_posts_reports_track`, `bx_timeline_reports_track`, `sys_cmts_reports_track` | three open ones (post 6, timeline post 4, Brook's comment on it); one dealt with in UNA and one of a missing post are skipped |
| A picture in a comment | `sys_cmts_images2entries` | counted as not imported |

The fixture's mute is between people the tests don't sign in as (Dana and Cyrus), so that the other tests' feeds and lists stay as they were; the tests add bans and mutes of Ada, Brook and Cyrus to a copy.

The tests change a copy of the fixture for what it can't hold at once: a member's own picture and edited post, new files and dropped ones in UNA, a run without the directory or with a wrong one, a file that turns up later, a lower limit of attachments, paths out of the storage, a file over the upload size, two files that would get one id, the state an aborted run or an earlier version left, and timeline posts of a poll or a link alone.

## Events

`bx_events_data` 11 to 15, whose profiles are `sys_profiles` 13 to 17 (type `bx_events`). Ids start at 11 so that the rows that stood for a module una-rs didn't have (timeline event 14 and repost 13 of event 1, comment 1 of comment system 9) still have no target.

| Event | What it is | Imported as |
|---|---|---|
| 11 Harbour clean-up | Ada's, public, cover and picture in `bx_events_pics`, a place in `bx_events_meta_locations`, a weekly repeat, Ada, Brook and Cyrus fans, Brook's comment, its timeline event (23) | an event with its cover, the picture as an attachment, three going; the repeat counted (`event_repeats`) |
| 12 Bakers' supper | Brook's, members, approves who joins: Dana asked (`mutual` 0); no zone; its place only in the serialized `location`; Brook its administrator | members only, UTC, `Porthleven, GB`, Brook going; Dana `pending_in_una`; the role counted (`event_roles`) |
| 13 Lighthouse keepers | Ada's, closed (`c`), Ada and Brook fans | Ada's alone (`closed_made_private`) |
| 14 Saturday walk | Ada's, in the public group (`-8`) | the group's, public |
| 15 Ghost meeting | Ghost's | `no_author`; Ghost's fan row too |

Timeline post 24 is Brook's on the clean-up's timeline (`owner_id` 13), for anyone: his alone here (`event_context_made_private`). Timeline post 25 is Cyrus's on Brook's timeline, for anyone, and Brook's profile is for his friends: Cyrus's alone here (`owner_profile_narrowed`).

Marks on events, a follow of an event's profile and a post in an event's context are added by the tests to a copy.

## Private messages

Messenger (`bx_messenger_*`):

| Talk | What it is | Imported as |
|---|---|---|
| 1 | the site's set of members (type 3) | `other_talk` |
| 2 | Ada and Brook, private, two | direct. Brook replies to Ada (jot 2), deletes one (4, in UNA's trash with its text), Ada edits one (5); a call (12) is left out. Brook muted it; he hasn't read Ada's last (`bx_messenger_unread_jots`) |
| 3 Pier crew | Ada's, with Brook and Cyrus (`participants` lists only them: the author is always one) | a group, Ada the owner and its star. Jot 6 has a photo (`bx_messenger_files`); Eli wrote 9 and isn't in it any more; a GIF (13) and Ghost's (14) are left out. Ada hasn't read from 7 on, Brook from 6 on |
| 4 | a page's (type 1) | `public_talk`, with its jot |
| 5 | a thread of jot 6, Ada and Cyrus | a group of its own |
| 6 | a group's (type 4) | `context_talk` |

Brook's reaction (`bx_messenger_jot_reactions`, a thumb on jot 1) is brought; the reactions test adds the cases left out to a copy. A saved jot is counted.

Conversations (`bx_convos_*`):

| Conversation | What it is | Imported as |
|---|---|---|
| 1 | Brook's to Ada and Cyrus, two replies and a third a moderator holds back (`sys_cmts_ids`, system 10); Ada never opened it, Cyrus has it in the trash | a group; the held reply `held_in_una`; hidden for Cyrus |
| 2 | Ada's to Cyrus, with a file (her ghost of `bx_convos_files`) | direct, the file on its first message |
| 3 | Ada's draft, which she edited: Brook has a row in her folder, drafts | `draft` |
| 4 | Ada's to Dana, who deleted it | Ada's alone |

The tests give Cyrus Ada's password in a copy to sign in as him, and take members out, add messages and remove what UNA removes there.

## Pages and menus

`sys_objects_page` has four of UNA's own pages (home, about, the posts' home, and a market's, whose module una-rs doesn't have: counted) and four the site made in Studio (`module = 'custom'`):

| Page | What it is | Imported as |
|---|---|---|
| 10 `harbour-guide` | layout 2 (the centre, a bar on the right), a meta description; title in English and Russian | `/harbour-guide`, `sidebar_right`, its title under `custom.una.page_10` in each language (Hebrew as English); `meta_not_held` |
| 11 `groups` | una-rs has `/groups` | `uri_taken`, its block `page_not_brought` |
| 12 `old_regatta` | one HTML block | `/old-regatta`; tests delete it in a copy |
| 13 `crew-notes` | for levels 7 and 8 (192) | moderators and admins alone |

The harbour guide's blocks: an HTML block with a script (sanitized, its title in two languages, a line under it, an icon, links under `{url_root}` to the old regatta's page and to About, which lead to theirs here, and one to a feed, which is left and noted `url_root_left`), a lang block in English and Russian (design box 0: no title, background or padding), a raw block (`raw_not_imported`), `bx_posts:browse_popular` (`posts.list`, popular first), `bx_market:browse_featured` (`no_block_kind`, named in the report), an HTML block for members alone hidden on phones, a picture (`image_not_imported`) and the footer menu. On UNA's home page the site added a block (deletable) and switched one of UNA's off; both are counted.

`sys_menu_items` has UNA's Home and About (switched off: counted) in the site menu and a panel item, and the site's own: the harbour guide in the site menu, tide times in the footer (another site, a new window, an SVG icon: `new_window_not_held`, `icon_dropped`), one in the member panel (`no_menu`), one to `groups` (`page_not_brought`), the crew's for moderators and admins, and the old regatta's (`{url_root}page.php?i=old_regatta`).

The words of all of them are filed under `Custom`, and so is `_bx_posts_page_title_home`, worded again in Studio: nothing imported uses it, so it is the one string the report counts. The fixture has no `sys_acl_levels`, so the importer takes UNA's nine installed levels; tests drop the builders' tables, and some of their newer columns, in a copy.
