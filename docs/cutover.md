# Moving a UNA site

How a site moves from UNA to una-rs in one go, how to go back, and how a una-rs site is backed up and restored.

**What has been tried.** `scripts/rehearse-cutover.sh` ran everything marked *rehearsed* below, end to end, on 24 December 2026: on the importer's made-up site (seven accounts, ten posts, a few dozen files) in MariaDB 12, with Postgres 18 and files on a local disk. On 26 December it also ran on a copy of a real site with little content, after two fixes: the import no longer needs Groups, Organizations, Discussions and Posts to be installed, and two triggers now say the same after a restore. A site with a lot of content has not been rehearsed. No real site has moved by this page yet. Only what is marked *rehearsed* was run. Everything else, marked *not rehearsed* or not marked at all, is what the code and the other documents say.

## Before anything else: rehearse it on the site's own data

```bash
cargo build -p una
PG_DOCKER=una-rs-postgres-1 scripts/rehearse-cutover.sh \
  --source mysql://user:password@host:3306/una --files /path/to/una/storage
```

It imports the site into databases of its own, imports it again for what changed meanwhile, makes a backup, restores that into another database, compares the two, serves the restored copy, and drops everything. It stops at the first thing that is wrong, a row the import can't account for among them, and names the kinds of row it can't check that for. It writes nothing to the source: run against a second copy of the made-up site, every table's checksum was the same after it (*rehearsed*).

- With `REHEARSAL_EMAIL` and `REHEARSAL_PASSWORD` in the environment it also signs in as that member, with their UNA password.
- `--keep` leaves the databases and files, to look at the site.
- Everything it makes holds the site's real members, their messages and addresses. Its una-rs mails and pushes nothing and fetches nothing. Run it where that data may be.
- Without `--source` it makes the made-up site itself, changes it between the imports as a day's use would, and checks that each change arrived.

What it prints at the end is what each step took: that, on the site's own data and hardware, is how long the site will be closed (the final import and the backup). On the made-up site, on a laptop busy with other builds, every import took between 5 and 35 seconds, which says nothing about a real one.

## What moves and what doesn't

`una import --check` answers for one site; [EXPECTED_DIFFS.md](../parity/EXPECTED_DIFFS.md#not-imported) has the whole list. Tell members three things before the day:

- everyone is signed out, and signs in with the password they have;
- notifications start empty;
- modules una-rs doesn't have stay behind, with what is in them.

## Moving

### Days before

1. **Check** (*rehearsed*). Reads UNA's database and writes nothing. Its last part lists what is to be done by hand.

   ```bash
   una import --check --source mysql://user:password@host:3306/una --files /path/to/una/storage
   ```

2. **Make the database** (*rehearsed*): an empty one, then `una migrate`. Configure una-rs as it will run ([una.production.example.toml](../una.production.example.toml)), and don't open it to anyone. Its `secret_key` is the one it keeps: changing it later makes what it sealed unreadable.

3. **First import** (*rehearsed*), with UNA running:

   ```bash
   una import --source mysql://user:password@host:3306/una --files /path/to/una/storage
   ```

   The report has a line for each kind of row: how many UNA has, how many are in una-rs, and why the others were left out.

4. **Import again** (*rehearsed*), as often as you like: the same command. It brings new and changed rows. What was deleted in UNA stays in una-rs until the final import.

5. Do what the check listed by hand, and look at the site as a guest and as a member.

### The day

1. **Close UNA** (*not rehearsed on a running UNA; the rehearsal stops changing the database*). Nobody and nothing may write to it from here on: take its web server and its cron down and leave its MariaDB running. Keep the site's files as they are.

2. **Final import** (*rehearsed*), with `--full`: it reads everything again and removes what UNA no longer has.

   ```bash
   una import --full --source mysql://user:password@host:3306/una --files /path/to/una/storage
   ```

3. **Read the report** (*rehearsed*). For each kind of row with a number for UNA, those here and those left out add up to it. If they come to fewer, stop: open UNA again, and nothing is lost. They can come to more: a mark such as a like, brought by an earlier import, is still counted after its item was deleted in UNA, when UNA keeps the mark. The rehearsal script prints those and goes on. Pictures inside texts have no number for UNA (0), so the report can't show a loss of them. Members' roles, those they hold in Studio, and the values, choices and labels of profile fields aren't rows of UNA's by themselves: their number is what the import read, so it shows one that was read and isn't here, and not one that was never read. Compare these with UNA's pages in the days before.

4. **Back up** ([below](#backing-up)) (*rehearsed*), before anyone writes.

5. **Verify** (*rehearsed on the restored copy*), before opening: `una migrate --status` says nothing is pending, `/readyz` answers, guests see posts, discussions, groups, people and photos, a photo's file downloads, and a member signs in with their UNA password.

6. **Switch** (*not rehearsed*): start `una serve` and `una worker` with the site's real mail and push settings, and point the site's address at una-rs. Lower the DNS record's lifetime days before, if the address moves by DNS. UNA may answer on more than one name (`www.` beside the bare one): list the others in `http.redirect_hosts` and point them at una-rs too, or UNA's web server has to keep running for them. UNA's old addresses redirect to the pages that took their place ([operations.md](operations.md#what-answers-what)).

7. Keep UNA's database and files, closed and read-only, for as long as you might go back. They are personal data as well: decide the day they are deleted.

## The way back

Until una-rs is opened, going back is opening UNA again: the imports changed nothing in it (*rehearsed: every table's checksum was as before*).

After that, going back means opening UNA **as it was when it was closed**. Nothing goes from una-rs to UNA, and there is no tool that does it. What is lost:

- everything written since the switch: posts, comments, messages, uploads, reactions, follows, answers to events (*rehearsed: a post written after the switch isn't in UNA*);
- everyone who signed up since, and changes to profiles, addresses, settings and passwords: UNA has the old password;
- groups, roles, bans, reports and moderation decided since;
- payments taken since: the money has moved and UNA doesn't know it.

UNA's old addresses answered with redirects while una-rs was open, and browsers and a CDN keep those for a day: for that long, some people following an old link land on an address UNA doesn't have.

And what was **deleted** since is back in UNA. For accounts that is more than a loss: someone who had theirs deleted has to have it deleted again. Before opening UNA, ask una-rs which (*rehearsed*), and delete those in UNA:

```sql
SELECT i.legacy_id AS sys_accounts_id
FROM import_ids i JOIN accounts a ON a.id = i.id
WHERE i.entity = 'account' AND a.status = 'deleted';
```

So decide early. Set a time, a day at most, after which the site doesn't go back but is repaired where it is, and keep una-rs's database when you do go back: it is the only copy of what is lost.

Going back to an earlier **una-rs** is restoring a backup, below. It loses what was written after the backup was taken.

## Backing up

```bash
UNA_DATABASE__URL=postgres://... scripts/backup.sh \
  --out /backups --media /var/lib/una/data/media --config /etc/una/una.toml
```

It makes a directory `una-<time>` (*rehearsed*):

| File | What it is |
|---|---|
| `database.dump` | the whole database, as of one moment (`pg_dump`'s custom format) |
| `media.tar` | the files of `[media] local_path` |
| `secrets.txt` | the names of the secrets a restore needs, and where this site sets them. Never their values. |
| `backup.txt` | when it was taken, the Postgres version, the last migration, where media is |
| `SHA256SUMS` | what the restore checks first |

- **The secrets are yours to keep**, with the configuration file and the key files it names, somewhere other than the backups. Without `secret_key` the two-factor secrets and the agents' API keys in the database can't be read, by anyone.
- **The site may be running** while it is taken (*not rehearsed with members writing*). The database is copied first and the files after, so a file that a row names is there unless it was deleted in between.
- **Media in a bucket isn't copied.** Give `--media-bucket <name>` instead of `--media`: the backup notes the name, and the bucket needs versions or a copy of its own (*not rehearsed*).
- **It isn't encrypted.** It has members' private messages and the hashes of their passwords, and is readable by its owner alone. Encrypt it before it leaves the machine.
- **Keep it for a set time.** It holds people who have since asked to be deleted, and members' exports ([operations.md](operations.md#members-data-exports)).
- `pg_dump` has to be of the server's version or later. `PG_DOCKER=<container>` uses the one inside the server's container.

## Restoring

Into an empty database and an empty directory; it refuses any other (*rehearsed*):

```bash
UNA_DATABASE__URL=postgres://.../una_restored scripts/restore.sh \
  --from /backups/una-20261224T033600Z --media /var/lib/una/data/media
```

1. Stop every `una` process of the site first ([operations.md](operations.md#node-ids) says why).
2. Restore, and give una-rs the secrets `secrets.txt` names.
3. `una migrate --status` with the version that took the backup says nothing is pending. A later version has migrations to apply: `una migrate`.
4. Start it.
5. Accounts deleted after the backup was taken are back. Delete them again.

A restored copy has the site's real addresses and its queue of jobs. To look at one beside the running site, set `[mail]` and `[push]` `transport = "log"` before a worker starts on it.

To be sure a restore is whole, compare it with the database it came from while nothing writes to either (*rehearsed, and shown to notice a changed title, a changed file and a missing one*):

```bash
scripts/compare-sites.sh postgres://.../una postgres://.../una_restored /media/of/una /media/of/restored
```

It compares the schema, every table's rows, where the sequences stand and every file's bytes, and fails on any difference.
