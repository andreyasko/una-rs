# unars-android (`android/`)

Native Kotlin + Jetpack Compose (Material 3) fat client for `una-rs` driven by zero-DB Hot Mode configuration (`GET /api/v1/configuration/client`), wire-tolerant `OpenEnum` decoding, universal server-driven page/block/form renderers, dynamic runtime content types, Operator Console, and `una-sync-ffi` UniFFI offline sync.

## Modules

- **`:una-core` (`android/una-core`)**: Pure Kotlin/JVM library containing `OpenEnum<K>`, `UnaApiClient`, 4-tier Hot Mode `AppConfigStore` (disk cache → bundled defaults → live `If-None-Match`/`304` → `config.changed` realtime frames), `OfflineSyncStore` bridge, `TokenStore`, and `FixturePlatform`.
- **`:app` (`android/app`)**: Jetpack Compose Material 3 app (`io.unacms.unars`, minSdk 26, targetSdk 36) on the unified UNA sizing grid (`48 dp` Android touch floor, `20–64 dp` avatars, `4 dp` spacing), defaulting to `http://10.0.2.2:8090` (Android Emulator → host `una serve --with-worker`).

## Commands

```bash
# 1. Static guardrails (no closed @Serializable enum classes, no !!, no TODO())
node android/scripts/lint.mjs --self-test
node android/scripts/lint.mjs

# 2. Pure Kotlin/JVM core unit + Hot Mode + FixturePlatform tests
cd android && ./gradlew :una-core:test

# 3. Build Android Debug APK
cd android && ./gradlew :app:assembleDebug

# 4. Optional: build una-sync-ffi arm64-v8a JNI library + Kotlin UniFFI bindings
bash android/scripts/build-jni.sh
```
