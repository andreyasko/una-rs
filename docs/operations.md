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
