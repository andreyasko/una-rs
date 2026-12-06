# unars-ios (`ios/`)

Native Swift 6 + SwiftUI fat client for `una-rs` driven by zero-DB Hot Mode configuration (`GET /api/v1/configuration/client`), tolerant open-string enum decoding, universal server-driven page/block/form renderers, dynamic runtime content types, shake-to-open Operator Console, and `una-sync-ffi` UniFFI offline sync.

## Packages & Targets

- **`UnaCore` (`ios/Sources/UnaCore`)**: Cross-platform Foundation library (runs on macOS, iOS 17+, and Linux `swift:6.4.2` CI) containing tolerant `OpenEnum` decoding, `UnaAPIClient`, 4-tier Hot Mode `AppConfigStore` (disk cache → bundled defaults → live `If-None-Match`/`304` → `config.changed` realtime frames), `OfflineSyncStore` bridge, Keychain `TokenStore`, and `FixturePlatform`.
- **`UnaUI` (`ios/Sources/UnaUI`)**: SwiftUI 17+ views on the unified UNA sizing grid (`44 pt` regular touch anchor, `20–320 pt` avatars, `4 pt` spacing): `UnaRootView`, `UNAPageView`, `BlockContentView`, `UNAFormView`, `FeedScreen`, `CustomTypesScreen`, and shake-to-open `OperatorConsoleView`.
- **`App` (`ios/App`, `ios/project.yml`)**: XcodeGen iOS app target (`io.unacms.unars`).

## Commands

```bash
# 1. Static guardrails (no closed wire Codable enums, no try!/as!/fatalError)
node ios/scripts/lint.mjs --self-test
node ios/scripts/lint.mjs

# 2. SwiftPM unit + Hot Mode + FixturePlatform tests (macOS or Linux)
cd ios && swift test

# 3. Generate Xcode project and build for iOS Simulator (macOS + Xcode + XcodeGen)
cd ios && xcodegen generate
xcodebuild -project ios/UnaRS.xcodeproj -scheme UnaRS -destination 'generic/platform=iOS Simulator' build

# 4. Optional: build una-sync-ffi XCFramework for iOS Simulator
bash ios/scripts/build-xcframework.sh
```

By default in debug builds, the app connects to `http://127.0.0.1:8090` (your local `una serve --with-worker`). Pass `--fixture` (or toggle **Use In-Process Fixture** inside the Operator Console via the terminal toolbar icon or by shaking the device) to run completely offline against `FixturePlatform`.
