# una-rs-client

Types and a fetch client for the [una-rs](https://github.com/andreyasko/una-rs)
API, generated from its OpenAPI document with
[openapi-typescript](https://openapi-ts.dev) and called with
[openapi-fetch](https://openapi-ts.dev/openapi-fetch/).

```ts
import { unaRsClient } from 'una-rs-client';

const api = unaRsClient('https://site.example');
const { data, error } = await api.GET('/api/v1/layout/resolve', { params: { query: { path: '/posts' } } });
```

## Messages

`src/message.ts` reads una-rs's message format, arguments and plurals, by
the server's own rules (`docs/api-shared.md`, "The message format"). It is
written by hand and has no imports. `test/message-cases.json` is the table
of cases the server's tests read too, so the two can't come to read a
message differently; `test/message.test.ts` runs it (`node scripts/test.js`
from `neo/`), and neither is published.

A plural's branch is chosen with the runtime's `Intl.PluralRules`. Where
there is none (Hermes today), every number takes `=N` or `other`: such a
client needs a polyfill before it shows a message with a plural.

```ts
import { formatMessage } from 'una-rs-client';

const { locale, messages, plurals } = catalog; // GET /api/v1/i18n/ru
const key = 'notify.email.digest.subject';
formatMessage(messages[key], { count: 21, site: 'UNA' }, plurals[key] ?? locale);
```

`messageArguments` reads a message as the server does before storing it and
says why it would be refused; `messagePlurals`, `pluralCategory`,
`pluralNumbers` and `pluralExamples` are what Studio's editor previews
plurals with.

## Regenerating

`src/schema.ts` and `src/blocks.ts` are generated and committed; never edit
them. Regenerate after the API changes, from the repository's `openapi.json`
or from a running server:

```bash
yarn workspace una-rs-client generate
```

```bash
UNA_RS_OPENAPI=http://localhost:8091/api/v1/openapi.json yarn workspace una-rs-client generate
```

Without `UNA_RS_OPENAPI` the document is the una-rs repository's
`openapi.json`, three folders above this one, which exists only when NEO sits
in una-rs at `neo/`. Anywhere else (a mirror of `neo/` or a fork of it) the
scripts stop with a message naming `UNA_RS_OPENAPI`: point it at a copy of the
document (a path relative to this folder) or at a server. A fork doesn't
regenerate the client, which belongs to una-rs, but can check it against the
server it deploys with (`check-generated` below); `node scripts/check-standalone.mjs`
in `neo/` checks both cases outside the repository.

`generate` also sets the package's `version` to the document's `info.version`,
so the client and the API it was made from carry the same version: one
version for the whole repository. Between releases the document keeps the
last release's version while routes change, so only a client built from a
release tag matches that release exactly.

`yarn workspace una-rs-client check-generated` regenerates in memory and fails
if the committed files or the version differ; CI runs it (`client` in
`.github/workflows/neo.yml`). Call it `check-generated`, not `check`: `yarn
check` is a Yarn 1 command.

## Building and packing

NEO's apps use the package from the workspace as TypeScript source: `main` and
`types` point at `src/index.ts`, and the Next apps list it in
`transpilePackages`. Nothing needs building for them.

For consumers outside the workspace there is a build to ES modules with
declarations, and a way to check what would be published:

```bash
yarn workspace una-rs-client typecheck    # tsc against tsconfig.json
yarn workspace una-rs-client build        # dist/: .js, .d.ts and maps
yarn workspace una-rs-client pack-check   # npm pack in a temporary copy
```

The package isn't published, and `"private": true` stays until it has a
registry and a name there. `pack-check` builds `dist/`, copies the package to
a temporary directory with the manifest it would be published with (no
`private`; `publishConfig`'s `main`, `types` and `exports` replace the
workspace's, as pnpm and Yarn 2+ do on publish), runs `npm pack` there, fails
if the tarball holds anything but `package.json`, `README.md`, `dist/` and
`src/`, then installs it into a scratch project that imports it with Node and
type-checks it with `moduleResolution: nodenext`. It writes nothing in the
repository except `dist/`, which is ignored. Publishing, when it comes, has to
publish such a staged copy, never this folder.

Enums in `schema.ts` are closed. A client built for an older API can meet
values a newer server added; type what reads them with `Open<T>`.
