---
name: upgrading-una-rs
description: Move a site to a newer una-rs release - change the pinned tag, read what changed, run una upgrade --check, fix the build and migrate. Use when asked to upgrade, update or bump una-rs, or when a server refuses to start after one.
---

# Upgrading una-rs in a Site

Work on a branch, and take one minor release at a time while una-rs is 0.x: a minor release may change the Rust API a site builds against.

## 1. Move the Tag

1. Note the version now in `Cargo.toml`, and that the tests pass before anything changes.
2. Change the `tag` of **every** `una-*` dependency in the workspace `Cargo.toml` to the new one. They share one version; a mix doesn't build.
3. `cargo update`, then `cargo check --workspace --all-targets`. If a third-party version conflicts, match una-rs's.

## 2. Refresh the Guides, Then Read Them

```bash
cargo run -p site -- skills sync
```

This binary is the new version, so the skills, the una-rs part of `AGENTS.md` and `docs` below are too. Read again any skill you relied on. If the site doesn't compile yet, read the same files in cargo's checkout of the new tag (`~/.cargo/git/checkouts/una-rs-*/*/`, in `docs/` and `.agents/skills/`), do step 3, and come back.

```bash
cargo run -p site -- docs upgrade
```

```bash
cargo run -p site -- docs api-changelog
```

- `upgrade` has a section per release named `From <old version>: …`. Read each one from the version you leave.
- `api-changelog` lists what clients see, newest first. `**Breaking**` entries matter to every client of the site's API: its own apps, scripts and webhooks.

## 3. Fix the Build

- Follow the compiler. When a function is gone, look for its replacement in the skills, then in una-rs's own modules in that checkout.
- Run `scripts/sqlx-prepare.sh` and commit `.sqlx/`: una-rs's tables may have changed under the site's queries.
- Run `cargo test --workspace`. A guardrail that is new or stricter names what to change; change the module, not the check.
- Write `openapi.json` again if the site keeps one, and generate its clients from it.

## 4. Check the Database

Against a copy of production, or production itself, since it only reads:

```bash
cargo run -p site -- upgrade --check
```

It lists pending migrations and the tables they lock with their row counts, the sections of `docs upgrade` that apply, and configuration keys that are gone or unknown. It exits non-zero while any step is manual. `--json` prints the same for a script. Show the person who runs the site every manual step and every large locked table; don't decide those for them.

## 5. Migrate

1. Back up, and be sure the backup restores. Migrations have no way down.
2. Do the manual steps in the order the sections give, some before migrating and some after.
3. `cargo run -p site -- migrate`, then `migrate --status`. A lock timeout changes nothing in that file: run it again. A failed concurrent index is covered in `docs upgrade`, "When a concurrent build fails".
4. Replace the servers. They refuse to start with pending migrations.

Report what changed, what was done by hand and what is left.
