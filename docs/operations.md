# Operating a server

## Metrics

Every `una serve` and `una worker` process exports Prometheus metrics at `/metrics` on the admin listener (`http.admin_bind`, `127.0.0.1:9464` by default). The listener asks for no sign-in, so bind it to an address only the monitoring network reaches. One-off commands (`una migrate`, `una import`, `una seed`) export nothing.

The names and labels below are what dashboards and alerts are built on. A release that renames or removes one says so in its notes.

| Metric | Type | Labels | What it says |
|---|---|---|---|
| `una_http_requests_total` | counter | `method`, `route`, `status` | Requests answered, by method, route template (`unmatched` when no route fits) and status code. |
| `una_http_request_duration_seconds` | histogram | `method`, `route`, `status` | Time taken to answer a request, in seconds. |
| `una_db_pool_connections` | gauge | `pool`, `state` | Open connections of this process's pools: `pool` is `rw` (the primary), `ro` (the replica, when one is configured) or `direct` (past the pooler), `state` is `idle` or `in_use`. |
| `una_db_pool_max_connections` | gauge | `pool` | The most connections the pool opens. Requests wait for a connection once `in_use` reaches it. |
| `una_jobs_total` | counter | `kind`, `outcome` | Job runs by job kind and outcome: `ok`, `retry` (failed and queued again) or `dead` (failed for the last time). |
| `una_job_duration_seconds` | histogram | `kind` | Time one run of a job took, in seconds. |
| `una_jobs` | gauge | `status` | Jobs in the queue: `queued` (due now), `scheduled` (due later, among them retries waiting out their backoff), `running` and `dead`. Each count stops at 100000. |
| `una_jobs_oldest_due_seconds` | gauge | - | How long the job that has been due longest has waited for a worker, in seconds; 0 when nothing is due. |
| `una_outbox_pending` | gauge | - | Events written and not yet handed to their subscribers as jobs. The count stops at 100000. |
| `una_outbox_oldest_pending_seconds` | gauge | - | Age of the oldest such event, in seconds; 0 when none waits. |
| `una_node_id` | gauge | - | The node id this process stamps into the ids it makes; -1 while it holds none and can make no id. |
| `una_node_reserved_seconds` | gauge | - | How far past this process's clock its ids are reserved, in seconds: a little under 30 normally. At 0 or below it can make no id until its reservation is renewed. |
| `una_cache_lookups_total` | counter | `cache`, `outcome` | Entries asked of an in-memory cache, by cache and outcome: `hit` or `miss`. A cache that is turned off counts nothing. |
| `una_cache_entries` | gauge | `cache` | Entries the cache holds in this process. |
| `una_cache_evictions_total` | counter | `cache` | Entries dropped because the cache was full; a full cache starts over. Entries forgotten because their row changed aren't counted. |
| `una_realtime_connections` | gauge | - | WebSocket connections open on this process. |
| `una_realtime_outbox_rows` | gauge | - | Realtime messages waiting in the database to be relayed over Valkey; 0 without Valkey. The count stops at 100000. |
| `una_realtime_relayed_rows_total` | counter | - | Rows this process took from that table and published. |
| `una_realtime_published_total` | counter | - | Messages this process published over Valkey. |
| `una_realtime_received_total` | counter | - | Messages this process received over Valkey. |

### Reading them

- **Counters and histograms are per process.** Add them up across processes: `sum(rate(una_http_requests_total[5m]))`. A histogram's buckets run from 1 ms to 30 s.
- **Pool, cache and connection gauges are per process too.** Each process has its own pools, caches and sockets; add them up or look at the worst one.
- **Queue gauges describe the database, and every process reports the same numbers.** Take `max`, not `sum`, of `una_jobs`, `una_jobs_oldest_due_seconds`, `una_outbox_pending`, `una_outbox_oldest_pending_seconds` and `una_realtime_outbox_rows`.
- **Gauges are read every 15 seconds.** Two scrapes inside that interval see the same value. If the database doesn't answer, the queue gauges keep their last values and the process logs a warning.
- **Counts stop at 100000.** A queue gauge at 100000 means "at least that many". The ages keep growing, so alert on the ages.
- **Ages use the database's clock** for both ends, so a process whose clock is off reports the same age as the others.
- **`route` is the route's template**, such as `/api/v1/posts/{id}`, never the path someone asked for. No label carries an id.

### What to watch

- `una_jobs_oldest_due_seconds` rising means the workers aren't keeping up, or none is running. Jobs are normally claimed within a second of being due.
- `una_outbox_oldest_pending_seconds` rising means events aren't becoming jobs: feeds, notifications and search fall behind writes by that much. Only worker processes dispatch events.
- `una_jobs{status="dead"}` above zero means a job failed every attempt. The rows stay in `jobs` with their `last_error`.
- `una_db_pool_connections{pool="rw",state="in_use"}` staying at `una_db_pool_max_connections` means requests wait for a connection, up to `database.acquire_timeout_ms`.
- `una_cache_evictions_total` rising steadily means a cache is too small for the site: it empties itself each time it fills.
- `una_realtime_outbox_rows` staying above zero means no process relays to Valkey; clients still catch up on their next round.
- `una_node_reserved_seconds` falling below 20 means the process can't renew its node id's reservation. Either it can't reach the database at `database.direct_url` (after a failover, check that the address followed the primary as `database.url` did), or the database isn't answering, or `database.url` doesn't show what `direct_url` acknowledged (the two reach different servers, or the pooler isn't letting the one connection kept for this check through). The log says which: `can't renew the node id reservation` with the host it tried, or `database.url doesn't show the node id reservation`. `una_node_id` at -1 means it holds no node id and answers writes with `503 ids_unavailable`. `/readyz` answers 503 for as long as the process could make no id: without a node id, and with one whose reservation has run out. See [Node ids](#node-ids).

### Caches

The `cache` label is one of:

| Cache | What it keeps |
|---|---|
| `identity.sessions` | Signed-in sessions: who is asking and what they may do (`cache.sessions_seconds`) |
| `content.viewers` | A signed-in requester's standing by acting profile (`cache.sessions_seconds`) |
| `identity.profiles` | Profiles (`cache.items_seconds`, as the rest) |
| `content.cards` | Feed cards of the kinds every viewer sees the same way |
| `media.items` | Items' media |
| `social.links` | Items' link previews |
| `timeline.docs` | Prebuilt feed documents |

## Node ids

Every id carries the millisecond it was made in, the node id of the process that made it and a sequence number. Two processes that stamp the same node id in the same millisecond make the same ids, so no two may. Each process takes a node id for itself when it starts and gives it back when it stops. Nothing needs to be configured.

### How a process holds one

The table `node_claims` has a row for each of the 480 node ids servers use (480 to 511 belong to imported and seeded rows). A row says who holds the id and the last millisecond that holder may stamp, its reservation.

- **Taking an id** is one statement: the process writes itself in as holder and reads the reservation the row held before. It never stamps a millisecond at or below that one. If its own clock hasn't reached it yet, it waits; it doesn't make ids ahead of its clock.
- **Keeping it**: every 2 seconds, whatever the margin below, the process moves its reservation to 30 seconds and the margin past its clock. It stamps only up to a reservation that a later statement found still in the row, sent at least the margin after the reservation was acknowledged, so it runs the margin and a renewal behind the row and has a little under 30 seconds reserved.
- **Losing it**: a holder that hasn't renewed for 15 seconds, by the database's clock, looks gone, and a starting process may take its id. That is seven renewals missed, with any margin. If the holder was only cut off or frozen, its next renewal matches no row: it stops stamping that id, logs `another process took this node id`, and takes another without a restart. Until then it could only stamp inside its old reservation, which the new holder starts above.
- **Giving it back**: a clean stop lowers the reservation to the last millisecond the process used, so the next start waits for nothing. The process renews until its drain has ended. A start that fails after it took an id (a module that can't initialize, an address already in use) gives it back the same way. `una seed` and `una import` hold an id the same way while they run; `una migrate` and `una admin` make no ids and take none.

What keeps ids unique is the two bounds, both of them values the database returned. No step compares one machine's clock with another's or with the database's, measures how long ago something happened, or relies on a connection staying open. A clock that is wrong makes a process wait, or run out of reserved milliseconds early. A process or VM frozen for an hour wakes up with the reservation it had, which nobody else may use.

Where a row starts is part of that. `una migrate` creates the rows; on a database no process ever started on they start at zero, since nothing was stamped, and the first start waits for no clock. On a site upgraded from 0.5 they start at the database's time when the migration ran, which bounds what the processes with hand-set node ids stamped before it (docs/upgrade.md). A process on a host whose clock is behind that, or behind what an earlier holder reserved, waits for its clock to pass it; when the wait is longer than a start is given, the start fails and says how far `this host's clock is … behind the database server's`. Correct the clock; nothing in the table needs changing.

The statements go to `database.direct_url` when it is set (to `database.url` otherwise), one short statement each on a connection from the direct pool, with a 1.5 second limit. Before a reservation is used it is read back over `database.url` as well, and only what that answer shows is used: if the two addresses ever reach different servers, the process stops getting new reservations rather than stamp ids one server reserved into another. The read-back has a connection of its own to `database.url`, one per process beside `database.max_connections` and through the pooler when there is one, so requests waiting for connections in the process never hold it up.

Behind PgBouncer in transaction mode that connection is a client like any other: its statement queues for the same server connections requests use. The read-back only gates moving the reservation forward, so a late answer is waited for rather than given up: renewals go on every 2 seconds meanwhile, and the answer is used when it comes, for what had been acknowledged when it was sent. That holds while the process has 15 seconds or more reserved; with less, or after 15 seconds without an answer, the read is given up at the 1.5 second limit and sent again on a new connection, which is what a connection that died needs and what a queue punishes. So a pooler whose clients wait up to about 13 seconds for a server connection costs nothing but a shorter reservation (`una_node_reserved_seconds` falls by the wait), and one where they wait longer stops ids, `503 ids_unavailable`, until the queue is shorter: by then requests have been failing at `database.acquire_timeout_ms` for a while. If that can happen, give `una`'s database user a `reserve_pool_size` in PgBouncer, or size `default_pool_size` so the processes' `database.max_connections` together, and one more each, fit.

So writes depend on `database.direct_url` as much as on `database.url`. When a failover moves `url` (a pooler, a virtual address) and `direct_url` still names the old host, every process stops making ids within 30 seconds and answers `503 ids_unavailable` until `direct_url` reaches the primary again. Make both follow the primary the same way.

### When the reservation runs out

A process that can't renew, because the database is away or past the pooler is unreachable, keeps making ids for what is left of its 30 seconds; `una_node_reserved_seconds` counts it down. After that:

- it makes up to 4096 more ids, all carrying the last reserved millisecond (their timestamps lag by however long the outage has lasted);
- then each call that needs an id fails by itself. Requests answer `503` with the code `ids_unavailable` and `Retry-After: 1`. Queueing a job or recording an event waits for a renewal first, 2 seconds or a second more than the margin when that is longer, then fails the same way. The event dispatcher tries again on its usual schedule; the cron leader keeps a fire time that got no id and queues it once ids are back; a job worker claims no job while its process could make no id, so none loses an attempt to it. Nothing stops for good and nothing needs a restart.

Ids come back one margin after the database does: a new reservation is acknowledged at once and used when it has settled. The same after a process or its VM was frozen for longer than it had reserved.

### `node_id`

Setting `node_id` (0 to 479) makes a process take that id and no other. It is not needed, and it has a cost: when the process was killed rather than stopped, its replacement waits until the id looks abandoned (15 seconds) and until its own clock has passed what was reserved (up to 30 seconds and the margin after the kill). A start is given a minute and twice the margin, which covers that, and then fails, naming the holder, if another live process has the id. Left unset, a start takes the lowest id that needs no wait.

Two processes must not be given the same `node_id`. If it happens (a replacement started for an instance that only hung), the one that was cut off finds its id taken, answers `503 ids_unavailable` and `/readyz` 503, tries to take the id again for as long as a start is given, and then stops with a non-zero exit, as it would have refused to start. A process without `node_id` in the same place takes another id and carries on.

`una seed` and `una import` ignore `node_id`: they read the configuration of the server they run beside, and always take a free id.

### What a failover can lose

Everything above holds as long as the database keeps what it acknowledged. An asynchronous standby promoted after a failure, or a server running with `synchronous_commit = off` that crashes, can lose the last writes it acknowledged.

`database.lost_write_margin_ms` (1000 by default) is how old an acknowledged write must be before a process relies on it: a reservation, and the claim itself, is used only after a statement sent at least that long after its acknowledgement finds it still in the row. So if the database never loses a write older than the margin, ids stay unique through a failover with nothing more to do. The cost is time without ids, one margin each time: a process makes its first id that long after it starts, and gets ids back that long after it lost its node id or was frozen past its reservation. Queueing a job or an event waits that long too, holding its request's connection, which is why the margin can't be set above 10000.

- A single server with `synchronous_commit` on, or synchronous replication: nothing acknowledged is lost. `0` is correct and starts a process without the wait.
- `synchronous_commit = off`: a crash loses up to three times `wal_writer_delay`, 600 ms by default. The default margin covers it.
- An asynchronous standby: set the margin to the replication lag you would still fail over at. The most is 10000; don't promote a standby that is further behind without stopping every `una` process first.

If a failover loses a write older than the margin, a process can be working under a claim or a reservation the new primary never saw. Another process could then be given the same node id and overlapping milliseconds. That lasts until the first process's next renewal reaches the new primary, which finds no matching row and stops it: 2 seconds after it can reach the database, and in no case beyond what it had reserved, 30 seconds. Two rows of one table that got the same id in that window collide on its primary key: the second insert fails and nothing is overwritten. The same id given to rows of two different tables goes unnoticed.

Two cases are outside what a table in the database can prevent:

- **Two servers accepting writes for one site** (an old primary that wasn't fenced off). Processes connected to each hold claims in each.
- **Restoring a backup under running processes.** Stop every `una` process before a restore or a point-in-time recovery, and start them after it.

Don't edit or truncate `node_claims` while processes run. To see who holds what:

```sql
SELECT node, owner, to_timestamp(reserved_ms / 1000.0) AS reserved_until, renewed_at
FROM node_claims WHERE holder IS NOT NULL ORDER BY node;
```
