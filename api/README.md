# API contract checks

The checks on `openapi.json`, which `.github/workflows/api.yml` runs. Run them
from this folder after `npm ci`; what they write goes to `.build/`, which is
ignored.

| Command | What it does | Files |
|---|---|---|
| `npm run lint` | Lints the document with Spectral | `.spectral.yaml`, `functions/` |
| `npm run kotlin`, `npm run swift` | Generate a client and compile it | `prepare.mjs`, `kotlin.sh`, `swift.sh`, `swift/` |
| `npm run breaking` | Compares the document with the last release's; a break needs an entry in the changelog | `breaking.mjs` |
| `npm run release` | Checks that the version, the changelog and the deprecations agree | `release.mjs` |
| `npm test` | The two scripts' own tests | `*.test.mjs` |

[docs/api-clients.md](../docs/api-clients.md) explains each check and what a
generated client gets wrong;
[docs/api-versioning.md](../docs/api-versioning.md) is the policy they hold.
