# Load tests

Scenarios for a seeded database, written for [k6](https://k6.io). They sign
in as seeded people (`seed<n>@example.test`, password `password`), so seed
first:

```bash
createdb una_load
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load una migrate
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load una seed --people 1000000 --follows 40 --posts 50 --plan
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load una seed --people 1000000 --follows 40 --posts 50 --inbox-days 7 --jobs 8
```

`--plan` prints how many rows each table will get and writes nothing. It
counts follows and inbox rows the way the seed draws them, so at a
million people it takes a minute or two. Inbox rows dominate the time and
the disk: `--inbox-days` copies fewer days of posts into home feeds than
the timeline's `inbox_days` (30), and live fan-out fills the rest during a
write scenario. Say which value a result used.

The seed writes in chunks of about a million rows, `--jobs` of them at
once, each committed with a record in `seed_chunks`. Stopped by Ctrl-C, a
crash or `--stop-after <chunks>`, it continues from its last finished chunk
when run again with the same options; with other options it refuses, since
it would draw a different world over the first. Every run ends by
printing each step's chunks, rows and seconds (summed over chunks, and wall
time from the first chunk's start to the last one's end, across runs) and
each table's rows and size with its indexes: copy that into `results.md`.

Seeded accounts all count as active, so live fan-out writes to every
follower, and seeded items have no prebuilt documents until something
reads them: a first read pass measures document builds.

Then run the server against that database (a release build, with a worker)
and a scenario. A load tool is one client address, so start the server with
`UNA_HTTP__MAX_IN_FLIGHT_PER_CLIENT=0`: otherwise more than 64 requests at
once from it answer `429`, and what is measured is that limit. Sign-ins
are limited to 30 an address in ten minutes, so the scenarios sign each
person in from an address of their own in `X-Forwarded-For`, which the
server reads with `UNA_HTTP__TRUSTED_PROXY_HOPS=1`.

```bash
k6 run -e BASE=http://localhost:8080 -e PEOPLE=1000000 feeds.js
```

```bash
k6 run -e BASE=http://localhost:8080 -e PEOPLE=1000000 writes.js
```

Without k6 installed, the compose `k6` service runs it from this
directory: `docker compose run --rm k6 run -e BASE=http://host.docker.internal:8080 ...`.
`BASE` may name several servers, separated by commas; each virtual user
keeps to one.

`feeds.js` scrolls home, public, hot and For You feeds and profile
timelines; `writes.js` posts, reacts and comments; `posting.js` posts at a
steady rate (`RATE` a second, by `AUTHORS` people) and has each author
read their home feed until the new post is on it (`own_post_in_home`, and
`own_post_missing` after `WAIT_MS`). They fail when the p99 latency
targets in `docs/rewrite-plan.md` are missed: feed pages under 50 ms,
single items under 15 ms.

`ab.sh` is a quick check with Apache Bench, which macOS ships with, for
when k6 isn't installed. `compare.sh` sends UNA PHP and una-rs the same
request (a guest's home page) for a side-by-side.

`public-pages.mjs` times the pages una-rs renders for guests
([docs/web-public.md](../docs/web-public.md)). It asks for each path `--n`
times in a row, as HTML and as the JSON it is made from, and prints both
latencies, the page's size and the `304`'s latency:

```bash
node load/public-pages.mjs --base http://127.0.0.1:8080 --n 200 /updates /posts/<id>
```

The server's own split between resolving and rendering is in its log when it
runs with `UNA_TELEMETRY__LOG_FILTER=warn,una_web=debug`:

```bash
node load/public-pages.mjs --log server.log
```

## Reading from a replica

The compose file's `replica` profile adds `postgres-replica`, a streaming
standby of the compose Postgres on port 55433:

```bash
docker compose --profile replica up -d --wait
```

```bash
docker compose exec postgres psql -U una -c "SELECT application_name, state, replay_lag FROM pg_stat_replication"
docker compose exec postgres-replica psql -U una -c "SELECT pg_is_in_recovery()"
```

It holds every database of the primary, `una_load` included, so a server
started with `UNA_DATABASE__READ_URL=postgres://una:una@localhost:55433/una_load`
reads from it what `Db::ro` reads. Each start of the standby copies the
primary afresh, and the first adds one line to the primary's
`pg_hba.conf` so that the standby may replicate
(`scripts/postgres-replica.sh` says why). `docker compose up` without the
profile starts what it always did.

`run.sh` runs scenarios against two release servers on this machine
(port 8181 with the worker, 8182 without), reading from `READ_DB` when it
is set, with k6 in the compose service:

```bash
docker compose exec postgres createdb -U una una_load
docker compose exec postgres psql -U una -d una_load -c "CREATE EXTENSION pg_stat_statements"
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load target/release/una migrate
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load target/release/una seed --people 20000 --follows 30 --posts 5 --groups 50
```

```bash
PEOPLE=20000 READ_DB=postgres://una:una@localhost:55433/una_load load/run.sh feeds.js writes.js posting.js
```

Each scenario gets servers of its own. `load/runs/<time>/` (not kept in
git) ends up with k6's summary, both servers' `/metrics` and logs, the
statements each database ran most (`pg_stat_statements`, reset first;
the replica's own count shows which reads went there) and the replica's
lag every second. The script prints the k6 summary, and the fan-out lag
and job waits from the worker's histograms. On Linux set `LISTEN=0.0.0.0`
so that k6's container can reach the servers.

What a reader sees while the replica is behind, the writer included, is
in `docs/operations.md` ("A read replica"): a request that writes (any
method but GET, HEAD and OPTIONS) and every job read from the primary,
so a write checks and builds on what is there and answers with what it
wrote, and the writer's next GETs go to the replica like everyone's. Only
GETs show up in the replica's statement counts, so a write scenario
moves load to the primary. `modules/timeline/tests/replica.rs` and each
content module's `tests/replica.rs` pin it with `una_testkit::Replica`,
which holds a test's reads at a snapshot rather than behind a clock. On the compose standby, pause replay
to see the same: `SELECT pg_wal_replay_pause()` on `postgres-replica`,
post, read, then `SELECT pg_wal_replay_resume()`.

## Results

Measured numbers are kept in `results.md`, with the machine and dataset.

## The change stream: `una-fanout`

`load/fanout` opens many WebSockets as seeded people, each holding the same
public activities, then reacts to them at a steady rate and measures how
long each new count takes to reach every socket. Sessions are written
straight into the database and removed afterwards, so no sign-ins are
needed. With several `--base` URLs the sockets are spread over servers and
the writes go to the first, so what's measured crosses servers.

```bash
cargo build --release -p una -p una-fanout
```

```bash
./target/release/una-fanout --database-url postgres://una:una@localhost:55432/una_seed \
  --base http://127.0.0.1:8181 --base http://127.0.0.1:8182 \
  --connections 5000 --items 20 --writes 200 --rate 20 --pid <server pid> --pid <server pid>
```

It prints how long the sockets took to say hello, the writes' latency, the
item changes received and their latency (from the write's answer to the
socket's frame, for the newest count each frame carries), how many sockets
ended with every item's final count, and the servers' CPU and memory.
Writes are sent one after another, so the write rate tops out near one
over the write latency.

`--writers N --duration S` measures writes instead: N people toggle
reactions on items of their own as fast as they can, which is where
`NOTIFY`'s commit lock shows. Run the servers once with `[realtime]
valkey_url` and once without to compare the transports.

### On Linux

`load/linux` builds una and the load tool for Linux and runs both servers
and the tool in one container on the compose network, so the database
traffic doesn't cross Docker Desktop's port forwarding:

```bash
docker build -f load/linux/Dockerfile -t una-rs:fanout .
```

```bash
docker run --rm --network una-rs_default --ulimit nofile=65536:65536 -e TRANSPORT=valkey una-rs:fanout \
  --base http://127.0.0.1:8181 --base http://127.0.0.1:8182 --connections 5000 --writes 200 --rate 20
```
