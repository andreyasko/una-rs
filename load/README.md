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
and a scenario:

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
