---
name: una-configuration
description: Choose between una.toml configuration and admin-editable settings in una-rs, declare them typed with defaults and validation, and word them. Use when adding an option, a limit, a secret, an endpoint or a form.
---

# Configuration and Settings

`una` below is `cargo run -p site --` in a site and `cargo run -p una --` in una-rs.

## 1. Which One

| | Configuration (`una.toml`) | Settings |
|---|---|---|
| Changed by | whoever deploys, with a restart | an admin in Studio, at once on every server |
| For | addresses, keys, pool sizes, limits of the machine | how the community behaves |
| Declared with | `Registrar::config::<T>("notes")` | `Registrar::settings::<T>()` |
| Read with | `state.config().section::<T>("notes")?` | `state.settings().get::<T>()` |

A secret is configuration, never a setting, and is never logged.

## 2. Configuration

- The section is a struct with `Serialize`, `Deserialize` and `Default` (`#[serde(default)]`), declared and read under the same literal name. Don't `skip_serializing_if` a field: the defaults are read from the struct.
- Every key goes in `una.example.toml` with its default and a line saying what it does, commented out when it is unset by default. A site lists its own sections there; in una-rs `bin/una/tests/example_config.rs` fails for a missing key.
- Durations are plain numbers with the unit in the name (`_ms`, `_seconds`).
- A table of named entries (`[sign_in.providers.<id>]`) is declared with `Registrar::config_entries`.
- An environment variable overrides the file: `UNA_NOTES__MAX_TITLE_LEN` is `[notes] max_title_len`. `una upgrade --check` reports keys the binary doesn't know.
- Read a section once at startup, in `Registrar::extension`, and keep the value there, rather than on every request. A handler takes it as `Ext(limits): Ext<Limits>`.

## 3. Settings

- Implement `SettingsGroup`: `KEY` (normally the module's name), defaults that suit a new site, and `validate`, which answers every field error at once.
- `get` answers from memory and never touches the database, so call it where the value is used rather than keeping a copy.
- `STUDIO` names the `studio.*` permission of the part of Studio that edits the group, when it isn't configuration's own.

## 4. Words

- The server sends no translated prose: clients localize from a `code`.
- Labels, help lines and choices are catalog entries, not prose in the API: `form.<module>.<field>` (or `form.<form>.<field>` for one form), `form.<module>.<field>.help` and `form.<module>.<field>.<value>`. Words every form shares are `form.<field>` in the layout module's catalog.
- Catalogs are flat JSON given to `Registrar::translations("en", …)`. Another language's catalog has only keys and arguments the English one has, and a plural has every form its language uses. In una-rs each `en.json` key needs its Russian in the `ru.json` beside it.

## 5. Calling Out

Send every request that leaves the server with `una_kernel::outbound::send(request)`, never the request's own `.send()`, whoever chose the address: that is what gives the call its span in a trace. `get_json` and `post_form` already do.

A URL someone else supplied, such as an endpoint an admin typed, is called through `una_kernel::outbound::pinned` (or `pinned_builder` for its own timeouts), with `get_json` and `post_form` for the usual calls. It ties the client to the public addresses the host resolved to, without proxies or redirects, and those two cap the body and never quote what came back in an error. A caller that doesn't use reqwest resolves with `outbound::addrs` and connects only to what it returned.
