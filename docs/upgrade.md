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
