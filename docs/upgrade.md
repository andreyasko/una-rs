# Upgrading a database

`una migrate` applies the migrations a release adds. This page says how a run connects and waits, how an index is built on a table that is in use, and what to do when a build fails.

## How a run connects

A run opens one connection of its own to `database.direct_url`, or to `database.url` when that isn't set. It needs a session: it holds an advisory lock for as long as it works, and a pooler in transaction mode can't carry one, which is why `database.pgbouncer = true` requires `database.direct_url`.

- **No statement timeout.** `database.statement_timeout_ms` caps a request's statement at 15 seconds. A migration's statement takes as long as it needs.
- **A lock timeout.** A migration that runs in a transaction waits `database.migrate_lock_timeout_ms` (5 seconds by default) for each lock it takes. If traffic holds the table for longer, the migration fails and is rolled back, and `una migrate` exits non-zero having changed nothing in that file. Run it again. Without the timeout, an `ALTER TABLE` waiting behind one slow query makes every later query on that table wait behind it.
- **One run at a time.** A second `una migrate` waits for the first to finish, however long that takes, and then finds nothing to do.

`una serve --migrate` applies migrations the same way before it starts.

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
