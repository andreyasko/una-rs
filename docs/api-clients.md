# The API contract's checks, and what Swift and Kotlin make of it

`openapi.json` is checked four ways besides being kept current by `ci.yml`:
a lint, a Kotlin and a Swift client generated from it and compiled, and a
comparison with the document at the last release. The tooling is in `api/`,
the workflow is `.github/workflows/api.yml`, and it runs when
`openapi.json`, `api/`, `ios/`, `android/`, `docs/api-changelog.md`,
`Cargo.toml` or the workflow changes. Generated code is never committed; it
goes to `api/.build/`, which is ignored.

The same workflow tests the Swift package of the iOS app (`ios/`, on Linux;
the app itself isn't built) and tests and builds the Android app
(`android/`). The apps don't use these generated clients: their models are written
by hand (`ios/Sources/UnaCore`, `android/una-core`), with enums that keep a
value they don't know (`OpenEnum`). What follows is for a client that is
generated.

## Running them

Everything is run from `api/`. Node 24 for all of them; a JDK 17 or later
for Kotlin; Swift 5.10 or later for Swift. The last three below need no
`npm ci`: they use Node alone.

```bash
npm ci
```

```bash
npm run lint
```

```bash
npm run kotlin
```

```bash
npm run swift
```

```bash
npm run breaking
```

```bash
npm run release
```

```bash
npm test
```

| Check | Tool, pinned in | What it does |
| --- | --- | --- |
| Lint | Spectral 6.17.1, `package.json` | Lints `../openapi.json` with `.spectral.yaml`. Warnings fail. |
| Kotlin | openapi-generator 7.27.0, `openapitools.json` (its npm wrapper 2.42.2 in `package.json`) | `kotlin` generator, `jvm-ktor` library, kotlinx.serialization, kotlinx-datetime. Compiles with the Gradle wrapper the generator writes (Gradle 8.14.5, Kotlin 2.4.0, Ktor 3.5.1, all fixed by the generator version). Output: `.build/kotlin`. |
| Swift | swift-openapi-generator 1.14.4 and swift-openapi-runtime 1.13.4, `swift/Package.swift` and `swift/Package.resolved` | Copies `swift/` to `.build/swift`, generates `types` and `client` with the build plugin, and runs `swift build`. Output: `.build/swift`, with the generated sources copied to `.build/swift/generated` for reading. CI uses the `swift:6.4.2` image. |
| Breaking changes | `breaking.mjs`, no dependencies | Compares `../openapi.json` with the one at the last `v*` tag (`git show <tag>:openapi.json`) and fails for a breaking change that `../docs/api-changelog.md` doesn't name. See below. |
| Release | `release.mjs`, no dependencies | The workspace version in `../Cargo.toml`, `info.version` and the changelog's headings agree. See below. |
| `npm test` | `node --test` | The two scripts' own tests, `breaking.test.mjs` and `release.test.mjs`. |

The first Swift run builds the generator from source (about five minutes
here); later runs take about a minute. Kotlin takes about two minutes.

### What the generators read

Neither generator reads `openapi.json` itself. `prepare.mjs` writes two
copies:

- `.build/openapi.json`, for Kotlin: the document with any **shims** that
  paper over things a generator refuses. There are none today. A shim that
  no longer changes anything fails the run, so it gets deleted when the
  document is fixed.
- `.build/openapi.swift.json`, for Swift: the same, with every nullable
  reference rewritten into a form swift-openapi-generator understands (S1).
  That is a translation for one generator and stays unless the document's
  nullable style changes.

The lint always reads the real document.

### Ratchets

A client that compiles can still be wrong, so each script also counts what
it knows is wrong and fails when the count changes in either direction:

- `kotlin.sh`, `UNTYPED=0`: properties and request bodies typed
  `kotlin.Any` (K2). Open JSON schemas and empty `NoData` payloads map to
  `kotlinx.serialization.json.JsonElement` and `JsonObject`, so every
  generated property compiles and serializes cleanly with
  `kotlinx.serialization`.
- `swift.sh`, `SKIPPED=0`: schemas the Swift generator skipped. Reading the
  document untranslated it skips the nullable references (S1).

When a field gets a type, lower `UNTYPED` in the same commit.

## The comparison with the last release

`breaking.mjs` holds the "breaking" list of
[api-versioning.md](api-versioning.md) as far as the document can show it.
It walks the operations of both documents, not the schemas, because the
same change is breaking in one direction and harmless in the other: a
field that goes from an answer breaks a reader, a field that becomes
required breaks a writer.

| Finding | In | Fires when |
| --- | --- | --- |
| `operation-removed` | | a method and path is gone |
| `parameter-removed`, `parameter-required` | requests | a query or header parameter is gone, or must now be sent |
| `body-required` | requests | a body must now be sent, or a content type is no longer taken |
| `field-removed` | both | a property is gone. In a request that matters because a strict body refuses it |
| `field-optional`, `field-nullable` | answers | a property that was always sent can be left out, or can be `null` |
| `field-required`, `field-not-nullable` | requests | a property must now be sent, or no longer takes `null` |
| `retyped` | both | the type changed. A request may widen (`integer` to `number`, or one more type); an answer may gain a type it didn't state. An array's `items` and a map's `additionalProperties` count: an answer that stops stating them, or a request that starts to, is retyped |
| `enum-removed` | both | a value is gone |
| `enum-added` | requests | a field that took any value, as a bare type or an open enum, takes a fixed set |
| `body-strict` | requests | a body that ignored a field it didn't know has `additionalProperties: false` |
| `member-removed` | both | a member of a union is gone |
| `status-removed` | answers | a `2xx` status or its content type is gone |
| `guests-refused` | | `security` no longer has `{}` |

What it deliberately lets through: anything new and optional, a new value
of an enum, a new member of a union, an answer's field that becomes
required, descriptions, examples, tags, `operationId` and `x-una-*`.

The document has been written three ways since 0.2, and the comparison
reads them as one so that a change of style is not a finding:

- **The prefix.** Up to 0.4 every path starts with `/api/v1`; since 0.5b it
  is in `servers`. Operations are matched by the full path, with the
  `servers` prefix put back, and without the names of path parameters. A
  route that moves to another version prefix is therefore an
  `operation-removed`.
- **Nullables.** `type: [T, "null"]`, `oneOf` with a `null` member, and (up
  to 0.4) a property of an answer left out of `required` all mean "can be
  empty".
- **Unions.** 0.4 wrote inline members with no discriminator; 0.5c names
  them and adds a mapping. A member is known by its tag's value in both.
  An object that became a union (`Notification`, `Change`, `ResolvedBlock`)
  is compared by what every member has.
- **Open enums.** `anyOf: [{$ref: <enum>}, {type: string}]`, the form L5
  suggests, is read as that enum, so opening one is not a retyping.

A finding is allowed by the changelog: a top-level bullet that starts
`- **Breaking`, above the heading of the release compared with, naming the
finding in backticks after the word `Allows:`, which closes the bullet
(`... Allows: `` `Thing.cover` ``, `` `GET /things` ``.`). Backticks before
`Allows:` are prose and allow nothing, so an entry that only mentions a
schema doesn't excuse later changes to it. An operation is named
`` `METHOD /path` `` (with or without `/api/v1`, parameters by any name) or
by its `` `operationId` ``; a field `` `Schema.field` ``; an enum value or a
union member `` `Schema.value` ``; and `` `Schema` `` alone allows
everything in that schema, so name the field where one field changed. A
bare field name allows nothing, since it would allow the same name
everywhere. The script prints the bullet to add for each finding it doesn't
find.

To compare other documents:

```bash
node breaking.mjs --base v0.2.0 --head /tmp/openapi-0.3.json
```

`--base` is a file or a git ref. The checkout needs its tags; CI fetches
them with `fetch-depth: 0`, and the script fails rather than pass without
one.

## The release check

`release.mjs` fails when:

- `info.version` in `openapi.json` is not the workspace version;
- the changelog has no `## X.Y.Z (D Month YYYY)` heading for that version;
- the version is ahead of the last tag and `## Unreleased` still has
  entries, which is what forces the rename to a dated heading when the
  version is raised;
- with `--tag vX.Y.Z`, the tag is not `v` plus the version;
- an operation's `x-una-deprecation` is new since the last release (on a
  tag push, the release before) and its `deprecated` date is earlier than
  the date in the version's heading. The six months of notice count from
  the release, and the guardrail in `bin/una/tests/guardrails.rs` measures
  them from this date, so it can't be written in the past;
- a deprecation that release already carried has another `deprecated`
  date or an earlier `sunset`.

It runs on pull requests with the comparison, so a pull request that raises
the version is where a missing section shows. `.github/workflows/release.yml`
runs both again when a `v*` tag is pushed, comparing with the tag before.

## The lint

Spectral, because the project rules are JSONPath selectors with a built-in
function each; the one rule that needs code is ten lines in
`api/functions/nullLast.js`. Redocly's configurable rules can't select
"every `type` keyword at any depth", so the same rules there would be a
plugin.

The ruleset extends `spectral:oas` (its recommended rules) and adds:

| Rule | Holds |
| --- | --- |
| `una-operation-id` | Every operation has an `operationId`. |
| `una-operation-tag` | Every operation has exactly one tag. |
| `una-operation-security` | Every operation has `security`. |
| `una-operation-default-response`, `una-default-response-is-a-problem` | Every operation has a `default` response, and it is `application/problem+json`. |
| `una-null-last` | A nullable with a type is `type: [<type>, "null"]`. A nullable reference is `oneOf: [{$ref}, {type: "null"}]`, with `null` once and last. |
| `una-no-nullable-keyword` | No OpenAPI 3.0 `nullable`. |
| `una-paths-relative-to-servers`, `una-servers-versioned` | No path starts with `/api`; the one server is `/api/v1`. |

Each was checked against a deliberately broken copy of the document and
fires once per break.

Recommended rules turned off:

| Rule | Why it's off |
| --- | --- |
| `operation-description` | 417 of the 444 operations have no description. |
| `info-contact` | The document names no contact address. |
| `operation-success-response`, for `GET /realtime` only | It answers `101`, never 2xx. |

## Findings

What is still wrong or awkward in a generated client. `S` is Swift, `K`
Kotlin, `U` both (unions), `L` the document itself. The ids have gaps where a
finding was fixed. All of this is from generating, compiling and reading the
clients; none was run against a server.

### The document

| # | What | Way out |
| --- | --- | --- |
| L5 | Enums are closed in both clients: a value the client wasn't built with fails the whole decode. A new `ProblemCode` from a newer server makes an older app unable to read the problem at all. | Document `Problem.code` as `anyOf: [{$ref: ProblemCode}, {type: string}]`, or as a plain string with the enum published beside it. Swift turns the `anyOf` into a struct with both; check Kotlin before choosing. |
| L6 | Most operations spell out their problem responses inline, though `components.responses` has `Problem`, `Unauthenticated` and `Unavailable`. Swift generates a struct per operation and status, so its operations file is very large. | Refer to the shared responses. |

### Nullables

A nullable with a type is `type: [T, "null"]`, which both generators read.
A nullable reference is `oneOf: [{$ref}, {type: "null"}]`.

| # | What | Way out |
| --- | --- | --- |
| S1 | **Swift drops every nullable reference.** swift-openapi-generator 1.14.4 warns `Schema "null" is not supported ... skipping` and leaves the whole property out of the struct. The build passes. | `prepare.mjs` translates them for Swift, and CI builds the translated copy. An app that generates from `openapi.json` itself needs the same translation. |
| S2 | In Swift a required nullable and an optional property are the same `T?`. Reading is fine. Writing loses the difference between leaving a field alone and clearing it: a `nil` is omitted from the body. This matters for the properties that are both optional and nullable, which are the `PATCH` bodies: `AgentChanges`, `RoleChanges`, `UpdateProfileRequest`, `FileItemChanges` and the rest. | None in the document that Swift's generator honours. A Swift app sends those bodies by hand, or the API accepts a second way to clear (an explicit `clear: ["field"]` list). |
| K1 | The same in Kotlin: `val name: String? = null`, and the client's `Json` has default settings, so whether a `null` is written depends on `encodeDefaults`, for every field at once. | As S2. |

What each generator does with each way of writing a nullable property
(small test document, both generators run):

| Form | Swift | Kotlin |
| --- | --- | --- |
| `type: ["string", "null"]`, also with `format` (the document's, for a type) | `String?`, `Date?` | `String?`, the date type `?` |
| `type: ["array", "null"]` with `items` (the document's) | `[P]?` | `List<P>?` |
| `oneOf: [{$ref}, {type: "null"}]` (the document's, for a reference) | property dropped | `P?` |
| `oneOf: [{type: string}, {type: "null"}]` | property dropped | `String?` |
| `oneOf: [{type: "null"}, {$ref}]` | property dropped | `P?` |
| `anyOf: [{$ref}, {type: "null"}]` | property dropped | `P?` |
| a plain `$ref`, property not in `required` | `P?`, and it decodes `null` | `P? = null` |
| `allOf: [{$ref}]`, property not in `required` | a wrapper struct with `value1` | `P? = null` |

A reference written as an optional property would work in both without
translation. It could then no longer be `required`, and the TypeScript client
would see `T | undefined` where it now sees `T | null`. Translating for Swift
keeps the document as it is.

### Unions

Every union in the document is a `oneOf` of `$ref`s to named members, with a
discriminator and a `mapping`. It is the standard form, it is right in Swift
(`case route(Route)`, `case url(Url)`, switched on the tag), and it is what
the TypeScript generator narrows on.

| # | What | Way out |
| --- | --- | --- |
| U1 | **Kotlin's unions don't decode.** openapi-generator emits a `sealed class` with every member's fields `abstract` and no subclasses: the members don't extend it. It compiles and is unusable. | No document shape fixes it with this generator. Hand-written sealed classes mapped in with `--type-mappings` and `--import-mappings`, the generator's templates overridden, or another generator (Fabrikt is the usual suggestion for kotlinx sealed interfaces; untested here). Until one of those is done, the Kotlin check passing does not mean the unions work. |

What each generator does with each union shape (small test document):

| Shape | Swift | Kotlin (`jvm-ktor` and `multiplatform`, kotlinx.serialization) |
| --- | --- | --- |
| `oneOf` of `$ref`s, `discriminator` with `mapping`; tag as a one-value `enum` or as `const` (the document's) | enum `case route(Route)`, `case url(Url)`, switched on the tag: **right** | a `sealed class` with every member's fields `abstract` and no subclasses. Compiles, unusable |
| `oneOf` of `$ref`s, no discriminator | enum `case Route(Route)`, `case Url(Url)`; decodes by trying each | one data class with all fields required: wrong |
| `oneOf` of inline objects, no discriminator | enum `case1`, `case2`; decodes by trying each | one data class with all fields required: wrong |
| `oneOf` of inline objects, `discriminator` | enum with no cases: wrong | the same empty sealed class |
| a base schema with the discriminator, members `allOf: [{$ref: Base}, {...}]` | plain structs, each member a pair `value1`/`value2`, no union type: wrong | `sealed class Base`, `data class BRoute(...) : Base()`: the right shape, but the subclasses carry no `@SerialName` for the mapping value and `type` is both the class discriminator and a property, so kotlinx.serialization would reject or mis-tag them. Compiles; not run |

### Untyped values

Some values are any JSON by nature: a form's and a settings group's JSON
Schema, a settings group's value, a block's `params`, `AuditEntry.details`,
`RunInfo.tool_calls`. Swift gives them `OpenAPIValueContainer` (any JSON) or
`OpenAPIObjectContainer` (any object), which hold the value and need casting.

| # | What | Way out |
| --- | --- | --- |
| K2 | Kotlin's own choice for them is `@Contextual kotlin.Any`, which compiles and **throws when serialized or deserialized**. `kotlin.sh` maps them to `JsonElement` and `JsonObject` instead, and `UNTYPED=0` holds it. | A Kotlin app that generates its own client passes the same `--type-mappings` and `--import-mappings`. |
| K3 | `additionalProperties: true` on a property makes Kotlin emit `@Contextual Map<String, Any>`, which **crashes the Kotlin 2.4.0 compiler** (`IrGenerationExtensionException` in the serialization plugin). The document has none. | For "any JSON object", write `type: object`, which the mapping above covers. |

### Smaller things

| # | What | Way out |
| --- | --- | --- |
| K4 | Kotlin marks every enum-typed and date-typed property `@Contextual`. Enums are generated `@Serializable`, so those work; `kotlin.time.Instant` needs a contextual serializer the app registers, or decoding any timestamp throws. | A Kotlin app registers the serializer. |
| K5 | Every Kotlin operation is generated with `requiresAuthentication = true`, those guests may call included. | None needed if the client only attaches credentials when it has them; worth a test in whichever app first uses it. |
| K6 | Kotlin types `chatWithAgent` as `HttpResponse<Unit>` (the event stream is lost) and `connectRealtime` as `HttpResponse<Problem>`. Swift gives the first an `HTTPBody` to read, which is right, and the second a `switchingProtocols` case. | Write both by hand. [realtime.asyncapi.yaml](realtime.asyncapi.yaml) describes the socket's frames. |
| K7 | A property named `values` is renamed `propertyValues`, and `data` and `value` need backticks. | Cosmetic. |
| S4 | Swift prefixes `type` (`_type`), and enum cases `public` and `private` (`_public`, `_private`). | Cosmetic. |
| S5 | Swift's default date decoding rejects fractional seconds. Not checked against what the server sends. | If the server sends fractions, a Swift app sets `dateTranscoder: .iso8601WithFractionalSeconds` in the client's configuration. |

`Id` comes out as `String` in both, 64-bit counts as `Long`/`Int64`, and the
header parameters (`Idempotency-Key`, `If-None-Match`) are optional arguments
on the operations that take them.

## Values a client wasn't built with

[api-versioning.md](api-versioning.md) lets a server add a field, a value
of an enum, a member of a union and a problem `code` in any release, and
asks clients to tolerate them. This is what each generated client does when
a newer server sends one, from reading the generated code. None of it was run
against a server.

| A newer server sends | TypeScript (openapi-typescript 7, openapi-fetch) | Swift (swift-openapi-generator 1.14.4) | Kotlin (openapi-generator 7.27.0, kotlinx.serialization) |
| --- | --- | --- | --- |
| a field the client doesn't know | kept on the object, untyped | ignored, except in the schemas with `additionalProperties: false`, which throw (`ensureNoAdditionalProperties`) | **throws** with the client's default `Json`, which the generated `ApiClient` installs nothing over |
| a value of an enum it doesn't know | arrives as the string it is; the type says it can't | **throws** `DecodingError.dataCorrupted` for the whole body: enums are `@frozen enum ...: String` with no other case | **throws** `SerializationException` for the whole body: `enum class` with a `@SerialName` per entry and no fallback |
| a problem `code` it doesn't know | the same: a string | **throws**, so the app can't read the problem at all (`Problem.code` is `ProblemCode`) | **throws**, the same way (`val code: ProblemCode`) |
| a member of a union it doesn't know (a new notification `kind`, block `kind`, sync `type`) | arrives as it is; narrowing on the tag finds no branch | **throws** `unknownOneOfDiscriminator`, for the whole body, a page of notifications included | the unions don't decode at all (U1) |

**TypeScript.** `schema.ts` is types only and openapi-fetch checks nothing
at run time, so nothing fails to decode. The risk is in the code that reads
the value: a `switch` with no `default`, or a `Record<Schema<'X'>, ...>`
lookup that answers `undefined`. `Open<T>` in `una-rs-client` is the type
for such a place: `Open<Schema<'Visibility'>>` is the known values or any
other string, so the compiler asks for the fallback. Unions are narrowed
on their tag with a final `else`. NEO's forms look a problem's `code` up
in the catalog (`problem.<code>`) and fall back to a generic message
(`say` in `neo/packages/app/components/una-rs/form.tsx`).

**Swift.** Three things to do, none done in the generated client:

- Open the enums in answers. The generator has no "unknown case" option;
  what it understands is `anyOf: [{$ref: <enum>}, {type: string}]`, which
  becomes a struct with `value1: <enum>?` and `value2: String?`. That can
  be a translation in `api/prepare.mjs` for the Swift copy only, as the
  nullables are (S1), for every enum reachable from an answer; or
  `Problem.code` alone can be written that way in the document itself
  (L5), which also changes what TypeScript and Kotlin generate.
- Drop `additionalProperties: false` from the Swift copy for schemas that
  only appear in answers, such as the notification payloads (`NoData`,
  `ReactionNote`, `CommentNote`, `GroupNote`, `RepostNote`,
  `DiscussionReplyNote`) and `SplashText`. The server is strict about them
  when it makes them; a client has no reason to be when it reads them.
- Unions can't be opened by the generator. An app decodes a list of
  notifications, blocks or changes item by item and skips the ones that
  throw, instead of decoding the page in one call.

**Kotlin.** Two things to do, neither done or tried:

- `enumUnknownDefaultCase=true` in `kotlin.sh`'s `--additional-properties`
  adds an `unknown_default_open_api` entry to every enum. Whether the
  kotlinx.serialization templates of 7.27.0 make decoding fall back to it
  has to be read from the regenerated `Visibility.kt`; if it only adds the
  entry, the fallback needs `coerceInputValues`, which works only for
  properties with a default.
- The app passes its own `Json` through `httpClientConfig`:
  `Json { ignoreUnknownKeys = true; coerceInputValues = true; explicitNulls = false }`.
  Without `ignoreUnknownKeys` every new field of an answer is a failure.

**The test** that feeds each client an answer with an extra field, an
unknown enum value and an unknown problem code isn't written. It needs
`swift test` and `./gradlew test` (a test target in `api/swift/Package.swift`,
a test source copied into `.build/kotlin` after generation), and for
TypeScript a runner that can load NEO's readers, which import
`react-native`. With the document and settings as they are, the Swift and
Kotlin tests would fail on the enum and on the problem code; they belong in
the change that makes the two clients open.

Decisions still to make:

- **Kotlin's unions (U1).** Either hand-write the sealed classes over the
  generated members, or generate Kotlin with another tool.
- **Unknown members.** The unions are closed, and a newer server can send a
  kind an older client doesn't know. Clients must decode leniently and skip
  it; neither generator does that by default.
- **Open enums (L5)**, `ProblemCode` above all: the same problem, with
  the ways out above.
- **Clearing a field in `PATCH` (S2, K1):** absent and `null` mean
  different things and neither generated client can say both.
