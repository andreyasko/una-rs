# Sign-in through identity providers

People sign in with Google, Apple, Microsoft or any OpenID Connect provider
through one generic client, configured per provider. UNA has a connect module
per provider (`google_connect`, `azure_connect`, `okta_connect` ...), each
with its options in `sys_options`; una-rs has none of that code, only this
client.

The work is in slices. O1 and O2 are done (21 November 2026); O3 (web
sign-in and sign-up) to O9 (the importer) follow.

## O1: one outbound client, one JOSE module

- `una_kernel::outbound::pinned(url, allow_private)` is the client every
  call to an address someone else supplied goes through. It is tied to the
  addresses the host resolved to, all public unless allowed otherwise, with
  no proxy and no redirects, a 5 s connect and 10 s overall timeout.
  `pinned_builder` is the same without the overall timeout, for a caller
  that streams or sets its own. `get_json` and `post_form` read at most a
  given number of bytes; a failure is a `CallError` whose `code()` is one
  word (`refused`, `network`, `timeout`, `status`, `too_large`,
  `malformed`).
- Link previews build each hop's client with it (their redirect loop and
  port rule stay theirs) and agents a provider's own base URL. Agents with
  `allow_private_networks` still use their shared client, as before.
- `una_kernel::jose` signs (push's APNs, FCM and VAPID tokens, moved there
  unchanged) and verifies compact RS256 and ES256 tokens through aws-lc-rs.
  It never accepts `none` or an HMAC algorithm, an algorithm other than the
  key's, an RSA key under 2048 bits or a header with `crit`, and never
  reads `jku`, `x5u` or `jwk`. `Claims::check` holds an id token to OpenID
  Connect Core 3.1.3.7: the issuer exactly, one of our client ids in `aud`,
  an `azp` that is ours (required with several audiences), `exp`, `nbf` and
  `iat` within 60 s, the nonce sent, and a subject. No JWT crate was added.

## O2: providers, configuration, settings and discovery

**Configuration.** `[sign_in]` in `una.toml`: `allow_private_networks`, and
`providers`, a table of entries keyed by an id the site picks
(`[sign_in.providers.google]`, ids of a-z, 0-9 and `_` so the environment can
carry them: `UNA_SIGN_IN__PROVIDERS__GOOGLE__CLIENT_SECRET`). An entry has
`kind` (`google`, `apple`, `microsoft`, `oidc`), `name`, `issuer`,
Microsoft's `tenant` and `allowed_tenants`, `client_id`, `client_secret` or
`client_secret_path`, `ios_client_id` and `android_client_id`, `scopes`,
`subject_claim`, `trust_email`, and Apple's `team_id`, `key_id`, `key` or
`key_path`. The server checks all of it when it starts, without the
network, and refuses to start on a provider it can't use: no client id or
secret, an unknown kind or key, an issuer that isn't https (unless
`allow_private_networks`), Apple's key unreadable. Secrets print as
`Secret(..)` and are never settings.

`Registrar::config_entries` declares a table of entries, and
`bin/una/tests/example_config.rs` holds `una.example.toml` to it: its
commented entries (`# [sign_in.providers.google]` and the lines after)
name every key an entry has, and parse when uncommented. An empty table
counts as unset, so it is commented out.

**Settings.** `SignInSettings` (key `sign_in`) is what Studio may switch:
`password`, and per provider id `enabled`, `allow_signup` and
`link_by_verified_email` (`null` takes the kind's default). An id no provider
has is ignored, with a warning when the server starts.

**Registry.** `ExternalProviders`, an extension of the identity module,
fetches a provider's `/.well-known/openid-configuration` when first needed,
through the pinned client, and keeps it a day. A document naming another
issuer is refused (`wrong_issuer`), and so is one whose endpoints aren't
https. Keys (the JWKS) are kept as `Cache-Control: max-age` says, between 5
minutes and a day (an hour when it says nothing), and fetched again when a
token names a key they lack, at most once a minute per provider. A failed
fetch is answered with its error for 10 s before the provider is called
again. `verify_id_token` checks a token's signature and claims; O3 calls it.

Microsoft: the issuer is `https://login.microsoftonline.com/{tenant}/v2.0`,
`tenant` `common` by default. For `common` and `organizations` the document
names `.../{tenantid}/v2.0`, accepted as the template, and a token's issuer
must be it with the token's `tid`; `allowed_tenants`, when given, lists the
`tid`s accepted. For `consumers`, the document may name the personal
accounts' tenant id (`9188040d-...`), accepted too. This is from general
knowledge of Microsoft's endpoints and is checked only against the stand-in
issuer of the tests.

The metric `una_identity_external_requests_total{kind, step, outcome}`
counts calls by the provider's kind, never its id. `GET
/admin/sign-in/providers` shows each provider, whether it is on, whether its
document and keys were fetched, and the code of the last failure.

**Discovery.** `sign_in` says `password`, `registration` (password on and
the site taking accounts) and `providers`, which stays empty until O3 ships
the routes (`external::FLOWS_READY`).

## Decisions

- `link_by_verified_email` defaults to on for Google and Apple, off for
  Microsoft and other OIDC providers. Microsoft's `trust_email` defaults to
  off: its email claim is not verified.
- Password sign-in can be turned off. Then `login`, `register`,
  `forgotPassword` and `resetPassword` answer `403 password_sign_in_off`,
  open sessions go on, and discovery says `password: false`. The way back
  is `una admin password-sign-in on`, which writes the setting with an
  audit row, as any admin change.
- No provider profile pictures in v1: fetching a URL a provider names is
  SSRF exposure for little gain.
- No local identity provider in docker compose yet. Tests stand one in,
  an axum server in the test with its own keys, reached because they set
  `allow_private_networks`.
- A provider entry with a key it doesn't have stops the start, unlike a
  section's unknown key, which is only logged: a misspelled
  `allowed_tenants` would otherwise let every tenant in.
- The apps' client ids are `ios_client_id` and `android_client_id` (the
  plan's `native_client_ids {ios, android}`), named as discovery names them.
  O5's public native client (`native_client_id`, `native_redirect_uri`) is
  left to O5, so no key exists before something reads it.
- Microsoft's subject claim is `oid` by default, as UNA's Azure module
  kept; it is unique within a tenant, which O3 has to pair with `tid`.
- Providers are listed in the order of their ids.

## Not done

- The routes: start, callback, accounts without a password, linking and
  unlinking, native and Apple flows (O3 to O6), NEO and Studio (O7, O8),
  the importer (O9).
- Studio can switch passwords off with no provider on, locking everyone but
  the CLI out; `SignInSettings::validate` can't see the configuration.
- The server-driven sign-in block doesn't hide the password form when
  passwords are off.
