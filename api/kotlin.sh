#!/usr/bin/env bash
# Generates a Kotlin client from openapi.json and compiles it.
# Needs a JDK (17 or later) on PATH; Gradle comes from the generated wrapper.
# The result goes to api/.build/kotlin, which is ignored.
set -euo pipefail
cd "$(dirname "$0")"

# How many properties and request bodies come out as `kotlin.Any`. They
# compile, and fail when used: kotlinx.serialization has no serializer for
# `Any`. docs/api-clients.md, finding K2. Open JSON values and empty `NoData`
# objects map to `kotlinx.serialization.json.JsonElement` / `JsonObject`, so
# this stays 0.
UNTYPED=0
out=.build/kotlin
rm -rf "$out"
node prepare.mjs
# skipFormModel=false: a schema used only as a form body (OneClickUnsubscribe,
# the RFC 8058 one-click unsubscribe) is skipped by default, while the
# jvm-ktor template still imports it, so the client didn't compile.
npx openapi-generator-cli generate \
  --global-property skipFormModel=false \
  --input-spec .build/openapi.json \
  --generator-name kotlin \
  --library jvm-ktor \
  --type-mappings object=JsonObject,AnyType=JsonElement \
  --import-mappings JsonObject=kotlinx.serialization.json.JsonObject,JsonElement=kotlinx.serialization.json.JsonElement \
  --additional-properties=serializationLibrary=kotlinx_serialization,dateLibrary=kotlinx-datetime,packageName=una.api,enumPropertyNaming=UPPERCASE,omitGradleWrapper=false \
  --output "$out" "$@"
cd "$out"
chmod +x gradlew
./gradlew --no-daemon --console=plain compileKotlin

untyped=$((grep -rhoE '(val `?[A-Za-z]+`?|body): kotlin\.Any' src/main/kotlin || true) | wc -l | tr -d ' ')
echo "$untyped untyped values in the Kotlin client (expected $UNTYPED)"
if [ "$untyped" -ne "$UNTYPED" ]; then
  grep -rnE '(val `?[A-Za-z]+`?|body): kotlin\.Any' src/main/kotlin | cut -c1-160 >&2
  echo "Set UNTYPED in api/kotlin.sh to $untyped if that is fewer; if it is more, the document got worse for Kotlin." >&2
  exit 1
fi
