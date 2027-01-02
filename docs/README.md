# Documentation

New here: read the [README](../README.md) to run una-rs, then [architecture.md](architecture.md) for how it is built.

Guides marked **binary** are compiled into `una` and printed by `una docs <name>`, so a site reads the ones of its own version.

## How una-rs is built

- [architecture.md](architecture.md): crates, modules, data, who sees what, feeds, jobs, realtime, clients
- [code-style.md](code-style.md) (**binary**): the shape of a function, a handler, a test and a comment
- [access-model.md](access-model.md) (**binary**): member roles, Studio roles, elevations and the audit log
- [workspaces.md](workspaces.md): what is kept apart on one server, and how a new table or route keeps to it
- [sync-design.md](sync-design.md) (**binary**): prebuilt feeds, the change stream, local-first clients
- [sign-in-providers.md](sign-in-providers.md): signing in with Google, Microsoft and other providers
- [threads.md](threads.md): channels in groups, who reads them and who is told
- [payments.md](payments.md): paid roles and subscriptions through Stripe
- [i18n-russian.md](i18n-russian.md): the Russian catalog's vocabulary and typography
- [una-types](../crates/una-types/README.md): content types defined as data
- [AGENTS.md](../AGENTS.md): the rules every change follows, for people and agents

## Running a server

- [operations.md](operations.md): the image, the web app, metrics, traces, node ids, a replica, the audit log
- [upgrade.md](upgrade.md) (**binary**): migrations, and what to do for each release
- [una-server](../crates/una-server/README.md): every command, and composing a binary
- [una.example.toml](../una.example.toml): every configuration key, with its default

## Building a site on una-rs

- [modules-outside-the-tree.md](modules-outside-the-tree.md): your own modules in your own repository
- [examples/site](../examples/site/README.md): one such site, built in CI

## Moving from UNA

- [cutover.md](cutover.md): moving a site, going back, backing up and restoring, and what of it has been rehearsed
- [una-parity.md](una-parity.md): what each page and app of UNA has here
- [parity/](../parity/README.md): how the two are compared, and [what differs or isn't imported](../parity/EXPECTED_DIFFS.md)
- [una-php-access-alignment.md](una-php-access-alignment.md): a brief on access for work in UNA's own repository

## Using the API

- [api-changelog.md](api-changelog.md) (**binary**): what changed for clients in each release
- [api-versioning.md](api-versioning.md): what a client can rely on, and how a route is retired
- [api-clients.md](api-clients.md): checking `openapi.json`, and the Swift and Kotlin clients made from it ([api/](../api/README.md))
- [api-shared.md](api-shared.md): the parts shared with UNA's API v2
- [realtime.asyncapi.yaml](realtime.asyncapi.yaml): the WebSocket's messages

## The web app

- [web-frame.md](web-frame.md): the frame every page sits in: navigation, palette, account menu
- [web-controls.md](web-controls.md): buttons, fields, chips, and the sizes they take
- [web-ui-sdk.md](web-ui-sdk.md): the component library, and where it may load
- [web-transitions.md](web-transitions.md): view transitions
- [list-navigation.md](list-navigation.md): tabs, orders, facets and Back, in every client
- [web-public.md](web-public.md): guests' pages, rendered by the server
- [web-offline.md](web-offline.md): the local store and working offline
- [web-studio.md](web-studio.md): Studio
- [web-member.md](web-member.md): the signed-in app, and its screens:
  - [web-member-compose.md](web-member-compose.md): posting, comments, reactions
  - [web-member-forms.md](web-member-forms.md): forms that make an item
  - [web-member-groups.md](web-member-groups.md): groups
  - [web-member-messenger.md](web-member-messenger.md): messages
  - [web-member-threads.md](web-member-threads.md): threads, a group's channels and every group's in one list
  - [web-member-notifications.md](web-member-notifications.md): notifications
  - [web-member-profiles.md](web-member-profiles.md): profiles and People
  - [web-member-search.md](web-member-search.md): search
  - [web-member-settings.md](web-member-settings.md): settings

## Other clients

- [neo/](../neo/README.md): NEO for the web and native, and its Studio
  - [interface-review.md](interface-review.md) and [neo-ui-gap-audit.md](neo-ui-gap-audit.md): reviews of its interface
  - [neo-agents-pending.md](neo-agents-pending.md), [neo-pending-blocks.md](neo-pending-blocks.md) and [neo-pending-privacy-lists.md](neo-pending-privacy-lists.md): changes waiting to be made in it
- [desktop.md](desktop.md): the desktop app ([desktop/](../desktop/README.md))
- [ios/](../ios/README.md) and [android/](../android/README.md): the native apps

## Performance

- [load/](../load/README.md): how load tests run, and [what they measured](../load/results.md)

## Plans and records

- [rewrite-plan.md](rewrite-plan.md): what is built, what is left, and the performance targets
- [decisions.md](decisions.md): why things are as they are, newest first
- [stage5-spike.md](stage5-spike.md): why the offline store is a Rust core
- [history/](history/): evaluations that led to a choice since made: [Solid 2](history/web-solid-evaluation.md) and [the other web frameworks](history/web-client-candidates.md)
