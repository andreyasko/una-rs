# Upgrading a database

`una migrate` applies the migrations a release adds. This page says how a run connects and waits, how an index is built on a table that is in use, and what to do when a build fails.

## How a run connects

A run opens one connection of its own to `database.direct_url`, or to `database.url` when that isn't set. It needs a session: it holds an advisory lock for as long as it works, and a pooler in transaction mode can't carry one, which is why `database.pgbouncer = true` requires `database.direct_url`.

- **No statement timeout.** `database.statement_timeout_ms` caps a request's statement at 15 seconds. A migration's statement takes as long as it needs.
- **A lock timeout.** A migration that runs in a transaction waits `database.migrate_lock_timeout_ms` (5 seconds by default) for each lock it takes. If traffic holds the table for longer, the migration fails and is rolled back, and `una migrate` exits non-zero having changed nothing in that file. Run it again. Without the timeout, an `ALTER TABLE` waiting behind one slow query makes every later query on that table wait behind it.
- **One run at a time.** A second `una migrate` waits for the first to finish, however long that takes, and then finds nothing to do.

`una serve --migrate` applies migrations the same way before it starts. Both apply the platform's migrations and those of any module outside this repository that the binary lists, in one version order.

## Building an index on a table in use

`CREATE INDEX` stops writes to its table until the index is built. On a table that already holds rows in production, build it concurrently instead, in a migration of its own:

```sql
-- no-transaction
CREATE INDEX CONCURRENTLY IF NOT EXISTS posts_author_created ON posts (author_id, created_at);
```

- `-- no-transaction` is the first line. A concurrent build can't run inside a transaction.
- The file holds one statement. Several statements sent together run as one transaction, and the build refuses.
- `IF NOT EXISTS` is there because the file's bookkeeping row is written after the build. A run that dies between the two builds nothing the second time and records the file.

A file like this runs without the lock timeout. A concurrent build takes no lock that stops reads or writes, and it waits for every transaction that was open when it began; a timeout there would only fail the build. It does wait as long as the oldest open transaction lasts, a backup's included.

`DROP INDEX CONCURRENTLY IF EXISTS` goes in a file of the same form.

## When a concurrent build fails

A build that fails (a unique index over rows that collide, a cancelled run, a lost connection) leaves its index behind, marked invalid. An invalid index answers no queries and still slows every write to its table. The migration isn't recorded.

`una migrate --status` lists invalid indexes, and `una migrate` refuses to run a `-- no-transaction` file while one exists: `IF NOT EXISTS` would take the invalid index for the finished one.

1. Fix the cause if there is one, such as the rows that collide.
2. Drop the index: `DROP INDEX CONCURRENTLY IF EXISTS <name>;`
3. Run `una migrate` again.

## From 0.5: `node_id`

Until 0.5 every process was given a `node_id` of its own by hand. From 0.6 a process takes a free one itself (docs/operations.md, "Node ids"), and `node_id` is optional.

A 0.5 process knows nothing of this: it stamps the id it was configured with and claims nothing. So for the one upgrade that crosses the two releases:

1. Run `una migrate`. It adds `node_claims`.
2. Replace the processes as usual, **leaving each one's `node_id` as it is**. A 0.6 process with `node_id` set takes exactly that id, so each new process replaces the old one that had its number, as before. A process started without `node_id` while 0.5 processes still run could take an id one of them is using.
   - Stop the 0.5 process before the 0.6 one with its number makes ids, and start the new one on the same host. The old process stamped its own clock's milliseconds until it stopped and recorded none of that, so only the new process's clock being later keeps it off them. On another host, wait between the stop and the start for as long as the two hosts' clocks may differ; a new process makes its first id a second after it starts in any case (`database.lost_write_margin_ms`), which covers hosts kept in step by NTP.
   - Each number must belong to one process. A site whose processes shared a `node_id` under 0.5 (every `una.toml` copied from the 0.5 example has `node_id = 0`, and nothing checked) can't do this step: the second 0.6 process to start would wait a minute for the id the first holds and then refuse to start. Give each process a number of its own before replacing them, or take the path below.
   - `una seed` and `una import` ignore `node_id` from 0.6, so they run beside a server that has it set. Don't run them while 0.5 processes are up.
3. When no 0.5 process is left, remove `node_id` (and `UNA_NODE_ID`) from every process's configuration, at any later restart.

A site that can stop for a moment can skip step 2: stop every process, migrate, remove `node_id`, start. With processes on several hosts, the same wait applies between the last stop and the first start as in step 2: as long as the hosts' clocks may differ.

What `una migrate` records is the database's time when it ran: no 0.6 process stamps a millisecond before that. It can't know what 0.5 processes stamp afterwards, which is why the order above matters for this one upgrade and never again. (Only a database on which no process ever started gets rows that start at zero: a new installation, where there is nothing to stay clear of.)

A 0.6 process therefore makes no id until its own host's clock has passed that time. On a host whose clock is behind the database server's it waits for the difference, and when that is more than a start is given (a minute and twice the margin) it refuses to start, saying `this host's clock is … s behind the database server's`. Correct the host's clock and start it again.

Leaving `node_id` set afterwards is safe but slower to recover: a process that was killed is replaced only after its id's reservation has run out, up to 45 seconds and the margin, where one without `node_id` starts at once on another id.

`una.toml` files copied from the 0.5 example have `node_id = 0`. Delete the line: at step 3, or before step 2 on a site where several processes read that file.

## From 0.5: the image's volume

The 0.5 image ran in `/home/nonroot` and the 0.6 one runs in `/var/lib/una`, and `media.local_path` is relative to it. A site that keeps media on a local volume mounts that volume at `/var/lib/una/data` from 0.6, where it was at `/home/nonroot/data` (docs/operations.md, "The image"). Sites on S3 have nothing to do.

## From 0.6: catalogs in other languages

0.6.0 had no table of languages: a site served every language some compiled-in module shipped a catalog for, and the platform's modules shipped English alone. From 0.7 languages are rows (`i18n_languages`) beside the catalogs, the server ships a Russian catalog, and a catalog in a language other than English is **offered** to a site, not served by it, until the site takes the language.

What a site sees on upgrading depends on what it runs:

- **The platform's modules only, on 0.6.0.** Nothing changes for members. Studio → Languages lists Русский as built in and off. Nobody is served it: `GET /i18n` doesn't list it and `GET /i18n/ru` is 404.
- **A site with modules of its own that ship a catalog in another language, on 0.6.0** ([modules-outside-the-tree.md](modules-outside-the-tree.md)). 0.6.0 served that language; 0.7 offers it. Until an admin switches it on or makes it the default, `GET /i18n/{locale}` for it is 404, the switcher doesn't list it, and accounts whose `locale` is that language are worded in the site's default (their choice is kept and answers again once the language is on). Switch each such language on after upgrading: Studio → Languages, or `PATCH /admin/i18n/languages/{locale}` with `enabled: true`. No migration does it, because the migration can't know which catalogs a binary has.
- **A site running a build of main from after languages became rows (after 0.6.0), which added Russian itself.** It keeps Russian as it has it: its row says whether it is served, and its name, direction and place in the list. What changes:
  - Messages the site worded itself stay and still win. Every key it had not worded read in English and now reads in Russian, from the catalog. Read the site in Russian once after upgrading: `GET /admin/i18n/keys?locale=ru&state=overridden` lists the site's own wording, to compare with the catalog's (`builtin` in each entry) and delete where the catalog's is better.
  - Russian is a built-in language now: it is switched off, not deleted (`DELETE /admin/i18n/languages/ru` answers `409 language_builtin`), and its row no longer counts towards the 50 languages a site may add.

How a site takes an offered language:

- **Serve it**: switch it on in Studio → Languages, or `PATCH /admin/i18n/languages/ru` with `enabled: true`.
- **Make it the default**: `PUT /admin/settings/site` with `default_locale: "ru"` switches it on in the same write, and it stays on when the default later moves elsewhere.
- **Prepare it first**: `PATCH` with `enabled: false` (or a change of its name) takes it switched off. The field and list editors then have a column for it, so its labels can be written before anyone is served it.
- **`una import`** gives Russian its row, switched on, when UNA has it enabled: an imported Russian site serves Russian. A label of a profile field or a list that UNA words exactly as the catalog does is not stored (the report counts it as `built_in`); any other is stored and wins over the catalog.

Putting the languages in order doesn't take an offered one: it stays after the site's own, with no row. A language that is switched off was decided about, and stays off whatever the default or an import says. A `default_locale` written straight into the `settings` table for a language that has no row is still honoured (the language is served while it is the default), and the next `una import` or settings write through the API gives it its row.

Emails and pushes follow the same rule as pages: a member whose account says `ru` is written to in Russian once the site serves it, and in the site's default language until then.

## From 0.6: the files of an imported site

`una import` now also brings the pictures and covers of profiles and the covers and attachments of posts, discussions and timeline posts ([parity/EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#files)). A site imported by 0.6 gets them on its next run with `--files`, incremental or full: the posts, discussions and timeline posts already imported are gone over once for their files. 0.6 imported a timeline post that was only photos with UNA's own sentence about it ("{profile_name} added a post") for a text: when its photos arrive the sentence is removed, unless the text was changed here since. A post of a poll alone has the same sentence until a run with `--full`, which words every timeline post as UNA has it; one of a link alone keeps it. Where a member has since put up a picture of their own, or attached a file to an imported post, theirs stays and UNA's isn't brought (`changed_here` in the report). A file larger than `[media] max_upload_mb` is left out now (`too_large`), of photos, videos and files too; raise the limit and run with `--full` to bring it. `--files` must be UNA's whole `storage/` directory: anything else, or one that lacks the directory of a local storage UNA has files in, stops the run before it imports; a storage UNA keeps in S3 isn't read, and its files are counted `not_local_storage`. An imported item deleted in una-rs now stays deleted when UNA changes its copy or the run is `--full` (0.6 brought it back).

## From 0.6: what members did, on an imported site

`una import` now also brings the comments of timeline posts, likes, reactions and votes on everything (comments too), favorites, groups' bans, mutes and open reports, and remembers the follows and friendships it brings ([parity/EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#marks)). A site imported by 0.6 gets them on its next run, incremental or full.

- **Reactions, follows and friendships are read again once.** 0.6 brought the reactions of posts, discussions, photos, videos, files and albums, and follows and friendships, and remembered nothing about them. The first run of this version reads those tables from the start and remembers each row that is still as UNA has it (the same kind and UNA's date), without writing it; from then on it follows UNA, and `--full` takes it back when UNA does. One that differs from UNA's row is taken for the member's own and left as it is, counted `changed_in_una_rs`: a reaction a member changed here, or one 0.6 wrote from two rows of UNA's. A row of UNA's without a date (`date = 0`), which 0.6 stamped with the moment of its import, is taken up when una-rs holds the same thing (the same kind of reaction, the same follow), whatever its time, and remembered with that time; only a member who since gave the same mark again here can't be told from it. A reaction a member took back here since 0.6 imported it, or a follow they ended, comes back on that first run, once: nothing recorded that it had been there.
- **`--full` no longer removes follows made here.** 0.6 removed every follow between two imported profiles that UNA didn't have. Now only a follow the importer brought, still as it brought it, goes when UNA drops it; one made here stays, and one ended here stays ended.
- **A like joins a reaction.** UNA's likes arrive as the reaction `like`. A member who gave an item both keeps the reaction, so the item's count is the people who marked it.
- **Bans hold.** Someone banned from a group, in UNA or here, is no longer made a member again by UNA's list of members. Bans and mutes are read whole on every run: one placed in UNA holds after the next run of any kind, and one lifted there is lifted by it. A ban row whose first party is a person does nothing in UNA and isn't brought (`not_enforced_in_una`).
- **Comments UNA's moderators hold back or hid** arrive held back or rejected. The comments 0.6 imported came approved whatever UNA said: the first run with `--full` holds back those UNA holds, where no moderator here has decided about them, and later full runs do the same for comments UNA's moderators hide afterwards. The importer never shows a comment that is held here: one UNA approves later waits for a moderator here.
- **The record of marks.** For each mark the importer wrote, `import_ids` holds a row under the kind's name (`reaction`, `vote`, `favorite`, `follow`, `friend`, `friend_request`, `mute`, `group_ban`), about 170 bytes with its index entries: a site with a million reactions keeps some 170 MB of them. They are what lets a later run tell UNA's mark from a member's own. When UNA is switched off for good and no run will follow, they can be deleted: `DELETE FROM import_ids WHERE entity IN ('reaction', 'vote', 'favorite', 'follow', 'friend', 'friend_request', 'mute', 'group_ban')`. Later runs would bring only what is new, and a run with `--full` would read every mark again and remember the ones still as UNA has them.
- **Events and private messages.** `una import` now brings UNA's events and the private messages of its messenger and conversations modules ([parity/EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#events)). A site imported before gets them on its next run of any kind; nothing it imported before changes, except that a repost of an event now arrives, and the event's timeline event is no longer counted among other modules' events. Messages are remembered like marks, a row of `import_ids` per message (`jot`, `convo_message`), which can be deleted with the others once UNA is switched off for good: `DELETE FROM import_ids WHERE entity IN ('jot', 'convo_message', 'event_rsvp')`. A talk's members are read again on every run, so someone who leaves a talk in UNA leaves it here on the next run. Timeline posts on someone's timeline are now never wider than that profile (`owner_profile_narrowed`), and those on an event's timeline their author's alone: those imported before keep the audience they came with until a run with `--full`, which reads every timeline post again.
- **Ids.** Timeline comments, reports, events, their comments and activities, talks, conversations and their messages get their ids from a part of the import's id space that was unused ([`crates/una-importer/src/map.rs`](../crates/una-importer/src/map.rs)); the ids of everything imported before are what they were.
- **The site's pages and menu items.** `una import` now brings the pages a site made in UNA's Studio and the items it added to the menus una-rs has ([parity/EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#pages-and-menus)). A site imported before gets them on its next run of any kind. They are written beside what the site has: a page whose path una-rs or an admin already uses isn't brought (`uri_taken`), and the shipped menu items aren't changed or moved, the site's going after them. The titles UNA words differently in two languages get keys of the site's own, `custom.una.page_<id>`, `custom.una.block_<id>` and `custom.una.menu_<id>`, in `i18n_messages`. Saving an imported page in Studio with a change, or changing an imported item, makes it the admin's: later runs leave it, and `--full` no longer removes it when UNA drops it. A menu save that only moves items leaves them the importer's. Studio now refuses a page at a path the app or the server answers itself (`reserved_uri`: `/api`, `/admin`, `/media`, `/images`, `/realtime`, the health paths, `/messenger`, `/oauth`, `/logout` and NEO's own routes); no shipped page has one, but a site that made one has to move it before saving it again.

## From 0.6: items for specific friends and levels

Items may now be for people their author picks: the audience `selected` ([api-shared.md](api-shared.md#selected-audiences)). The migrations add the value to the `audience` type in a file of its own; then, one table per file, `content.selected_roles` (a constant default, so `content` isn't rewritten) with its checks, the table of picked profiles (`content_picks`, new and empty) and a trigger that takes a deleted role out of items; a partial GIN index on `content.selected_roles`, built concurrently in a file of its own, holding only items with picked roles; checks on `profiles`, `field_defs` and `profile_field_values` that none says `selected`; and `import_picks`. Each check is added `NOT VALID` and validated in the next file, under a lock reads and writes go through. Nothing existing changes audience.

- **Clients.** `Audience` answers may now say `selected`. A client that decodes enums strictly (generated Swift and Kotlin) must be regenerated before such items exist on the site.
- **An imported site.** UNA's "Specific friends" (6) and "Specific membership levels" (9) arrive as `selected` with UNA's picks, never wider: people imported and still the author's friends here, and levels that have a role here, without UNA's standard level, which is `member` here and can't be picked (`picks_narrowed` counts an item that lost some; one with none left stays private, `privacy_made_private`). Items an earlier version imported as private for want of picks get them on the next run that reads them: incremental runs read only items UNA changed since, so run once with `--full` to bring them all. An item whose audience or picks a member changed here since this version wrote them keeps the member's (`audience_changed_in_una_rs`). UNA's relations ("Relations", "Specific relationships", 7 and 8) and its custom group (99), which UNA itself shows to nobody but the author and admins, stay private, as before.

## From 0.6: Studio roles and owners

Studio is opened by Studio roles of accounts now, not by the member role
`admin` ([access-model.md](access-model.md#studio-roles-per-account)). The
migration (`20261121000271_acl_studio_roles.sql`, small tables of its own)
makes every account that holds `admin` an `owner`, for as long as its
admin role lasts, so nobody loses Studio, and gives the built-in
`operator` UNA's operator's seven categories. Where every admin's role
has an end date, the active admin whose role lasts longest becomes an
owner with none, as a site keeps a permanent owner; the others keep
their dates.

- **`admin.manage` is gone.** Overrides a site had for it are deleted; a
  client that showed Studio by it reads the `studio.*` permissions of `GET
  /me` instead (the Next Studio does). A member role the site had given
  `admin.manage` (moderators running Studio, say) becomes a Studio role of
  the same key holding every part of Studio, and each account granted the
  member role holds it until their member role ends, so its holders keep
  Studio. An override on a role given by standing rather than granted
  (`member`, `unconfirmed`) has nobody to carry it to: give its people a
  Studio role after upgrading.
- **Settings by part of Studio.** Each settings group opens to the part of
  Studio its app belongs to as well as to `studio.configuration`: the
  designer's (`splash`, `branding`, `forms`) and the site's default
  language to `studio.appearance`, content modules' to `studio.content`,
  timeline's and invitations' to `studio.extensions`. `GET /admin/settings`
  lists the groups the viewer's parts open, and `studio` to owners only.
  The posts' and discussions' category routes open to `studio.content` as
  well as to their member permission, so an owner manages categories.
- **The two-factor switch moved.** The settings group `admin` is `studio`,
  with its stored value; it stays on by default, and only owners change it.
- **An owner stays.** An owner can't lose the role, be given an end date
  or delete their account (`409 last_owner`) unless another active owner
  holds the role with no end date, through the API, the CLI and the
  importer, so the last owner never runs out. Owners are emailed when an
  owner is added, goes, or is given an end date. With no owner reachable,
  `una admin grant-studio-role <email> owner` makes one.
- **Operators of an imported site.** The next run of `una import` gives
  UNA's Studio roles: Master is `owner`, UNA's operator role `operator`, a
  role a site made in UNA one of its name, with the parts of Studio their
  actions name; an operator with no Studio role gets none
  (`operator_without_studio_role`).

## From 0.6: member roles on profiles

Member roles belong to person and organization profiles now
([access-model.md](access-model.md#member-roles-per-profile)), as UNA's
membership levels do: a request acts with its active profile's roles and
its account's own. The migration (`20261121000320_acl_profile_roles.sql`)
adds `profile_roles` and moves the rows of `account_roles`, in one
transaction that writes those two small tables, `roles` (one row added,
and the positions from `member` on moved one down) and the importer's
records of roles in `import_ids`. Until it commits, which is as long as
copying the roles takes, it holds back writes to `profiles` (it adds
triggers there: a profile moved to another account takes its roles along
and drops the sessions of both accounts), to `accounts` and to `roles`,
which the new table's foreign keys lock: any write to an account, such as
the updates of `accounts.active_at` that old nodes make in a rolling
upgrade, waits for it, or it gives up at `database.migrate_lock_timeout_ms`
waiting for one. Reads, and rows that only refer to an account, don't
wait.
Run it when the site is quiet:

- **Every role but `admin` goes to each person and organization profile
  of its account**, whatever the profile's status, with its `granted_by`,
  `granted_at` and end as they were, and leaves the account. So each
  profile acts with the roles the account had, as before; a profile made
  later starts with none, as in UNA. An account with no person or
  organization profile keeps its rows as its own. Groups get nothing:
  they keep roles of their own. A role with an end date is reminded about
  once, as before: the copy on the account's oldest profile keeps the
  reminder as it was and the others count as reminded, so the email names
  that profile.
- **`admin` stays the account's.** It came from `una admin grant-role` or
  from UNA's Master, which are the account's; the account holds it
  whichever profile it acts as, and the last-admin guard counts it, and
  any profile's, for the account.
- **A role given to one profile no longer reaches the others.** After
  upgrading, take from a profile what it shouldn't have
  (`DELETE /admin/accounts/{id}/roles/{role}?profile={profile}`, or `una
  admin revoke-role <email> <role> --profile <handle>`); give a role to
  the account itself (no `profile`) for it to hold on every profile.
  Taking a role without naming a profile takes it from the account and
  every profile of it, as before the upgrade, so a runbook's `una admin
  revoke-role <email> moderator` still demotes; `--account-only` (or
  `account_only=true`) takes only the account's own grant.
- **The role `account`** is added, given by standing (UNA's level 2): an
  account acting as no profile holds it in place of `member`. The
  migration stops, saying so, on a site that made a role of that key:
  rename it first. Two more files add and validate a check that `account`
  can't be picked for an item's audience; it takes `content`'s lock only
  for a moment, as the picks' checks did.
- **Imported roles follow UNA per profile.** A role the importer gave an
  account goes only to that account's imported profiles, never to one made
  in una-rs, and its record moves with it (`import_ids` entity
  `profile_role`, the `granted_at` of the rows copied there), so the next
  run follows UNA's level on each profile: a plain run keeps the copies on
  profiles UNA gives no level to, and a run with `--full` takes them away
  there (`removed` under `profile_role`). **Run `una import --full` once
  after upgrading** an imported site, so that each profile holds what UNA
  gives it and no more. An account with no imported profile keeps the row
  and its record (`account_role`), which `--full` takes away. UNA's Master
  stays `admin` of the account (`account_role`).
- **Quotas stay per account.** Uses are counted against the account
  whichever profile acts, so a second profile doesn't double a quota;
  the quota's size is the acting profile's roles' and the account's.

## From 0.6: roles of an imported site

`una import` no longer gives more than UNA gave ([parity/EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#roles)): only an operator with Studio's Master role becomes `admin` (on a UNA without Studio roles, every operator, as there), UNA's level 8 (*Administrator*, staff among members with no Studio) becomes `moderator`, level 6 suspends that profile rather than the account, and a level counts as UNA counts it: begun, not ended, on an active profile of a confirmed account.

- **What 0.6 granted stays until an admin takes it.** 0.6 made level 8 and every operator `admin` and suspended the whole account of a suspended profile, and didn't remember which roles it gave. Those rows aren't the importer's now: it neither changes their end nor removes them, whatever UNA does, so a premium role 0.6 brought no longer follows UNA's renewals. The report counts the `admin` rows UNA doesn't make Master (`admin_wider_than_una` under `account_role`) and the operators without Master (`operator_without_master`); an admin takes away what UNA didn't give (`DELETE /admin/accounts/{id}/roles/{role}`, or `una admin revoke-role`), and the next run gives the role again as the importer's where UNA gives it. The next run of any kind suspends the profiles UNA suspends; an account 0.6 suspended for one of its profiles is active again after the next run with `--full`, which reads every account (other runs read those UNA changed).
- **Re-imports take away what UNA took away.** The importer remembers each role row it inserted, with its `granted_at` (`import_ids`, entity `account_role`). A row of its own follows UNA's end, and a run with `--full` removes it when UNA no longer gives it. A row it didn't insert, or one given again here since (by an admin or `una admin grant-role`, which set a new `granted_at`), is never touched. A role someone removed here isn't given again while UNA goes on giving it (`role_removed_in_una_rs`).
- **The last permanent admin stays.** Taking away `admin`, or giving it an end date, is refused when it would leave the site without an active account holding `admin` with no end date (`409 last_admin`), through the API, `una admin revoke-role` and the importer, which also doesn't suspend or delete the site's last admin, or its last permanent one, when UNA locks or loses the account (`last_admin_kept`). Deleting one's own account is refused, as before, for the site's last admin, and now also for its last permanent one while the others' roles have end dates. `admin` can't be switched off (`PATCH /admin/roles/admin`, `422 role_required`).
- **Accounts deleted here stay deleted.** 0.6 rewrote an account deleted here (`POST /me/delete`) from UNA's copy on the next run that read it: active again, with its UNA password and the roles it kept. Now neither it nor its profiles are written again (`deleted_here` under `account` and `profile`). An account an earlier run brought back that way is active now: an admin deletes or suspends it again.
- **`una admin` writes the audit log.** `grant-role` and `revoke-role` record `role.grant` and `role.revoke` with no account and `"by": "cli"`, and take a free node id for it while they run, like `una seed` and `una import`.

## From 0.6: an append-only audit log, and private data behind a reason

The audit log becomes what [access-model.md](access-model.md#the-audit-log)
asks for (A6), and the permissions that reach members' private data need a
stated reason each time (A5).

- **Rows can't be changed or removed early.** The audit migrations are
  `20261121000370` to `20261121000379`, each locking little:
  `..370_acl_audit_drop_account_key` drops the foreign key from
  `admin_audit.account_id` to `accounts` (a record outlives its actor, and
  the key would have rewritten rows), alone in its file because it locks
  `accounts` too, for the catalog change only; `..371` adds the new
  columns (who acted as which profile, whom a row is about, the elevation
  a read was made under); `..372` gives role changes already in the log
  the account they name as their subject, with row locks on those rows
  only; `..373_acl_audit_append_only` adds the trigger that refuses every
  `UPDATE`, every `TRUNCATE` and the `DELETE` of a row younger than the
  retention, and the retention's history (below); `..374` creates
  `elevations`, whose keys lock `accounts` and `sessions` only while the
  empty table is made; `..375` splits `content.view_any`. Four indexes
  for `listAudit`'s filters are built concurrently, in files of their own
  (`..376` to `..379`).
- **A shorter retention waits for the longer one.** `audit.retention_days`
  (400 by default, 30 to 3650) is recorded, with when it was set, in
  `audit_retention_log` by a trigger on `settings` that runs as the
  migrations' role. The retention in force is the longest one set within
  its own number of days: lowering 400 to 30 removes nothing for 400
  days, so neither an owner nor SQL run with the application's credential
  can shorten the log to erase what it recorded last month. A longer one
  holds at once.
- **Retention runs daily** (`acl.prune_audit`, 04:41), in batches of 1,000
  for at most 20 seconds a run, through `audit_prune()`, which reads the
  primary key's range up to the cutoff (ids are time-ordered), so a run
  with nothing to remove reads nothing. The first run after upgrading
  removes what is older than 400 days.
- **The trigger doesn't hold against the tables' owner.** As una-rs runs by
  default, the server and `una migrate` are one role, which owns
  `admin_audit`: it can disable or drop the trigger, replace the
  functions, or write the retention's history, and the compose database's
  role is a superuser. The trigger stops the application's code, SQL typed
  by hand and old servers. A site that wants the database's privileges to
  hold too runs the application as a role that owns none of the tables
  and functions, keeps the migrations' role as their owner, and gives the
  application's role, after migrating:

  ```sql
  REVOKE UPDATE, DELETE, TRUNCATE ON admin_audit FROM una_app;
  GRANT SELECT, INSERT ON admin_audit TO una_app;
  REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON audit_retention_log FROM una_app;
  GRANT SELECT ON audit_retention_log TO una_app;
  REVOKE EXECUTE ON FUNCTION audit_prune(integer) FROM PUBLIC;
  GRANT EXECUTE ON FUNCTION audit_prune(integer) TO una_app;
  ```

  `audit_prune()` and the trigger that writes `audit_retention_log` are
  `SECURITY DEFINER` with a fixed `search_path`: they run as their owner,
  the migrations' role, so the retention job keeps working and a change of
  the setting is still recorded, while the application's role can neither
  remove a row the retention keeps nor rewrite when a retention was set.
  It can still change `settings` (owners change the retention there), and
  so lengthen it at once, or shorten it, which holds only once the longer
  one has passed. (The application's role needs its usual rights on every
  other table; `una migrate` runs as the owner.)
- **Sensitive permissions have no holders by default.** `messages.moderate`
  (reading conversations one isn't in), `fields.view_hidden` (profile field
  values hidden from the viewer), `content.view_picks` (whom an item's
  author picked) and the new `content.view_private` (an item whose audience
  leaves the viewer out) are declared sensitive: moderators and admins no
  longer hold them, and an override a site had for one stays. A holder
  opens one on a session with a reason (`POST /me/elevations`, after a
  recent `POST /me/confirm`) for `elevation.minutes` (15), and each item
  read under it is audited with the reason. Giving one to a role emails
  every owner. After upgrading, give them on purpose to the roles that
  need them: `PUT /admin/roles/{role}/permissions/{permission}` with
  `{"allowed": true}`.
- **`content.view_any` is split.** What it gave by default, opening a
  waiting, rejected or scheduled item by id, is `content.view_unpublished`
  (moderators and admins), and a site's overrides of `content.view_any`
  move to it. Seeing past an item's audience is `content.view_private`,
  above. Lists no longer show staff anything their audience doesn't (the
  visibility predicate has no staff clause): moderators find held items in
  `listPendingContent`, and read what was reported to them by id while the
  report is open, each read audited (`report.read`).
- **Owners' settings.** The new settings groups `audit` (retention) and
  `elevation` (the window and an optional list of reasons) are listed to
  and changed by owners only, as `studio` is.
- **Sensitive grants are owners'.** Giving a sensitive permission to a
  role (`setGrant` with `"allowed": true`) and creating a role that
  copies one (`createRole` with `copy_from`) are owners' alone
  (`403 owners_only`); taking one away isn't. A sensitive permission is
  never given to `guest`, `account`, `unconfirmed`, `pending`,
  `suspended` or `member` (`422`, `sensitive_role`). A copy is recorded
  with `sensitive_copied` in `role.create` and mailed to the owners, as a
  grant is. Giving someone a role that holds a sensitive permission
  (`grantRole`) is owners' alone too, recorded with `sensitive` in
  `role.grant` and mailed to every owner with the new holder's name: a
  community manager who assigns roles keeps assigning the others.
- **Addresses are masked in Studio's accounts.** `listAccounts` shows
  other accounts' email addresses as `b***@e***.com` (`email_shown:
  false`). Staff who need whole addresses (support answering a member who
  wrote from another address, say) need an owner to give their role the
  new sensitive `identity.accounts.view_email`, and open it with a reason;
  each account on a page they read then is recorded. Searching for an
  address still finds its account and shows it whole, and is recorded as
  a lookup of that account (`account.lookup`), which its owner's data
  access query shows.
- **Profiles' audiences bind staff.** Editing any profile
  (`identity.profiles.edit_any`) no longer lets moderators and admins see
  a profile its `visible_to` or a block keeps from them. The new sensitive
  `identity.profiles.view_restricted` does, under an elevation, each read
  recorded (`elevation.read`, `read: profile`, `connections` or
  `profile_info`). Who may start a conversation with whom is unchanged:
  `edit_any` holders still pass `contactable_by`. The edit form of another
  member's profile fills in the values its fields' audiences keep from
  the viewer only under an elevation of `fields.view_hidden`, recorded,
  as `getProfileInfo` does.
- **Staff in groups are recorded, and don't let themselves in.**
  `groups.manage_any` still lets staff act as any group's owner; what they
  do there (`group.invite`, `approve`, `remove`, `ban`, `unban`,
  `set_role`, `transfer`, `invite_link`, `edit`, `delete`) is recorded
  with the group as its subject item, and reading who is in a secret group
  they aren't in, or the requests, invitations and bans of one they don't
  moderate, is `group.members_read`. They can't invite or approve
  themselves (or another profile of their account), or join by a link
  any profile of their account made, or join an open group whose
  visibility or join policy they changed as staff (`403
  staff_self_membership`); any other join of theirs is recorded
  (`group.join`).
- **Taking part is the audience's.** What report access or an elevation
  opens is read, never joined: commenting, reacting, voting, favoriting,
  answering a poll or an event, subscribing to a discussion, reposting,
  counting a view and reporting answer `404` for an item the viewer's own
  audience doesn't show them.
- **For module authors.** `una_admin::audit` (after the commit) is gone:
  audit with `una_admin::audit_in` or `audit_about_in` in the change's
  transaction, `una_social::kind::audit_staff_change_in` for a staff
  change to someone else's item, or `una_acl::Record::write_in`.
  `PermissionSpec` has a required `sensitive` field (`false` unless the
  permission reaches data its owner didn't share). `una_content::visible`
  takes `&AppState` instead of `&Db` (it audits what it opens past an
  audience); a write that takes part in an item calls
  `una_content::visible_to_take_part` (`una_social::item_to_take_part`,
  `kind::visible_to_take_part`) instead. `ViewerCtx.view_any` and the
  `view_any` column of `VIEWER_COLUMNS` are gone (`view_unpublished`,
  `private`, `reports` replace the first). `una_identity::Looker::of` is
  `async` and answers a `Result`; `Looker::signed_in` is the
  conversations' rule. `Acl::create_role_in` answers the sensitive
  permissions it copied. `FormRequest` has a `session`.

## From 0.6: one link to a sign-in provider

An account has one link to a sign-in provider (`[sign_in.providers.<id>]`), held by a unique index on `external_identities (account_id, provider)` that `20261122000412_identity_external_one_per_provider.sql` builds concurrently. Before it, a sign-in that linked someone to an account by a verified email didn't look for a link the account already had to that provider, so an account may hold two. The build then fails and leaves the index invalid, and `una migrate` stops there ("When a concurrent build fails", above).

Look before upgrading, or after the build failed:

```sql
SELECT account_id, provider, array_agg(id ORDER BY last_used_at DESC, id DESC) AS links
FROM external_identities
GROUP BY account_id, provider
HAVING count(*) > 1;
```

Each row is an account with several people of one provider linked to it, the link last signed in through first. Keep that one and delete the others (`DELETE FROM external_identities WHERE id = ANY('{...}')` with the rest of `links`): the person at the provider behind a deleted link no longer signs in to the account, and is told `external_link_required` when they try. If the one to keep isn't clear (two links both in use), ask the account's owner, who can also remove the kept one and link the other from their settings afterwards. Then drop the invalid index, if the build already failed, and run `una migrate` again:

```sql
DROP INDEX CONCURRENTLY IF EXISTS external_identities_account_provider;
```

A site that never ran a build between 21 and 22 November 2026 with a sign-in provider configured has no such rows.

## From 0.6: reports of everything people write

Reports name their subject by type (`reports.subject_type`): items and comments (`content`, what every report was before), people, groups and messages (docs/api-shared.md, "Reports"). Three migrations:

- `20261123000414` adds the column, `content` for every row there is, with its check `NOT VALID`; drops the foreign key from `reports.target_id` to `content`; and adds `reports_forget` triggers to `content`, `profiles` and `messages`, which take a row's reports with it as the key's cascade did. It locks `reports` for a moment, and `content`, `profiles` and `messages` while each trigger is added.
- `20261123000415` builds the unique index on `(subject_type, target_id, reporter_id)` concurrently. It can't fail on its rows: the unique key it replaces already held them one per reporter and item.
- `20261123000416` validates the check, which reads `reports` without stopping writes to it, and then drops that key, which locks it for a moment.

A module outside this repository that installs a reportable type adds `reports_forget('<type>')` to its own table, after DELETE, `REFERENCING OLD TABLE AS old_rows FOR EACH STATEMENT`, so its reports go with its rows.

## From 0.6: a profile's address names its type

A person's page is `/people/{id}` and an organization's `/organizations/{id}`, each section a path under it (`/people/{id}/followers`); `/profiles/{id}` and `?section=` answer a `301` to them (docs/web-member-profiles.md, "Types of profile and their addresses"). `20261123000417_layout_typed_profile_pages.sql` moves the starting site's profile page (page 9, while it is at `/profiles/{id}`) to `/people/{id}` and adds `/organizations/{id}` as a copy of it, the blocks a site added to it included. Nothing else needs doing, except:

- **A site that sets `[web] member_routes`** in its `una.toml` lists the new paths in place of `/profiles/{id}`: `/people/{id}`, `/people/{id}/about`, `/people/{id}/content`, `/people/{id}/followers`, `/people/{id}/following`, `/people/{id}/friends`, and the same six under `/organizations/{id}` (`una.example.toml` has the list). Left as it was, a member on a profile's page is sent to `neo_url`, or told the page isn't here yet. A site that doesn't set it gets the new default.
- **A site whose profile page isn't at `/profiles/{id}`** (moved in Studio) keeps it where it is, and gets no organizations' page: add `/people/{id}` and `/organizations/{id}` pages in Studio, or the profiles' pages answer "not found" at their new addresses.
- **A site that composed its organizations' page apart** (a page at `/organizations/{id}` already) keeps it, and page 9 still moves.
- **Links a site wrote by hand** to `/profiles/{id}` (menus, text pages) keep working through the redirect; change them to the new paths to save browsers the extra request.

## From 0.6: row actions

Lists' rows carry the actions their row menu offers (docs/web-frame.md, "Row actions"). Two migrations, neither of which needs anything done:

- `20261123000418` adds `kind` and `subject` to `menus`, which locks it for a moment, and adds the action menus `profile_row` (Follow) and `group_row` (Join). A site that already has a menu of either name keeps it as it was, with nothing seeded in it; saving it makes it an action menu (`putMenu`), which refuses any item that isn't a row action, so take those out first.
- `20261123000419` creates `dismissed_profiles`, for Dismiss.

## From 0.6: settings' security changes (S1)

Three migrations, none of which needs anything done:

- `20261124000700` adds `accounts.pending_email` and
  `pending_email_until`, the address an account asked to change to, and a
  check that both are set or neither, unvalidated: it locks `accounts`
  for a moment and reads none of it.
- `20261124000701` validates that check, reading `accounts` under a lock
  that lets reads and writes through.
- `20261124000702` adds `sessions.oauth_client`, which locks `sessions`
  for a moment. Sessions an OAuth client's token started before it name
  no client.

What changes for members and clients (docs/api-changelog.md,
"0.7.0"):

- **Turning two-factor on asks for a confirmation.** A client that turns
  it on without `POST /me/confirm` first is answered `403
  confirmation_required` (NEO's Studio Security page among them, until it
  confirms the way its admin changes do). Nothing in the database changes
  for accounts that have two-factor on.
- **A new address waits.** An account whose address is confirmed keeps it
  until the link mailed to the new one is opened; links mailed before the
  upgrade for a change already made still confirm that address as
  before.
- **More mail.** Two-factor, password and address changes are mailed to
  the account (docs/operations.md, "Security mail and limits").
- **Settings' addresses stay where they were.** The default `[web]
  member_routes` still holds only `/settings/notifications` of them;
  stage 4k adds the rest. A guest on `/settings/notifications` is now sent
  to sign in first. The mails' links to `/settings/security` reach NEO
  (`neo_url`) or the app's "Not here yet" until then.

## From 0.6: muted and hidden lists, default audiences, deleting profiles

Settings' server slice S2 (docs/web-member-settings.md, gaps 8 to 12). Six migrations, none of which needs anything done:

- `20261124000800` and `20261124000801` build `mutes_muter_time` and `dismissed_profiles_profile_time` concurrently, for `GET /me/mutes` and `GET /me/dismissed`. They can't fail on their rows; a build that died is dropped and built again as "When a concurrent build fails" says.
- `20261124000802` creates `content_defaults`, each profile's default audience for new items. A profile without a row keeps `public`, what a write with no `audience` got before.
- `20261124000803` adds `comments.erased_at` and replaces the check on `comments.body` with one that lets a placeholder's body be empty, `NOT VALID`, locking `comments` for a moment; `20261124000804` validates it, reading the table without stopping writes to it. Every comment there has a body, so it passes.

- `20261124000805` adds a trigger on `media`: an upload whose item is deleted for good (the foreign key's `SET NULL`) expires at once, and `media.prune_uploads` deletes it with its stored files within a quarter of an hour. Uploads orphaned before it (by groups deleted earlier) keep no expiry and are left as they are: an upload with neither item nor expiry is also a profile's picture or a message's, which nothing tells apart from them.

A profile its owner deleted is `deleted` in `profiles`, as a group being deleted is, and stays so, its handle refused to others: what it wrote stays under it unless it was erased. An account deleted after this release also leaves profiles it deleted before as `deleted`, not `suspended`.

**A change of behaviour for account deletion.** Deleting an account kept its profiles' follows, friendships, requests, mutes, blocks and memberships, so others' counts went on including them. From this release every profile that goes, alone or with its account, has them dropped (`graph.forget_profile`, `groups.forget_member`), the others' counts with them, and an account's deletion also erases what its profiles marked: reactions, votes, poll votes, favorites, reactions to and saves of messages. Accounts deleted before kept theirs until `identity.erase_earlier` ("what is left of a deleted account", below).

Erasing what a profile marked and wrote runs as the jobs `social.erase_profile` and `messages.erase_profile`, a minute at a time, each queueing the rest; on a site with workers they need nothing else.

## From 0.6: members' data exports (S3)

Settings' server slice S3, "Download your data" (docs/web-member-settings.md, "S3 as built"; docs/operations.md, "Members' data exports"). One migration, which needs nothing done:

- `20261125000300` creates the type `export_state` and the table `exports`, empty, with its indexes (no table of the site's is touched).

What to look at before upgrading:

- **A new `[export]` section** in `una.toml`, every key with a default (`keep_days = 7`, `link_ttl_secs = 600`, `max_files_mb = 10240`, `work_dir` unset). A server refuses to start with a `keep_days` outside 1 to 90 or a `link_ttl_secs` outside 30 to 86400.
- **Room for the archives.** A build writes its zip to `work_dir` (the system's temporary directory by default) before storing it, as large as the member's uploads up to `max_files_mb`, and keeps the stored copy under `exports/` in media's storage for `keep_days`. A site whose `/tmp` is small, or in memory, sets `work_dir`.
- **A heavy job.** `export.build` runs as video transcodes do, within `worker.heavy_concurrency`; a site with no worker builds none (the member's export stays "being prepared" and is marked failed after a day).
- **The web app** offers it on Your data; NEO doesn't yet. Nothing changes for an account until it asks.

## From 0.6: what is left of a deleted account

Deleting an account or a profile left its name, handle and about text on its profile's row, and rows of its own in several tables. From this release they are erased (docs/access-model.md, "What is left of someone who deletes their account"). Six migrations, none of which needs anything done:

- `20261224000135` adds `erased_at` to `accounts` and `profiles` (no default: no rewrite), the table `retired_handles`, and triggers on both. It holds back writes to `accounts` and `profiles` for that moment.
- `20261224000136` to `20261224000140` build an index each on `accounts`, `profiles`, `invites` and `invite_requests`, concurrently; a build that died is dropped and built again as "When a concurrent build fails" says.

**Accounts and profiles deleted before are erased too, and it can't be undone.** `identity.erase_earlier` starts within the hour after the upgrade, a hundred at a time, and publishes `identity.profile_deleted` for each profile again, so every module's clean-up runs for them: their names, handles, about texts, agent chats, notifications, preferences and roles go, and for accounts so do the follows, friendships, memberships, reactions and votes that a deletion before 0.7 left. What they wrote stays. A site that has to look something up in them does it before upgrading.

- **A module outside this repository** that subscribes to `identity.profile_deleted` hears of those profiles as well, and must stand hearing of one twice, as any subscriber. One that keeps rows by account can subscribe to `identity.account_deleted`. Its own columns that refer to a person are declared to `guardrails::erasure_is_declared` (docs/modules-outside-the-tree.md).
- **The name a deleted profile is shown under** is the message `identity.deleted_profile` in the site's language. It is written on the row as it is erased: reword it in Studio before upgrading if "Deleted profile" isn't what the site wants to say.
- **An address of an account deleted before** through una-rs is no longer known, so requests for an invitation that name it can't be matched and stay; only the request behind the invitation it joined by goes.

## From 0.6: idempotency keys per account

`Idempotency-Key` records belong to the account now and are kept a week, not a day per session, so the web app's outbox can send a write again by itself after a new sign-in or days later and have it done once (docs/operations.md, "Idempotency keys"; api-changelog.md). One migration, which needs nothing done:

- `20261201000150` adds `profile_id` to `idempotency_keys` (a column with no default: no rewrite), a trigger on `accounts` that deletes an account's kept answers when it is marked deleted (creating it waits for writes to `accounts` in progress and holds back new ones for that moment), and moves the records kept now, a day's at most, from the sessions that made them to those sessions' accounts, in one statement that writes only that table (row locks, no table lock beyond what an `UPDATE` takes), so a write sent again across the upgrade is still answered once. Where one account used one key in two sessions the newer record stays. Records of sessions already gone stay as they were, are never replayed, and go with the prune.

What to look at before upgrading:

- **A new key**, `http.idempotency_key_days = 7`. A server refuses to start with less than 7 or more than 365.
- **The table grows** to about a week of keyed writes instead of a day's. Look at `pg_total_relation_size('idempotency_keys')` before and a week after.
- **In a rolling upgrade** servers of the last release still record keys by session until they stop; a write one of them answered and a new one is sent again runs again, as it would have after a new sign-in. A record an old server is storing an answer for while the migration moves it is left pending and taken over a minute later.

## From 0.6: `/` is a page per audience

Guests opening `/` get the landing at `/home`, and members the page Studio names for them, their dashboard by default (docs/web-frame.md, "The root page"). `20261217000115_layout_home_pages.sql` moves the starting site's feed home (page 1, while it is at `/`) to `/feed`, adds the `/home` landing with an Intro block worded from the site's splash, moves the sign-in form block there, adds a Feed item after Home in the rail's and the phone bar's menus, and turns the web splash off where it was on. Nothing else needs doing, except:

- **A site that wants members to keep the feed at `/`** sets it in Studio (Structure, Navigation, "Page at /": Feed), or `member_home = "/feed"` in the `navigation` settings.
- **A site that sets `[web] member_routes`** in its `una.toml` adds `/home`, `/feed` and `/dashboard` (`una.example.toml` has the list). Left as it was, a member opening one of them is sent to `neo_url`, or told the page isn't here yet.
- **A site whose page at `/` isn't page 1, or that composed its own** keeps it: a page at `/` is answered to everyone, as before, and the per-audience homes apply only once no page has that address.

## From 0.6: a module list is checked at startup

A site's binary whose module list is wrong refuses to start and names the module, where 0.6 could start and fail on the first request that needed what was missing. It concerns a binary that lists the platform's modules by hand; no database is touched and no migration belongs to it.

- **A list built with `standard_modules()`, `platform_modules()` or `ModuleSet`** has the platform's modules in an order that passes, and a module added after them (`ModuleSet::with`) comes after everything of the platform's it can read. Such a module can still be refused: for a route it shares with another module, and, once it declares what it reads (below), for an extension nothing registers, one of an optional module it doesn't depend on, or one of another module of the site's listed after it. Unchanged from 0.6 it declares nothing, so of these checks only the one on routes can refuse it.
- **A list written by hand** can be refused for the platform's own modules, which now declare what they read. Start it with `platform_modules()` instead, or follow that function's order. A list that lacks a module nothing else needs isn't refused: `fields`, `export`, `types` and `web` are new since 0.6, and one written before them runs without them.

Every fault of a list is in one error, `invalid module registry: ` and then the messages, separated by `; `:

- ``module `layout` requires extension `una_social::kind::Paths`, which no module registers``: add the module that registers it. The type's path starts with its crate, here `una-social`, the module `social`.
- ``module `layout` requires extension `una_social::kind::Paths`, so it must be listed after `social`, which registers it``: move the first module below the second. 0.6 already refused a module listed before one its `depends_on` names; this one holds for what it reads, named there or not.
- ``module `shop` requires extension `una_groups::Dependents` of the optional module `groups`, which its `depends_on` doesn't lead to``: add `groups` to `depends_on` in the manifest of `shop`. If `shop` can do without it, read it with `try_ext` and don't declare it.
- ``route GET /hello/greetings of module `shop` is already module `hello`'s``: give one of the two another path or method. If the other module is the platform's, change the site's.
- ``route /hello/greetings/{greeting} of module `shop` is /hello/greetings/{id} of module `hello` with its parameters named differently; name them alike``: use the other module's name for the parameter, in the path and in the handler's `params`.

A server on 0.6 didn't start with two such routes either: the router panicked, without naming the modules. What is new for them is the message, and that a worker refuses too.

**Before deploying,** run the new binary's `routes` (`una routes`, or the site's own binary's). It needs neither a database nor `una.toml`, prints the routes when the list passes, and otherwise prints the error and exits with 1, so a site's CI can run it. Don't take a successful `migrate` for that check: it reads only the modules' migrations, so it applies them and the servers then refuse to start. `serve --migrate` checks the list first and applies nothing when it refuses.

**Declare what a module of the site's own reads,** with `r.requires::<T>()` in its `register`, for each `T` it reads with `Ext<T>` or `state.ext::<T>()` (docs/modules-outside-the-tree.md, "Extensions it reads"). A read that isn't declared is not found at startup: when nothing registers `T`, the request that reads it is still answered with a 500.

## From 0.6: tabs on a profile's page, and an event's parts

`20261224000134_layout_profile_tabs.sql` creates `profile_tabs` (docs/list-navigation.md, "Tabs on a profile's page") and makes the starting site's pages of a person, an organization, a group and an event the wide ones, 1280 px, where their width is still the seeded `auto`. Nothing else needs doing, except:

- **A site that sets `[web] member_routes`** in its `una.toml` adds `/people/{id}/tabs/{tab}`, `/organizations/{id}/tabs/{tab}`, `/groups/{id}/tabs/{tab}`, `/events/{id}/attendees` and `/events/{id}/comments` (`una.example.toml` has the list). Left as it was, a member opening one of them is sent to `neo_url`, or told the page isn't here yet.
- **A site that wants one of those pages at its old width** sets the page's width in Studio (Structure, Pages and menus).
- **A module outside this repository** that provides contexts implements `ContextProvider::administers`, and a type of profile it declares can no longer have a section called `tabs`; one that members post into says `posted_into()`.

## From 0.6: feature switches are enforced

The feature switches in Studio's settings were told to clients only. Now the
server holds to them: while comments, reactions, uploads or reports are off,
every write of them answers `403 feature_off`, for staff too, from the first
request after the upgrade. Reading, taking back one's own and moderating go
on. Uploads off stops the site's own pictures as well: turn it on to change
the logo. Check that what is off is meant to be off before upgrading:

```sql
SELECT value FROM settings WHERE key = 'feature_switches';
```

Two switches of that group enforced nothing and are gone from it. If the
query shows either as `true`, the server says so in its log as it starts, and
ignores it:

- `invite_only_signup`: **sign-up is open**, as it was. To take only people
  with an invitation, turn on "Invitation only" in Studio's Invitations
  settings (`invite_only` of the group `invites`).
- `member_agents_enabled`: who may chat with the site's agents is the
  permission `agents.chat` of each role, and the agents module turned off
  takes agents away from everyone.

Saving the feature switches drops the old values. Sending either as `true` to
`updateSettings` or in a configuration revision answers `422` with the field's
code `moved`; a draft revision that turns one on has to be made again, and
rolling back an older revision leaves them out. `GET /configuration/client`
still has both, and they now say what holds: whether an account needs an
invitation, and whether the agents module is on and agents aren't stopped.

## From 0.6: connections that ask nothing are closed

A connection could stay open for as long as its client liked without sending
a request. Now it has 30 seconds for the headers of its first
(`http.header_timeout_ms`), 130 seconds after an answer for those of the next
(`http.idle_timeout_ms`), and a process holds 8,192 at most
(`http.max_connections`), open WebSockets aside. The defaults suit nginx, Caddy,
Traefik and AWS's load balancers as they come. Before upgrading:

- **A proxy or load balancer that keeps idle connections to una-rs for two
  minutes or more** (Google's do for ten) needs `http.idle_timeout_ms` above
  its own time, or it now and then sends a request into a connection that is
  just being closed.
- **A process that holds more than 8,192 connections** needs a higher
  `http.max_connections`, and file descriptors (`ulimit -n`) for those and
  `realtime.max_connections` together.
  `una_http_shed_total{reason="connection"}` counts those it refused.

## From 0.6: a job's run stops with its lease

A worker holds each job it runs by a lease (`worker.lease_secs`, 300 seconds by default), which it renews. A run that lost its lease went on beside the one that took the job; now it is stopped, and counted in `una_jobs_total` as `lost`, where it was `ok` or `retry`. Nothing needs doing, except:

- **A site that sets `worker.lease_secs` to 1 or 2** raises it to at least 3: a server refuses to start with less.
- **A module outside this repository** may have a job stopped at any `await`, as when a process ends there. A handler that is idempotent, as every one must be, needs no change.

## From 0.6: a workflow ends with its job

No module in this repository has a workflow, so this is for sites with modules of their own. `20261226000149` adds a column to `workflows`, which says whether a failed one can be brought back.

- **A workflow whose job is dead is `failed`**, where it stayed `running` and kept its unique key. Another can start under that key, and retrying the dead job sets the failed one going again. One that was left `running` by a job that died before the upgrade stays so: retry that job, or cancel the workflow in Studio. The same for one still `waiting` after its `wake_at`: its job is gone, so it no longer times out. Answer what it waits for, or cancel it.
- **Forgetting the queued job of a workflow cancels it.** Code that matches on `una_kernel::jobs::ForgetOne::Deleted` has a field to name, `cancelled_workflow`, and doesn't build until it does.

## From 0.6: the contact form

- `20261226000143` creates `contact_messages`, empty, and adds the page `/contact` with its form, a link to it in the footer after Privacy, and one in the visitors' menu after About. A site that has a page at `/contact` keeps it and gets none of these; a menu that was arranged in Studio, or that links to `/contact` already, is left as it is.
- **Anyone may write to the site from then on**, and until an address is set (Studio's `contact` settings, `email`) it is the first administrator who is mailed. Set the address, or, for a site that wants no form, switch the module `contact` off and take the page and the two links out in Studio: they stay when the module is off, as other modules' do, and the page then shows no form.
- **A site that sets `[web] member_routes`** in its `una.toml` adds `/contact` (`una.example.toml` has the list). Left as it was, a member opening it is sent to `neo_url`, or told the page isn't here yet; guests have it either way.
- **Behind a proxy** set `http.trusted_proxy_hops`: the form takes five messages an hour from an address ([operations.md](operations.md#the-contact-form)).

## From 0.6: a deleted profile's place at events

A profile that is deleted, alone or with its account, no longer keeps its answers to events (`events.forget_attendee`), so an event's count goes down and a full one has a place again. `20261227000153` takes those that profiles deleted before kept, and takes them out of the events' talks, in one transaction, which holds those events' and talks' rows while it runs. Nothing needs doing.

## From 0.6: what comments left behind

- `20261226000147` adds a trigger on `comments`, holding back writes to it for that moment, and a table with one row. A comment that went along with a deleted comment above it, or with an item deleted for good, left its shared row in `content`: its author, its times and the reports of it, which no page showed and erasing its author didn't find. From this release that row goes with the comment.
- **The rows left before are deleted afterwards, and it can't be undone.** `social.sweep_comment_rows` starts within the hour and goes over `content` up to the newest row there was at the upgrade, a thousand at a time and a minute a run, hourly, until it has seen them all; then `comment_rows_sweep` is empty. Reports of such comments leave the moderation queue with them.
- `20261226000148` replaces the function that takes a deleted subject's reports along (`reports_forget`), in the order moderators resolve them. It locks no table.

## From 0.6: what an import counts, and when it stops

- **A run stops on a table it can't read.** 0.6 took some failed reads for an empty table: a run with `--full` could then delete polls, and any run could open a category to everyone or make a group's admins members. Now the run stops, and what it had not come to stays as it was. A table the site doesn't have is still an empty one.
- **Invitations of a UNA before 15 arrive.** 0.6 brought none of them and didn't say so; the next run does.
- **The report has a number for UNA for every kind but pictures inside texts**, so what is lost shows ([cutover.md](cutover.md)). `group_member`, `poll_vote`, `link`, `page_block` and `studio_role` are counted in UNA's tables; roles, Studio grants and profile fields' values, choices and labels are held against what was read. `role_removed_in_una_rs`, `studio_role_not_ours_not_granted` and a field value that is `unreadable` are now under `skipped` in the JSON report, no longer under `notes`.
- **A member who deleted their account here gets no notification choices or Studio roles back.** One they made, or were given, in UNA afterwards was written for the deleted account. The next run brings none (`deleted_in_una_rs`), and removes the choices an earlier one wrote.

## From 0.6: Rust functions that are gone

This is for sites with modules of their own; nothing changes in the database or the API. Two public functions that nothing in una-rs called are removed, and a module that calls one doesn't build until it is changed:

- `una_admin::require_change(state, viewer, PERMISSION)`: call `una_admin::require_admin_change`, which takes the same arguments. For something a site may hand to another role, such as a module's categories, call `una_admin::require_admin_change_any(state, viewer, &[una_admin::permissions::CONTENT, PERMISSION])`, which lets Studio's content staff make the change too and answers the account in `account`; the route's `x-una-permission` then names both.
- `Kernel::cron_entries`: nothing takes its place. A module's test queues the job itself and runs it with `run_pending`.

`una_importer::php::Value::to_map` is gone as well (the importer's Rust API was never promised), and so are four that came after 0.6.0 and were in no release: `una_acl::assign_role_in` (`grant_role_in` with `Grantee::Account`), `una_acl::keep_a_permanent_admin` (`keep_a_permanent_admin_of`), `una_acl::revoke_profile_role` (`take_role_in` with `Grantee::Profile`) and `I18n::is_builtin_key`.

## From 0.6: About, Terms and Privacy for members

- **A site that sets `[web] member_routes`** in its `una.toml` adds `/about`, `/terms` and `/privacy` (`una.example.toml` has the list). Left as it was, a member opening one is sent to `neo_url`, or told the page isn't here yet; guests have them either way. A site that doesn't set the list has nothing to do: signed-in members now read the three pages in the web app, also where `neo_url` is set.

## From 0.6: pictures of deleted profiles

Deleting a profile or an account left its avatar and cover in storage. From this release they expire with it (`media.forget_profile`, docs/access-model.md, "Pictures of who is gone"). `20261228000157_media_deleted_profiles_pictures.sql` does the same for the people and organizations deleted before: it takes the pictures off their rows and gives the uploads nothing else shows an expiry an hour away. The migration deletes no file; `media.prune_uploads` does, on its next runs, so the media store gets as many deletions as there are such pictures. Profiles that are only suspended, and groups, keep theirs.

**In a rolling upgrade** a worker of the last release that is still running hands `identity.profile_deleted` only to the subscribers it knows, so the pictures of a profile deleted between the migration and that worker's stop stay. If someone deleted a profile in that time, run the migration's two statements again once no old worker is left: they find what is left by what the rows say, and change nothing when run once more.

## From 0.6: uploads used in two places

An upload that was both a message's file and a profile's picture, or a picture and a post's attachment, was deleted when the message or the post went, and the profile lost its picture. From `20261228000158_media_held_uploads_stay.sql` on, it stays while anything still shows it (docs/access-model.md, "One upload, several uses"). The migration replaces two trigger functions and the trigger `media_orphaned`, which locks `media` for a moment, and keeps uploads let go this way that `media.prune_uploads` hasn't deleted yet. Pictures lost before can't be brought back.

**In a rolling upgrade** a server or worker of the last release that is still running can still expire a picture when a message with the same upload is deleted. If that may have happened, run the migration's last statement (the `UPDATE`) again once no old one is left, within an hour: it keeps what something still shows, and changes nothing else.

**A module outside this repository** that let go of uploads with `una_media::release` calls `una_media::release_pictures`, after the change that stops naming them. `media_held` doesn't know such a module's own tables: an upload it keeps by id can still go when something else that shows it lets it go.

## From 0.6: deleted items are erased after 30 days

Deleting an item hid it and kept it, with its files, for good. From this release it is erased 30 days after it was deleted (docs/operations.md, "Erasing deleted items"). A site that wants another time, up to 365 days, sets "Keep deleted items for, days" in Studio, Settings, "Reactions and comments".

**Items deleted before the upgrade** have no date: the first run of `social.erase_deleted` gives them its own, so they are kept 30 days from the upgrade, not erased with it. Expect the media store to get many deletions at the end of that time on a site with years of them.

`20261228000159_content_deleted_at.sql` adds a column without a default and a trigger to `content`, which locks the table for a moment; `20261228000160_content_deleted_index.sql` builds its index without locking writes.

**A module outside this repository** whose items hold other items that would be deleted with them, as an album does its photos, says which stay in `ErasureHold::stays_for_parts`. One that keeps something by an item's id has to let the item's row be deleted: a foreign key `ON DELETE CASCADE` or `SET NULL`, as for accounts deleted with their content.

## From 0.6: a site's other names

- **`http.redirect_hosts`** lists names such as `www.example.com` that point at una-rs beside the site's own address; requests to them are redirected there ([operations.md](operations.md#what-answers-what)). It is empty by default, so nothing changes until it is set.

## From 0.6: items behind a gate

`20261230000163_content_gate.sql` adds a column without a default and a check to `content`, which locks the table for a moment, and `20261230000164_content_gate_validate.sql` reads the table once without holding up reads or writes. No item has a gate until a module that uses one makes it, so a site has nothing to do.

**A module outside this repository** passes the state, not its database, to `una_content::check`, `visible_ids`, `seen_by` and `audience_shows`, and gives `Ties` a `gate` (`una_content::Gates::opens`, or `false` for its own kinds). One that asks for items by id, whatever their kind, with `push_visible` uses `push_visible_by_id`.

## From 0.6: threads

`20261230000165_threads_channels_and_messages.sql` and `20261230000166_threads_follows.sql` make the tables of a new module, `threads` ([threads.md](threads.md)), and put two triggers on `content`, which waits for the writes under way and holds up new ones for a moment. No group has a channel until one of its admins makes one, so members see nothing new.

## From 0.6: mail passwords are not sent unencrypted

`una.example.toml` said that `smtp://user:pass@host:587` uses STARTTLS. It didn't: such an address is never encrypted, so the mail server's password and every email crossed the network readable. A server or worker with `mail.transport = "smtp"` now refuses to start on an `smtp://` address that has a user name or password and no `tls=required`, unless its host is `localhost` or a loopback address. `tls=opportunistic` is refused the same way, since it goes on without encryption when it is offered none.

- **Before upgrading, look at `mail.smtp_url`** (or `UNA_MAIL__SMTP_URL`). Write `smtps://user:pass@host:465`, or `smtp://user:pass@host:587?tls=required` for STARTTLS, whichever the mail server takes. Both work with 0.6 too, so the change can be made first.
- **A site that used the old form changes its mail password**: the one it had was sent in the clear.
- **A mail server inside a private network that has a password but no TLS** needs one of the two: TLS on it, or an address without credentials, for a relay that lets una-rs in by its network address.
- An address without credentials, such as a local catcher's (`smtp://localhost:51025`, `smtp://mailpit:1025`), works as before.

## From 0.6: an account for each agent

Studio's agents each have a profile of their own, but shared one account that can't sign in, `services@una.invalid`. What the site decides by account (whose item it is, quotas, storage) it therefore decided for all of them together. From this release an agent has an account of its own, `service-<id>@una.invalid`, and is to another agent what one member is to another. Deleting the agent closes it.

`20261230000162_identity_service_accounts.sql` moves the agents a site has, with their sessions, files and roles, and closes the shared account. What was granted to that account, each of theirs gets. It holds the shared account's row and its agents' while it runs, and does nothing on a site without agents.

- **Each agent has its quotas to itself**, unused at the upgrade, so together agents may do more in an hour than before. Lower the quota of the permission (Studio, Permissions) if the shared one was what held them back.
- **Studio lists and counts an account per agent**, where it had one for all.
- **A new agent is a new account to the spam check**: for its first 3 days, what it writes with more than 2 links waits for a moderator (Studio's `spam` settings, `new_account_days` and `new_account_max_links`). Before, that held only for the first agent of a site. Give the agent's profile a role with `social.skip_spam_check` if it should not.

**In a rolling upgrade** a server of the last release that is still running puts an agent made on it under a shared account again, and doesn't rename or delete the profile of one that was moved. Leave the agents alone until no old server is left; if one was made meanwhile, run the migration's statement again, which moves it and changes nothing else.

**A module outside this repository** that calls `una_identity::create_service_profile` gets the same: an account for each profile, closed by `delete_service_profile`.

## From 0.7: pages for threads

Threads have pages in the web app ([web-member-threads.md](web-member-threads.md)): a group's channels, and `/threads`, where a member reads the threads of all their groups. Members see two new things: a Threads button on the page of each group they belong to, and Threads in the site menu and in the phone bar, after Messages.

- **A site that sets `web.member_routes` itself** adds `/threads`, `/threads/new`, `/threads/{id}`, `/groups/{id}/threads`, `/groups/{id}/threads/{channel}` and `/groups/{id}/threads/{channel}/{message}`. Until it does, members are sent to `neo_url` from them, or told that the page isn't here yet.
- **A site that changed its menus** keeps them as they are, and adds Threads in Studio, Menus, if it wants it. `20261231000170_layout_threads_menu.sql` adds it only to a menu still as it was seeded.
- **Messages has another icon** in those two menus: the square bubble (`message-square`), since the round one is now Threads'. `20261231000171_layout_message_icons.sql` leaves an icon the site chose itself.

`20261231000167_threads_marks.sql` makes the table of what each profile has read, in which whoever follows a thread has read it so far, and puts triggers on the module's own tables. `20261231000168_threads_latest_reply.sql` builds an index without locking writes, and `20261231000169_threads_membership_changes.sql` puts three triggers on `group_members`, which holds up joining and leaving for a moment.

**In a rolling upgrade** what a server or worker of the last release tells followers about doesn't mark the thread unread, and a thread followed there is missing under Following. Both are put right by the next message in the thread, or by following it again.

## From 0.7: workspaces

Everyone on a site, and what they write, is in the site's own workspace ([workspaces.md](workspaces.md)). Others are made only where a site lets people make them (the `workspaces` module's setting `enabled`, off by default), so members see nothing new, and no route answers anything else than before. Fourteen migrations, none of which needs anything done:

- `20270101000172` and `20270101000173` add `workspace_id` to `profiles` and `content`. The default is a constant, so no table is rewritten; each holds up writes to its table for a moment. `20270101000174` puts triggers on the tables that tie people together.
- `20270101000175` and `20270101000176` build two indexes on `profiles`, concurrently. A build that died is dropped and built again as "When a concurrent build fails" says.
- `20270101000177` and `20270101000178` make a handle one profile's in its workspace, not on the whole server. The second builds the key of `retired_handles`, a row for each deleted profile that had a handle, inside its transaction: taking a handle waits for that moment. `20270101000179` reads `profiles` once, and stops no write.
- `20270101000180` and `20270101000181` add the profile status `left` and a role in the workspace, again without rewriting a table. The second adds the system roles `workspace_guest` and `workspace_admin`, and stops if the site has a role of either key: rename it and run the migrations again. `20270101000182` builds an index on `profiles`, concurrently.
- `20270101000183` and `20270101000184` add tables and the triggers that count what a workspace uses. On a site with one workspace those stop at a look at `workspaces`.
- `20270101000185` adds the table of codes mailed to sign in with. Nobody is mailed one until a site switches `sign_in.email_code` on (Studio, Settings, Sign-in).

**A module outside this repository** declares to `guardrails::workspaces_are_declared` which workspace its tables' rows are in, and its routes ask for the viewer's (docs/workspaces.md, "A new table or route"). `una_identity::load_profile` and `load_profile_facing` now take the viewer's place (`viewer.place()`), and `owned_profile_ids` and `create_service_profile` a workspace. A `Gate` that lets in more than the members of a context leaves guests out with `ViewerValues::push_guest`. A module that sends people somewhere on sign-up installs a `SignupPlace`.

## From 0.7: photos are turned upright

Most phones store a portrait photo on its side and say in its EXIF how to turn it. The resized copies were made without reading that, so such a photo showed sideways. From this release the copies of a new upload, and the pictures of new link previews, are upright, and the upload's `width` and `height` are those of the upright picture. Originals are kept and served as they were uploaded, EXIF included.

**Pictures already stored are not changed.** One that shows sideways is put right by uploading it again. No migration and no setting belongs to this.

## From 0.7: avatars and covers no longer send the upload

`GET /api/v1/images/{id}`, which serves avatars, covers and the site's images to anyone, sent the uploaded file itself when no `size` was asked for or its copies weren't made yet, with the EXIF that may say where a photo was taken. From this release it sends re-encoded copies only. No migration and no setting belongs to this, and pictures already stored are covered too.

- **Purge `/api/v1/images/*` from a CDN or a caching proxy after the upgrade.** The files sent before could be kept for a day.
- **An animated logo, avatar or cover shows its first frame** where an address without a `size` used to show it moving, and an opaque PNG is sent as a JPEG.

## From 0.7: words of stored posts

The plain text kept beside a post, which search reads, now has the items of a nested list on lines of their own, and the words around a tag that isn't kept stay apart. **Posts already stored keep theirs** until they are next edited.
