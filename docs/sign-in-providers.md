# Sign-in through identity providers

People sign in with Google, Apple, Microsoft or any OpenID Connect provider
through one generic client, configured per provider. UNA has a connect module
per provider (`google_connect`, `azure_connect`, `okta_connect` ...), each
with its options in `sys_options`; una-rs has none of that code, only this
client.

The work is in slices. O1, O2 and O3 are done (21 November 2026) and O4
(linking from settings, 22 November 2026); O5 (native flows) to O9 (the
importer) follow.

## O1: one outbound client, one JOSE module

- `una_kernel::outbound::pinned(url, allow_private)` is the client every
  call to an address someone else supplied goes through. It is tied to the
  addresses the host resolved to, all public unless allowed otherwise, with
  no proxy and no redirects, a 5 s connect and 10 s overall timeout.
  `pinned_builder` is the same without the overall timeout, for a caller
  that streams or sets its own. `get_json` and `post_form` read at most a
  given number of bytes; a failure is a `CallError` whose `code()` is one
  word (`refused`, `network`, `timeout`, `status`, `too_large`,
  `malformed`). A `malformed` answer says what kind of error and where,
  never the value it didn't expect (serde quotes it, and a token endpoint's
  answer holds tokens). The host's lookup gets 5 s too. Public IPv6 is
  global unicast (2000::/3) without the special ranges: IPv4-compatible
  `::/96`, site-local `fec0::/10`, Teredo and the rest of `2001::/23`, 6to4,
  NAT64 and documentation addresses are refused.
- Link previews build each hop's client with it (their redirect loop and
  port rule stay theirs) and agents a provider's own base URL. Agents with
  `allow_private_networks` still use their shared client, as before. One
  change for agents: a provider's own base URL is no longer called through
  `HTTP(S)_PROXY`, and a base URL with credentials in it is refused. A
  proxy connects where it likes, which pinning exists to prevent; a site
  that reaches the internet only through an egress proxy sets
  `agents.allow_private_networks` (which keeps the shared client) or
  leaves the base URL unset.
- `una_kernel::jose` signs (push's APNs, FCM and VAPID tokens, moved there
  unchanged) and verifies compact RS256 and ES256 tokens through aws-lc-rs.
  It never accepts `none` or an HMAC algorithm, an algorithm other than the
  key's, an RSA key under 2048 bits, a key for encryption or a header with
  `crit`, and never reads `jku`, `x5u` or `jwk`. A token is tried with the
  keys that have its `kid`, or when none has it, the keys without a kid
  (one IdP publishes its key unnamed and names it in tokens); a token with
  no `kid` with every key. Each candidate is tried, and `Verified::key`
  says which verified, with the key's `issuer` when the JWKS gives one.
  `Claims::check` holds an id token to OpenID Connect Core 3.1.3.7: the
  issuer exactly; `aud` holding our client ids and no other party's; an
  `azp` that is ours (required with several audiences); `exp`, `nbf` and
  `iat` within 60 s, `iat` required and at most a day old; the nonce sent
  (a token without one, or an empty nonce expected, never matches); and a
  subject. No JWT crate was added.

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
https. The issuer is compared exactly as configured, a trailing `/`
included (Auth0's `https://<tenant>.auth0.com/`); the slash is dropped only
to build the document's URL. Google's tokens may also name
`accounts.google.com` without the scheme, as Google's documents allow. Keys (the JWKS) are kept as `Cache-Control: max-age` says, between 5
minutes and a day (an hour when it says nothing), and fetched again when a
token names a key they lack, at most once a minute per provider. A failed
fetch is answered with its error for 10 s before the provider is called
again. `verify_id_token` checks a token's signature and claims; O3 calls it.

Microsoft: the issuer is `https://login.microsoftonline.com/{tenant}/v2.0`,
`tenant` `common` by default, and otherwise `organizations`, `consumers` or
a tenant id. A domain is refused at start: its directory's document names
the tenant's GUID issuer, which tokens couldn't be held to. For `common` and
`organizations` the document names `.../{tenantid}/v2.0`, accepted as the
template, and a token's issuer must be it with the token's `tid`; for a
tenant id, only that tenant's issuer is accepted. `organizations` refuses
personal accounts' tokens (`tid` `9188040d-...`), and `allowed_tenants`,
when given, lists the `tid`s accepted. For `consumers`, the document may
name the personal accounts' tenant id, accepted too. A key whose JWK has
`issuer` (Microsoft's shared keys do, `{tenantid}` in it for those every
tenant shares) signs only tokens whose `iss` is that issuer with the
token's `tid`: a personal accounts' key, or another tenant's, can't vouch
for a token naming a victim tenant (the Storm-0558 class of key misuse).
This is from general knowledge of Microsoft's endpoints and is checked only
against the stand-in issuer of the tests.

The metric `una_identity_external_requests_total{kind, step, outcome}`
counts calls by the provider's kind, never its id. `GET
/admin/sign-in/providers` shows each provider, whether it is on, whether its
document and keys were fetched, and the code of the last failure.

**Discovery.** `sign_in` says `password`, `registration` (password on and
the site taking accounts) and `providers`: those configured, switched on,
and of a kind the server signs in with (`external::flows_ready`: every
kind but Apple until O6).

## O3: web sign-in and sign-up, accounts without a password

**Tables** (`migrations/20261121000310_identity_external.sql`).
`external_identities` links a provider's person to an account: `provider`
(its id in `una.toml`), `subject`, `tenant`, the email the provider last
gave and whether it called it verified, `created_at` and `last_used_at`;
unique on `(provider, subject, tenant)` with nulls not distinct, indexed on
`account_id`. Microsoft's subject is the `oid` claim and `tenant` the
token's `tid`, since an `oid` is unique only within its tenant; other
providers have no tenant (null), and a Microsoft token without a `tid`
(or one over 64 characters) is refused (`external_token_invalid`), even
from a single-tenant issuer. UNA's Azure module keys people on Graph's
`/me` `id` (the `oid`) alone and keeps no `tid`, so the importer (O9)
fills `tenant` with UNA's configured tenant when that is a tenant id; when
it is `common` or `organizations` it imports the row with a null tenant,
and the first sign-in whose `(provider, oid)` finds only such a row adopts
the token's `tid` into it (O9 builds that rule and its test). A trigger drops an account's links when it is
marked deleted, whichever path marks it (the API, the importer, SQL): the
row is kept, so the cascade never runs. `external_flows` holds a sign-in
under way: the hashes of its `state` and of the client's `flow` secret, the
nonce, the PKCE verifier sealed with the server's key, the `redirect_uri`,
the purpose (`sign_in`, `confirm` or, since O4, `link`; the last two with
their account and session), the invitation code, when it started by the server's clock
(`started_at`, `migrations/20261121000311_identity_external_flow_started.sql`),
ten minutes to live and when it was used; and, after a callback that needs
a form, the sign-up token's hash and the person's claims sealed, for 30
minutes more. The daily `identity.prune_sessions` deletes flows a day past
their time, 5,000 rows a statement for at most a minute a run (guests
start flows, so there may be many).

**Start.** `POST /auth/external/{provider}/start` (guests too) takes
`purpose`, `client`, `return_to`, `invite` and, for a confirmation with
two-factor on, `code`. It answers the provider's authorization URL (the
code flow with `state`, `nonce` and an S256 `code_challenge`; a
confirmation adds `max_age=0`, and `prompt=login` for every kind but
Google, whose documented values are only `none`, `consent` and
`select_account`), the `flow` secret and
the `redirect_uri`: `{origin}/auth/callback/{provider}`, where `origin` is
`return_to`'s (only its origin counts) or the web app's, and must be the
API's, the web app's or a CORS origin. Each origin used is registered with
the provider by the operator. A confirmation needs a session whose account
is linked to the provider (`409 external_identity_mismatch` otherwise) and
its code when two-factor is on (`422 code_required`, `401 invalid_code`),
checked here as `/me/confirm` checks it.

**Callback.** `POST /auth/external/{provider}/callback` (guests too) takes
`code`, `state` and `flow`, the secret only the client that started holds
(the web app keeps it in `sessionStorage`). It finds the flow by the
state's hash and marks it used in the same transaction, whatever comes
next; it must be unused, unexpired, of this provider, bound to this `flow`
(compared in constant time) and, for a confirmation, posted by the session
it confirms. Anything else is `401 external_state_invalid`, and no code is
exchanged: someone who sends another's browser to the callback with their
own code and state signs nobody in. The code is exchanged with the
verifier and the client secret (HTTP Basic, or in the form when the
provider's document lists only `client_secret_post`), and the id token is
held to the provider (O2's `verify_id_token`: signature, issuer, audience,
`azp`, times, the flow's nonce). A refused code or token is `401
external_token_invalid`; a provider out of reach `503
provider_unavailable`. The email comes from the id token, or from userinfo
when the token has none (its `sub` must be the token's); only `true` or
`"true"` in `email_verified` counts, and an address the server wouldn't
take is none. The answer is JSON (`ExternalResult`), never a redirect with
tokens in its URL.

**Who it is.** One function decides for every callback:

1. A confirmation: the id token must carry `auth_time` no earlier than the
   flow's `started_at` less a minute's leeway, so the person signed in at
   the provider after the confirmation began (`401 external_token_invalid`
   otherwise: the client could drop `prompt` and `max_age` from the URL,
   and a provider may ignore them and answer from the session it had, as
   OpenID Connect Core 3.1.3.7 has the client check when it sends
   `max_age`). The person must be the one linked to the confirming account
   (`409 external_identity_mismatch`), the account active (`403
   account_suspended`), and the session gets `confirmed_at` as
   `/me/confirm` gives it (`confirmed {until}`). Any account linked to the
   provider may confirm through it, one with a password too: a fresh
   sign-in there is a re-authentication as good as the password (and a
   provider trusted with the account's address could reset that password
   anyway).
2. A linked person signs in to their account, or is asked for its second
   factor (`two_factor_required`; the challenge, `method: external`, is
   completed at `/auth/2fa/verify` even with passwords off, but not once
   the provider is switched off: `403 provider_disabled`, as its callback
   would be). A suspended account is `403 account_suspended`. The link's
   `last_used_at` and email are updated.
3. No link, but an account has the email: it is linked and signed in only
   when `link_by_verified_email` is on for the provider (O2's defaults: on
   for Google, off for Microsoft and other OIDC), the provider verified the
   address and its `trust_email` holds, the account verified it too, the
   provider's address is the account's exactly but for ASCII case (citext
   also folds other letters, U+212A KELVIN SIGN to `k`, which can make
   another mailbox equal), every link the account already has vouches
   for its address (below), and the account has no password. Otherwise
   `409 external_link_required`: sign in to that account (with its
   password) and link the provider from its settings (O4), or have a
   link mailed to the address (`forgotPassword`), which resets its
   password (signing every other session out and replacing the old
   password) or, where passwords are off, recovers the account (below);
   the provider is then linked from that session.
   An unverified local account is the case this guards: someone may have
   signed up with another's address first. A password is the other: an
   address verified says who holds the mailbox, not who set the password,
   so a squatter who signed up with the owner's address and waited for the
   owner to open the verification mail would share the account with her
   once joined (O3's review, round 7). An active account is required
   (`403 account_suspended`), and with two-factor on the link is made only
   when the code passes at `/auth/2fa/verify` (it rides in the challenge),
   so someone without the second factor gets no link either.
4. Anyone else signs up, when the site takes accounts
   (`allow_registration`, else `403 registration_closed`) and the provider
   does (`allow_signup`, else `403 external_signup_off`); passwords being
   off doesn't matter. The sign-up checks run (spam, invitations, with the
   code `start` took), and a sign-up counts against `register:ip` (ten an
   hour) as `/auth/register` does, where the account is made: at the
   callback, or at the form. The account has no password, the provider's
   address, and is verified only when the provider verified it and its
   word is trusted; otherwise the verification mail goes out. Its link is
   made in the same transaction; no password is generated or mailed and
   no picture fetched. When the provider gave too little (no name, no
   email, a field the site asks at sign-up), the answer is
   `signup_required` with a token, what the provider suggests and whether
   an email is needed; the form `identity.external_signup` goes to `POST
   /auth/external/complete` with the token, which works until it succeeds
   or 30 minutes pass. An address typed there is unverified.

**Accounts without a password.** `Account.has_password` says whether there
is one. Where a password is asked of a signed-in account (`/me/email`,
`/me/password`, `/me/delete`, `/me/2fa/totp/disable`, `/me/confirm`), an
account without one confirms with its provider instead: a confirmation in
the last ten minutes stands for the password, and without one the answer
is `403 confirmation_required`. `/me/delete` takes that confirmation from
every account, and from one with two-factor on it is the only way: a
password alone doesn't delete an account with a second factor (a password
still does when two-factor is off). `/me/confirm` answers the window a
provider's confirmation opened, without stretching it. A first password is
set at `/me/password` within that window, or through the reset link as
before. Admin changes need the same recent confirmation, so an
administrator without a password confirms through their provider too.

A provider can't confirm when its tokens don't say when the person signed
in (`auth_time`): Entra ID sends it only as an optional claim added to the
ID token on the app registration (Token configuration), and Google's
sending it for `max_age=0` isn't checked against Google. So such an
account may also confirm by mail: `POST /me/confirm/email`
(`sendConfirmationEmail`) mails a link to the account's address, which
must be verified (`403 email_unverified`; an account with a password gets
`409 confirm_with_password`), and the session that asked posts its token
to `/me/confirm` as `email_token`, with its code when two-factor is on,
within 15 minutes. The token is single-use and holds the session and the
address: another session, another account, or an address changed since
gets `401 invalid_token`. Its tries count with the password's
(`password:account`), and five mails an hour may go per account. Since
settings slice S1 the same mail carries an eight-character code, typed
into the session that asked (`email_code`), for a mail read on another
device: bound to the account and that session, single use, the link's
15 minutes, five wrong codes spend it, `401 invalid_email_code`
([web-member-settings.md](web-member-settings.md), gap 5).

**Links that vouch.** A link vouches for an account's address when its
provider last said it verified that very address (ASCII case aside) and
the site takes its word (`trust_email`). A link made by signing up with an
address its provider doesn't vouch for (Microsoft without `xms_edov`, an
OIDC provider with `trust_email` off or `email_verified` false, or one
typed on the form) doesn't: whoever holds that mailbox may not be whoever is at the
provider. So a password reset, which proves the mailbox and gives its
holder the account, drops the account's links that don't vouch for its
address along with every session; and an account holding such a link is
never joined to someone by a verified email (step 3), so the mailbox's
holder resets first. Nor is an account with a password, whatever its
links: a password says nothing about who holds the address, so the
mailbox's holder signs in with it or resets it, which signs everyone else
out and replaces it, and links her provider from that session (O4). Where passwords are off, a recovery clears the password, and
a provider that links by the address joins her after it. A verification
link alone changes nothing about links: it gives nobody the account.
Someone who signed up through such a provider with their own address
keeps their link until a reset, after which they sign in with the
password, and link the provider again from their settings (O4). A reset link
also confirms the address it was mailed to (the
token holds it), as a verification link would. The account's
authenticator and recovery codes go too when the reset dropped any
link, whether or not its provider verified the link's own email (a link
to a provider removed from `una.toml` included), or when the account has
no password and this link is what confirms its address: whoever turned
two-factor on may never have proved the mailbox, and their second factor
would keep its holder out. That holds when the owner opened the
verification mail first, which confirms the address but drops nothing,
and when a squatter's own link is one her provider verified for her own
address, from which she moved the account onto the owner's
(`/me/email`). Otherwise the second factor stays, also for an address
never verified, so a phished mailbox alone doesn't take an account that
had two-factor on. When it goes, a mail tells the address
(`identity.email.two_factor_off`, keyed by the reset link so it is sent
once). A reset, and a
password change, also retire the account's open two-factor challenges,
mailed confirmations and OAuth authorization codes not yet exchanged
(`/oauth/token`), so a second step or a code someone held open doesn't
sign them back in after their sessions went; and a code is exchanged only
for an active account. Besides, a challenge from a
sign-in through a link (`/auth/2fa/verify`, `method: external`) holds the
link's id and finishes only while the account still has that link, and
no challenge finishes for an account suspended or deleted since (`403
account_suspended`, `account_not_active`).

**Recovery where passwords are off.** `forgotPassword` still mails a link
there, worded as a recovery (`identity.email.recover`, to
`{app}/recover-account?token=`), unless the account is linked to a
provider the site still offers whose link vouches for its address. Then
the mail (`identity.email.recover_with_provider`) names that provider to
sign in through and holds no link, the route answers `202` as always, and
a reset link mailed before (while passwords were on, or before the link)
is refused at `resetPassword` with `403 sign_in_with_provider`, starting
no session. A mail alone would otherwise skip the provider's own second
factor and conditional access, and still sign someone in after the
provider turned them off. `resetPassword` with a recovery token and
no password (`403 password_sign_in_off` if one is given) does what a reset
does but set a password: it confirms the address, drops the links that
don't vouch for it and every session, and clears any password the account
had, since whoever set it never proved the mailbox either and it would let
them in once passwords are on again. It then signs the holder in: `200`
with a `LoginResult` (`client` in the request picks a web or an app
session), or `two_factor_required` when the account keeps a second factor
someone who proved the address set; that challenge (`method: recovery`)
finishes at `/auth/2fa/verify` with passwords off. Signing in here, rather
than leaving the holder to a provider that links by the address (step 3),
is what gets them back in on a site none of whose providers link by email
(Microsoft's and generic OpenID Connect's defaults), and when the
recovery dropped their own unvouched link. From that session they confirm
by mail (`sendConfirmationEmail`, the address now verified) to change the
address or delete the account, or to link a provider (O4).
Only an active account is recovered (`403 account_suspended` or
`account_not_active`, the link not spent). Where passwords are on,
`resetPassword` still needs the password (`422`) and answers `204`
without a session.

**Studio.** `PUT /admin/settings/sign_in` may turn passwords off once a
provider is offered and the admin making the change is linked to one of
the providers offered (`other_way_in`): otherwise the admin making the
change might be the first one it keeps out. Accounts with only a
password link a provider from their settings first (O4), or recover by
mail afterwards. It refuses the change with `422 no_other_way_in`, also
when the same change switches the admin's last provider off.

## O4: linking and unlinking from settings

**Linking.** A signed-in account links a provider to itself with the same
two routes: `POST /auth/external/{provider}/start` with `purpose: link`,
then the callback. `start` needs a session that confirmed it's the
owner's in the last ten minutes (`403 confirmation_required`): `POST
/me/confirm` with the password (and the code, with two-factor on), or, for
an account without a password, a confirmation through a provider it is
linked to or by mail. An account already linked to the provider is `409
external_provider_linked` before the provider is asked. The flow holds the
account and the session, as a confirmation's does (the check on
`external_flows` now reads `purpose IN ('confirm', 'link')`,
`migrations/20261122000410_identity_external_link.sql`, added unvalidated and
validated by `20261122000411`), and
`flow::take` finishes it only for that session, holding the `flow` secret
its client kept: a guest, another account, the account's own other
session, or the right session without the secret get `401
external_state_invalid`, with the state spent and no code exchanged. So
someone who starts a link as themselves at the provider and sends
another's browser to the callback links nothing to the other's account.
The provider isn't asked for a fresh sign-in (no `prompt`, no `max_age`):
the session was confirmed here, and the person is whoever the provider
names.

The callback (`links::add`) never reads the email to decide whose the
person is: the viewer is signed in, the provider says who they are. With
the account's row locked, the session that started the link must still
be live (not revoked, not expired): it was when the callback came, before
the provider was called, and a reset, a new password, a removal by the
staff or a sign-out that ended it meanwhile ends its link too (`401
external_state_invalid`). Someone linked to another account stays theirs
(`409 external_identity_taken`, which says nothing of that account), an
account linked to the provider since keeps its link (`409
external_provider_linked`), a suspended account links nothing, and
otherwise the link is made and the answer is `ExternalResult`'s
`linked`, with the link as the list gives it. No session is made or
changed and no cookie set.

**One link per provider.** `external_identities` is unique on
`(account_id, provider)` (`20261122000412`, built concurrently; it leads
on the account, so the old `external_identities_account` index goes in
`20261122000413`). The build fails on a database where O3's link by email
gave an account two links to one provider; `docs/upgrade.md` ("From 0.6:
one link to a sign-in provider") has the query that finds them. A link by a verified email at sign-in (O3's step 3) is
refused for an account that has a link to the provider already
(`external_link_required`).

**The list.** `GET /me/external-identities` (`listExternalIdentities`)
answers the account's links in the order of their providers' ids, one per
provider at most: `provider`, `name` and `kind` (the id and `null` once
`una.toml` no longer has the provider), `offered`, the `email` the
provider last gave and `email_verified`, `vouches` (below), `can_remove`,
`created_at` and `last_used_at`. The provider's subject isn't sent.

**Unlinking.** `DELETE /me/external-identities/{provider}`
(`removeExternalIdentity`) needs the same recent confirmation, answers
`404` for a link the account doesn't have (another account's is never
reached: the route names only the viewer's), and keeps the last way in
(`409 last_sign_in_method`). A way in is a password where passwords sign
in (`sign_in.password`), or a link to a provider the site offers
(configured, switched on, of a kind it signs in with). So:

- with passwords off, a password doesn't count: the last link to an
  offered provider stays, whether or not the account has a password;
- a link to a provider removed from `una.toml`, switched off, or of a
  kind not signed in with yet (Apple until O6) is no way in: it may
  always go, and never counts as the other way in for another link;
- a link that doesn't vouch for the account's address counts as a way in
  like any other: it signs the person in today, though a reset by mail
  would drop it;
- a mail to the account's address (a reset, a recovery) isn't counted:
  it recovers an account, and the address may be nobody's.

An account without a password sets a first one (`/me/password`, in the
same confirmation window) or links another provider before removing its
last link. Removing a link ends the account's other sessions, its open
second steps, mailed confirmations and authorization codes, as a new
password does: which session came in through which link isn't kept, so
any of them may have.

**Locks.** Everything that changes an account's links locks the account
first and its links after: a link from settings and a removal here, a
password reset (which updates the account, then drops links), the trigger
that drops a deleted account's links, and a sign-in through a link, which
reads whose the link is, locks that account and then the link
(`resolve::find`), since it may go on to mark the address verified. A
link from settings locks only its own account: whose the provider's
person is, is read without a lock, and the unique key decides a race. A
deadlock the database still breaks (SQLSTATE 40P01) in these paths is
`409 contended`, to be tried again, not a fault.

**Limits.** An account makes five links from its settings in an hour and
removes five (`429 rate_limited` past them), counted where one is made:
each mails the account's address, which may be someone's who never
verified it. A refused attempt mails nothing and isn't counted.

**Staff.** `DELETE /admin/accounts/{id}/external-identities/{provider}`
(`removeAccountExternalIdentity`, `studio.users`, through
`require_admin_change`) removes a link for its owner: a link the wrong
person holds, a provider account lost. It may take the last way in, since
that is the case it is for; the owner then gets back in by a mail to the
address. Every session of the account ends. The audit log gets
`external_identity.remove` about the account, with the provider's id and
`last_way_in`. `GET /admin/accounts/{id}/external-identities`
(`listAccountExternalIdentities`, `studio.users`) lists an account's
links by provider, with whether each is offered and vouches for the
account's address: not the address the provider gave, its subject, or
when the link was made or last used, which say when the person was
active and would be read unaudited. `una admin
unlink-provider --email <EMAIL> --provider <ID>` does the same from the
command line, recorded as the command line's (`docs/operations.md`,
"Operator commands").

**Mail.** The account's address is told when a way in is added
(`identity.email.sign_in_method_added`: a link from settings, and a link
by a verified email at sign-in, also the one made after the second
factor) and when one is removed (`identity.email.sign_in_method_removed`
by its owner, `identity.email.sign_in_method_removed_by_staff` by the
staff or the command line), each naming the provider. The mail for a new
link is keyed by the link's id (`SendEmail::queue_once`), and every mail
job carries a key of its own, so a job that runs twice sends once. A
sign-up through a provider and a reset that drops links send neither:
the first is the account's own beginning, and the reset's mail already
went to the address.

**An address a link vouches for is verified.** When the provider verified
an address, its word is taken (`trust_email`) and the address is the
account's exactly but for ASCII case, the account's address is marked
verified (`resolve::vouch`): the rule a sign-up through the provider is
verified by, applied where a link is made from settings and where a
linked person signs in or confirms, with what the provider says then.
Nothing else is verified by it: an address the provider didn't verify,
one whose provider isn't trusted, or another address leave the account as
it was.

## Decisions

- `link_by_verified_email` defaults to on for Google and Apple, off for
  Microsoft and other OIDC providers. Microsoft's email counts as verified
  only when the optional claim `xms_edov` says so (O3's review, round 5);
  its `trust_email` then defaults to on, as every provider's does.
- Password sign-in can be turned off. Then `login`, `register`,
  `resetPassword` given a password and the second step of a password
  sign-in (`verifyTwoFactor`, for a challenge issued before) answer `403
  password_sign_in_off` (`forgotPassword` mails a recovery link instead),
  open sessions go on, and discovery says
  `password: false`. The way back is `una admin password-sign-in on`,
  which writes the setting with an audit row, as any admin change. Studio
  (`PUT /admin/settings/sign_in`) may turn passwords off only while
  another way in is offered (`external::other_way_in`: a provider is
  offered and the admin's account is linked to one of them), and answers
  `422` `no_other_way_in` otherwise. The command line
  may turn them off regardless, for a site preparing to switch.
- A secret of digits given in the environment arrives as a number, since
  the environment's values are parsed; it is refused, without its value,
  and is quoted (`'"0123"'`) or given in a file. Turning it back into text
  could lose leading zeros.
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
  kept; it is unique within a tenant, which O3 pairs with `tid`.
- Providers are listed in the order of their ids.

O3's (21 November 2026):

- Microsoft's person is `(provider, oid, tid)`: `tenant` is a column of its
  own, null for providers without tenants, and the unique key treats nulls
  as one tenant. The plan's `apple_refresh_sealed` column is left to O6,
  which reads it.
- Linking by email happens at sign-in already (the plan left it to O4), as
  O2's `link_by_verified_email` says, and only when the provider verified
  the address, its word is trusted and the account verified it too (and,
  since O3's review, round 7, has no password).
  Otherwise `external_link_required`; linking from settings is O4's.
- The callback answers JSON: the web app posts the code and state its
  callback page got. The client's `flow` secret is in the body, not a
  cookie, so the same route serves the apps (O5).
- The state is spent by its first callback, whether that one passes or
  not. Someone who learns another's state (a referrer, a log) can make
  their sign-in fail, never finish it.
- Apple isn't offered until O6: its web sign-in answers by a form post to
  the API and its client secret is signed per exchange. A configured Apple
  provider is refused at start (`403 provider_disabled`) and left out of
  discovery.
- A sign-in whose provider gave too little (no name, no usable email,
  required sign-up fields) is held on its flow for a form rather than
  failing; the provider's email, when it gave one, is the account's, and
  the form's is taken only when it gave none. A handle is never required.
- `/me/confirm` for an account without a password answers the window its
  provider's confirmation opened and never opens one itself; the routes
  that ask a password take this session's confirmation in its place.
- The provider's `locale` claim is the new account's language when it is a
  well-formed tag (and served, as for any sign-up).
- A provider switched off after a sign-in started refuses its callback
  (`provider_disabled`), and the second step of a sign-in through it, so
  turning one off ends its sign-ins at once.

From O3's review (21 November 2026):

- Pre-hijacking by provider: a link that never vouched for the account's
  address goes at a password reset, and blocks linking by email, rather
  than at email verification. Verification proves the mailbox but gives
  nobody the account, and dropping the link there would lock out someone
  who signed up through Microsoft with their own address and opened the
  mail on another device. A reset gives the account to the mailbox's
  holder, so the link goes then, with the sessions.
- A confirmation is held to the token's `auth_time` (`started_at` less the
  minute of leeway the token checks allow). Google gets no `prompt=login`
  and relies on `max_age=0`; that Google then sends `auth_time` is from
  OpenID Connect Core's rule for `max_age`, not checked against Google
  itself. If it doesn't, confirming through Google is refused, the safe
  way to fail.
- Linking by email for a two-factor account carries the person in the
  challenge's data and links when the code passes, rather than refusing
  the link.
- The flow's `started_at` is the server's clock, as the token's times are
  checked by, not the database's.

From O3's review, round 2 (21 November 2026):

- The mailbox's holder gets back in where passwords are off by the same
  mail that resets a password, as a recovery (no password set, any old one
  cleared), rather than by taking a trusted provider's verified address as
  proof at sign-in. The reset link already proves the mailbox and drops
  the links that never vouched; the recovery only leaves out the
  password, so one rule holds with passwords on and off, and no sign-in
  takes an account from anyone. The holder then needs a provider that
  links by the address to sign in. Reset links now confirm the address
  they went to, which a recovered account needs to be linked by it.
- Accounts without a password confirm by a mailed link as well as through
  their provider, since whether the provider sends `auth_time` isn't ours
  to decide (Entra ID's optional claim). The link confirms only the
  session that asked, so someone holding a borrowed session can't make the
  owner's click confirm it from another device, and the second factor is
  asked with it, as with a password. Discovery doesn't say which providers
  can confirm: the server can't know until a token arrives.
- Whether Google sends `auth_time` for `max_age=0`, and Entra ID once the
  optional claim is added, is still unchecked against the real providers:
  the tests stand in for them.

From O3's review, round 3 (21 November 2026):

- A recovery signs the mailbox's holder in (or asks the second factor),
  rather than refusing recovery where no offered provider links by email:
  the link proves the mailbox as a verification link does, and every site
  then has a way back without an operator. A reset with passwords on
  still starts no session, as before; its answer stays `204`.
- The second factor goes at a reset only when the reset is what confirms
  the address, in both modes: an account whose address was verified
  before keeps it, and a recovery asks for it. A password site's
  pre-hijacker who turned two-factor on loses it the same way.
- A challenge issued before this change (`method: external` without the
  link's id) no longer finishes: challenges last five minutes and O3
  isn't released, so nothing older is honoured.

From O3's review, round 4 (21 November 2026):

- Where passwords are off, a recovery mail starts a session only when the
  account has no vouched link left to a provider the site still offers.
  Otherwise the mail is still sent, and the route answers the same, so
  nothing tells who has an account: it names the provider to sign in
  through, with no link, and `resetPassword` refuses an older link with
  `403 sign_in_with_provider`. Signing in by mail there would skip the
  provider's MFA and conditional access and outlive the provider turning
  the person off, admins included. A link to a provider switched off, or
  one that never vouched (which the recovery drops), doesn't count, so
  those accounts still recover by mail. Studio's password switch says so
  in its help (`form.sign_in.password.help`).
- The second factor goes at a reset when the reset drops a link that
  never vouched for the address, or when the account has no password and
  the reset is what confirms the address, in both modes; not because the
  address was never verified. A mail says it went.

From O3's review, round 5 (21 November 2026):

- Microsoft's word on an email is `xms_edov`, not `email_verified`, which
  Entra ID doesn't send: an optional claim saying the address's domain is
  the tenant's own (or the address a Microsoft or Google account's), so a
  tenant can't vouch for another's address. Its `trust_email` defaults to
  on with that, so a site that adds the claim has Microsoft links that
  vouch: recovery by mail sends their accounts to Microsoft, and a reset
  keeps their second factor. Single-tenant configurations aren't treated
  as vouching by themselves; the claim is what says the domain is the
  tenant's.
- (Withdrawn in round 6.) The second factor went at a reset only for a
  dropped link that never proved any address, so one its provider
  verified (or one to a provider removed from `una.toml`) kept it.
- A link that never vouched can't be told from a squatter's, so a
  mailbox's holder clears the second factor of every account linked only
  to such a provider (Microsoft without `xms_edov`, any provider with
  `trust_email` off), and where passwords are off signs it in by mail,
  past the provider's own checks. `una.example.toml` says so next to
  `trust_email`, and Studio's help (`form.sign_in.password.help`) does.

From O3's review, round 6 (21 November 2026):

- The second factor goes at a reset whenever the reset drops a link, as
  round 4 had it, or when the account has no password and the reset is
  what confirms the address. Round 5's exception for a link its provider
  verified is withdrawn: a squatter signs up through Google with her own
  address, confirms there, moves the account onto the owner's address
  with `/me/email` and turns two-factor on, and her verified link then
  looks exactly like an owner's whose address changed away from it. The
  owner who opened the verification mail, or who resets where passwords
  are on, would have been asked for the squatter's code, with the
  squatter's link and sessions gone: nobody could reach the account or
  the address without an operator. A link to a provider removed from
  `una.toml` counts as dropped the same way.
- Recording the address, and whether it was verified, when two-factor is
  turned on doesn't tell them apart either: the squatter waits for the
  owner to open the verification mail before turning it on.

From O3's review, round 7 (21 November 2026):

- An account with a password is never linked by a verified email, whoever
  verified it: `external_link_required`, whose words say to sign in with
  the password or reset it (a reset signs every other session out and
  replaces the password). Before, a squatter who signed up with the
  owner's address and a password, once the owner opened the verification
  mail, was joined to the owner when the owner later signed in through a
  provider that links by email: both then reached the account, the
  squatter by her password, and nothing told the owner. Of the reviewer's
  two options this is the cheaper one: the other, joining only once the
  password is reset or confirmed, is linking from a signed-in session,
  which O4 builds. An account without a password is still linked as
  before: nobody signs in to it by a password, and its other ways in are
  its links, which must all vouch for the address, and its sessions
  (Not done).
- A squatter who moves a second factor onto the owner's address keeps it
  at the owner's recovery, and no rule tells her from an owner (Not done).
  Where passwords are off, she signs up through a provider that doesn't
  vouch for her own address, drops that link herself with a recovery to
  her own mailbox (the account has no password, no link and a verified
  address, hers), turns two-factor on, and moves the account onto the
  owner's address with `/me/email`. The owner opens the verification
  mail; her later recovery drops no link, finds no password, and isn't
  what confirms the address, so it asks for the squatter's code. An owner
  who recovered her own account, turned two-factor on and changed her
  address to a new one of hers, opening its mail, has exactly that
  account: no link, no password, a verified address, a second factor set
  before the address changed. Clearing the second factor whenever the
  address changed after it was set would let a phished mailbox alone take
  every such owner's account, which round 4 refused; recording the address
  at enrolment says only that it changed (round 6); and the verification
  mail is opened by whoever holds the mailbox, owner or not, from any
  device. What would tell them apart is who proved the current address
  from the session that set the second factor, which isn't kept. The
  way out is an operator's: `una admin clear-second-factor`, audited and
  mailed to the address (`docs/operations.md`, "Operator commands").

O4's (22 November 2026):

- A link's confirmation is asked when it starts, not again at its
  callback: the flow is the confirmed session's alone and lasts ten
  minutes, so a link is made at most twenty minutes after the owner
  confirmed. Asking again at the callback would fail everyone who took a
  while at the provider, after the state was spent.
- The provider isn't asked to sign the person in afresh for a link, nor
  to show its account chooser (`prompt=select_account` isn't sent): the
  person is whoever is signed in there. A wrong one is seen in the list
  and removed.
- The flow is bound as O3's are, by the `flow` secret in the body and the
  session's id on the flow, not by a cookie of its own: the same routes
  serve the apps' bearer sessions (O5), and the session is what a cookie
  would stand for.
- An account has one link to a provider, by a unique index. The routes
  name a link by its provider's id, never by a row's id or the
  provider's subject.
- `409 external_identity_taken` tells the person that someone has linked
  the provider account they just signed in to, to whom nothing. Only
  whoever holds that provider account learns it.
- The last way in: a password counts only where passwords sign in, a link
  only to a provider offered now, a mail to the address never. The staff
  may remove the last one; the owner's own route may not.
- Removing a link ends the account's other sessions (all of them, when
  the staff remove it): no record says which session a link started.
- A link that vouches verifies the account's address where it is made
  and where it signs in or confirms, by the sign-up's own rule. It isn't
  widened to an untrusted provider or to an address that only matches
  under citext's folding (the comparison is in the `C` collation).
- A link by a verified email at sign-in mails the address too: it is a
  way in the owner didn't add from their settings.
- A new password (`/me/password`) leaves the account's links, as before.
  Someone who was in the account long enough to confirm and link their
  own provider account keeps that way in until the owner removes it from
  the list, or resets by mail, which drops a link that doesn't vouch for
  the address. The mail for a new link is what tells the owner, and why
  it is sent.
- The staff's list of an account's links leaves out the provider's
  address for the person, which is personal data read under an elevation
  elsewhere (`docs/access-model.md`), the subject, and `created_at` and
  `last_used_at` (activity data, after O4's review). It says whether a
  link vouches, which tells the staff what a reset by mail would drop.
- From O4's review (22 November 2026): a link is refused when its session
  ended while the provider was answering; locks go account first
  everywhere, and a deadlock is `409 contended`; links made and removed
  from settings are counted, five an hour each per account.
- `una admin unlink-provider` exists beside the Studio route: Studio has
  no page for it until O8, and an owner whose own link the wrong person
  holds may be the one who can't sign in to remove it.

From settings slice S1 (24 November 2026, docs/web-member-settings.md,
gaps 2, 5 and 6):

- Turning two-factor on needs the session's recent confirmation, as
  turning it off did: a session someone took can no longer put their own
  authenticator in front of the owner from it alone. They need the
  password (or the provider, or the mailbox) too.
- A confirmed address stays the account's until the link mailed to the
  new one is opened. The paths in "Not done" below where a squatter moves
  an account onto the owner's address with `/me/email` now need the owner
  to open a link that wasn't sent at her asking; until then a reset or a
  recovery asked for the owner's address finds no account, and the
  squatter's own address is told of the change. An address the squatter
  never confirmed is still replaced at once, as there is no way back in
  by it to keep.
- Every change to two-factor, a new password and a new address is mailed
  to the account's address (the old one for an address), so an owner
  hears of a squatter's step while there is still a way back.

## Not done

- Native and Apple flows (O5, O6), NEO and Studio (O7, O8), the importer
  (O9). Linking and unlinking have no page in NEO or Studio yet; the web
  app's is Sign-in and security since stage 4k (below).
- A link made from settings to a provider account with another address
  than the account's (or to a provider whose word isn't taken) doesn't
  vouch, like any such link: a reset or recovery by mail drops it, and
  the account's second factor with it ("Links that vouch"). Nothing kept
  tells its owner from a squatter who linked her own provider account, so
  an owner with two-factor on who links such a provider is again
  reachable by whoever reads her mailbox. The list says which links
  vouch (`vouches`), for clients to warn before or after linking.
- Sessions don't record the link they came in through, so removing a
  link ends every other session rather than only its own.
- Whether a provider shows an account chooser for a link is its own
  choice; `prompt=select_account` could be sent where a kind documents it.
- ~~The Solid web app has no settings page for linking, and its confirm
  dialog asks only for a password~~: done in stage 4k, 24 November 2026
  ([web-member-settings.md](web-member-settings.md), "4k as built"). Its
  Sign-in and security lists every provider offered, links (`purpose:
  link`, the callback's `linked` back on the page) and removes, with the
  last way in refused before it's pressed and the vouch warning on the row;
  its confirm dialog offers the password, the account's linked providers
  (in a window of its own, or this tab) and the mailed code and link
  (`/confirm`). The provider buttons, the callback page, sign-up through a
  provider and `/recover-account` since 22 November 2026
  ([web-frame.md](web-frame.md), "Sign-in through providers"). NEO's are
  O7's.
- `external_link_required` tells a guest an account has that email, as
  `register`'s `email_taken` already does. Its words say to sign in to it
  with its password, or have a link mailed to reset the password (which
  signs it out everywhere else and replaces the old one) or, where
  passwords are off, recover it, and then to link the service in the
  account's settings.
- A recovered account whose holder has no provider that links by the
  verified address (`link_by_verified_email` off for all) is reached from
  the session the recovery starts, and links a provider from it (O4)
  after confirming by mail. NEO has no `recover-account` or `confirm`
  page yet (O7); the web app has `recover-account` and no `confirm`.
- A flow started in one tab and returning in another fails (the web app
  keeps `flow` in `sessionStorage`); the client offers to start again.
- Keys' expiry by `Cache-Control` has no test of its own: the tests can't
  move the registry's clock.
- The generated client (`neo/packages/una-rs-client`) isn't regenerated on
  this branch, since slices don't change `neo/`; it is regenerated after
  merging, before the NEO workflow's `check-generated` runs on it.
- The server-driven sign-in block doesn't hide the password form when
  passwords are off.
- A squatter whose account has a password and no link when the owner
  resets it (passwords on) keeps her second factor at that reset: one who
  typed the owner's address at sign-up, unverified, or one who signed up
  with her own, dropped her link with a reset of her own and moved the
  account onto the owner's address with `/me/email`, the owner opening
  the verification mail. Nothing shows she never proved the address,
  since the reset drops no link and the account has a password. The owner
  then needs her code, or an operator (`una admin clear-second-factor`);
  telling her apart from an owner who never verified, or who changed her
  own address, needs a record of who set the second factor up, which
  isn't kept.
- Where passwords are off, a squatter who drops her own unvouched link
  with a recovery to her own mailbox, turns two-factor on and moves the
  account onto the owner's address with `/me/email` keeps her second
  factor when the owner, who opened the verification mail, later
  recovers: the recovery drops no link, finds no password and isn't what
  confirms the address, so it asks for the squatter's code. Nothing kept
  tells her from an owner who changed her own address after turning
  two-factor on (Decisions, round 7). The owner asks the site's operators,
  who check who is asking and run `una admin clear-second-factor --email
  <address>`, which is audited and mails the address
  (`docs/operations.md`, "Operator commands"); her next recovery then
  signs her in. Without two-factor, the same account is joined to the
  owner when she signs in through a provider that links by email, and
  the squatter's open sessions go on until the owner signs them out or
  recovers the account, which ends them.
- A site whose Microsoft tokens don't carry `xms_edov` (the default
  registration), or with any provider whose `trust_email` is off, has no
  link to it that vouches for an address: a reset or recovery mail clears
  the second factor of every account linked to it, admins included, and
  where passwords are off the mail alone signs them in, past Entra's MFA
  and conditional access. Telling such an owner from a squatter needs a
  record of who proved the address when the second factor was set, which
  isn't kept. Operators add `xms_edov` (`una.example.toml`).
- An owner whose address changed away from the one her provider verified
  (`/me/email`), or whose provider was removed from `una.toml`, loses her
  second factor at a reset or recovery by mail to the account's address,
  and where passwords are off the mail alone signs her in; a mail says it
  went (`identity.email.two_factor_off`). Nothing kept tells her from a
  squatter who moved an account onto someone else's address from a link
  her provider verified for her own, and keeping it would lock that
  address's owner out. Telling them apart needs a record of who proved
  the current address (a mail opened from the session that asked, or a
  provider vouching for it) when the second factor was set, which isn't
  kept.
- Studio has no sign-in settings page yet (O8); `form.sign_in.password`
  and its help are in the catalog for it.
