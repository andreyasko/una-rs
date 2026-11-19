# UNA fixture for the importer tests

A small UNA MariaDB database for `tests/import.rs`: `schema.sql` has the tables the importer reads, `seed.sql` has synthetic rows (invented people, text and files, nothing from a real site) for every kind of row it imports, plus some it should skip and explain, and `storage/` has the files of its photos, files and album media, and of its profiles, posts, discussions and timeline posts.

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
