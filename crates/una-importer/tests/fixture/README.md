# UNA fixture for the importer tests

A small UNA MariaDB database for `tests/import.rs`: `schema.sql` has the tables the importer reads, `seed.sql` has synthetic rows (invented people, text and files, nothing from a real site) for every kind of row it imports, plus some it should skip and explain, and `storage/` has the files of its photos, files and album media.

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
