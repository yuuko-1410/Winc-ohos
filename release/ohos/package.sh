#!/usr/bin/env bash
# Build and stage a signed HarmonyOS HAP for release.
#
# Requires the HarmonyOS SDK/native NDK, `devecocli`, and a signing configuration in
# ohos/build-profile.json5. Rust is rebuilt by ohos/build-rust.sh unless OHOS_SKIP_RUST=1.
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

version="$(node release/common/version.mjs)"
product="${OHOS_PRODUCT:-default}"
mode="${OHOS_BUILD_MODE:-debug}"
out="${OHOS_OUT_DIR:-$root/release/out/ohos}"
devecocli="${DEVECOCLI:-}"

fail() { echo "package-ohos: $*" >&2; exit 1; }

if [[ -z "$devecocli" ]]; then
  devecocli="$(command -v devecocli || true)"
fi
if [[ -z "$devecocli" ]]; then
  for candidate in "$HOME/.harmonybrew/bin/devecocli" "$HOME/.local/bin/devecocli"; do
    if [[ -x "$candidate" ]]; then
      devecocli="$candidate"
      break
    fi
  done
fi
[[ -x "$devecocli" ]] || fail "devecocli not found; set DEVECOCLI or install HarmonyOS command line tools"

if [[ "${OHOS_SKIP_RUST:-0}" != "1" ]]; then
  "$root/ohos/build-rust.sh"
fi

# Keep the HAP's displayed version in sync with VERSION while packaging, then restore the file.
app_json="$root/ohos/AppScope/app.json5"
backup="$(mktemp)"
cp "$app_json" "$backup"
trap 'cp "$backup" "$app_json"; rm -f "$backup"' EXIT
node -e '
const fs = require("fs");
const file = process.argv[1];
const version = process.argv[2];
const match = /^(\d+)\.(\d+)\.(\d+)/.exec(version);
const name = match ? `${match[1]}.${match[2]}.${match[3]}` : version;
const code = match
  ? Number(match[1]) * 1000000 + Number(match[2]) * 1000 + Number(match[3])
  : 1000000;
let text = fs.readFileSync(file, "utf8");
text = text.replace(/"versionCode"\s*:\s*\d+/, `"versionCode": ${code}`);
text = text.replace(/"versionName"\s*:\s*"[^"]*"/, `"versionName": "${name}"`);
fs.writeFileSync(file, text);
' "$app_json" "$version"

(
  cd "$root/ohos"
  "$devecocli" build --product "$product" --modules entry --build-mode "$mode"
)

hap="$root/ohos/entry/build/$product/outputs/$product/entry-default-signed.hap"
if [[ ! -f "$hap" ]]; then
  hap="$(find "$root/ohos/entry/build" -type f -name 'entry-default-signed.hap' -print | head -n 1 || true)"
fi
[[ -n "$hap" && -f "$hap" ]] || fail "signed HAP not found under ohos/entry/build"

if command -v unzip >/dev/null 2>&1; then
  unzip -l "$hap" | grep -q 'libs/arm64-v8a/libwinc_ohos.so' \
    || fail "HAP does not contain libs/arm64-v8a/libwinc_ohos.so"
fi

mkdir -p "$out"
dest="$out/Winc-$version-ohos-arm64.hap"
cp -f "$hap" "$dest"
echo "packaged $dest ($(du -h "$dest" | cut -f1))"
if command -v sha256sum >/dev/null 2>&1; then
  sha256sum "$dest"
elif command -v shasum >/dev/null 2>&1; then
  shasum -a 256 "$dest"
fi
