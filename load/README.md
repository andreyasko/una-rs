# Load tests

Scenarios for a seeded database, written for [k6](https://k6.io). They sign
in as seeded people (`seed<n>@example.test`, password `password`), so seed
first:

```bash
createdb una_load
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load una migrate
UNA_DATABASE__URL=postgres://una:una@localhost:55432/una_load una seed --people 1000000 --follows 40 --posts 50
```

Then run the server against that database (a release build, with a worker)
and a scenario. A load tool is one client address, so start the server with
`UNA_HTTP__MAX_IN_FLIGHT_PER_CLIENT=0`: otherwise more than 64 requests at
once from it answer `429`, and what is measured is that limit.

```bash
k6 run -e BASE=http://localhost:8080 -e PEOPLE=1000000 feeds.js
```

```bash
k6 run -e BASE=http://localhost:8080 -e PEOPLE=1000000 writes.js
```

`feeds.js` scrolls home, public, hot and For You feeds and profile
timelines; `writes.js` posts, reacts and comments. Both fail when the p99
latency targets in `docs/rewrite-plan.md` are missed: feed pages under
50 ms, single items under 15 ms.

`ab.sh` is a quick check with Apache Bench, which macOS ships with, for
when k6 isn't installed. `compare.sh` sends UNA PHP and una-rs the same
request (a guest's home page) for a side-by-side.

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
