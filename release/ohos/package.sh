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
unsigned="${OHOS_UNSIGNED:-0}"
devecocli="${DEVECOCLI:-}"
hvigorw="${HVIGORW:-}"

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
if [[ -z "$devecocli" ]]; then
  if [[ -z "$hvigorw" ]]; then
    hvigorw="$(command -v hvigorw || true)"
  fi
  if [[ -z "$hvigorw" ]]; then
    for candidate in "$HOME/.harmonybrew/bin/hvigorw" "/opt/command-line-tools/bin/hvigorw"; do
      if [[ -x "$candidate" ]]; then
        hvigorw="$candidate"
        break
      fi
    done
  fi
fi
if [[ -z "$devecocli" && -z "$hvigorw" ]]; then
  fail "neither devecocli nor hvigorw found; set DEVECOCLI/HVIGORW or install HarmonyOS command line tools"
fi
# Avoid executability checks failing on wrappers invoked by relative PATH entries.
if [[ -n "$devecocli" && ! -x "$devecocli" && ! -f "$devecocli" ]]; then
  fail "devecocli not runnable: $devecocli"
fi

if [[ "${OHOS_SKIP_RUST:-0}" != "1" ]]; then
  "$root/ohos/build-rust.sh"
fi

# Keep the HAP's displayed version in sync with VERSION while packaging, then restore all
# temporary project edits when the script exits.
app_json="$root/ohos/AppScope/app.json5"
profile="$root/ohos/build-profile.json5"
template="$root/release/ohos/build-profile.unsigned.json5"
app_backup="$(mktemp)"
cp "$app_json" "$app_backup"
profile_backup=""
profile_created=0
if [[ "$unsigned" == "1" ]]; then
  [[ -f "$template" ]] || fail "missing unsigned build profile template: $template"
  if [[ -f "$profile" ]]; then
    profile_backup="$(mktemp)"
    cp "$profile" "$profile_backup"
  else
    profile_created=1
  fi
  cp "$template" "$profile"
else
  [[ -f "$profile" ]] || fail "ohos/build-profile.json5 is missing; create a local signing profile or set OHOS_UNSIGNED=1"
fi
cleanup() {
  cp "$app_backup" "$app_json"
  rm -f "$app_backup"
  if [[ "$unsigned" == "1" ]]; then
    if [[ "$profile_created" == "1" ]]; then
      rm -f "$profile"
    elif [[ -n "$profile_backup" ]]; then
      cp "$profile_backup" "$profile"
      rm -f "$profile_backup"
    fi
  fi
}
trap cleanup EXIT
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
  if [[ -n "$devecocli" ]]; then
    "$devecocli" build --product "$product" --modules entry --build-mode "$mode"
  else
    if command -v ohpm >/dev/null 2>&1; then
      ohpm install --all
    fi
    "$hvigorw" assembleHap --mode module \
      -p "module=entry@$product" \
      -p "product=$product" \
      -p "buildMode=$mode" \
      --no-daemon --stacktrace
  fi
)

if [[ "$unsigned" == "1" ]]; then
  hap_name="entry-default-unsigned.hap"
else
  hap_name="entry-default-signed.hap"
fi
hap="$root/ohos/entry/build/$product/outputs/$product/$hap_name"
if [[ ! -f "$hap" ]]; then
  hap="$(find "$root/ohos/entry/build" -type f -name "$hap_name" -print | head -n 1 || true)"
fi
[[ -n "$hap" && -f "$hap" ]] || fail "HAP not found under ohos/entry/build ($hap_name)"

if command -v unzip >/dev/null 2>&1; then
  unzip -l "$hap" | grep -q 'libs/arm64-v8a/libwinc_ohos.so' \
    || fail "HAP does not contain libs/arm64-v8a/libwinc_ohos.so"
fi

mkdir -p "$out"
if [[ "$version" == *ohos* ]]; then
  platform="arm64"
else
  platform="ohos-arm64"
fi
if [[ "$unsigned" == "1" ]]; then
  platform="$platform-unsigned"
fi
dest="$out/Winc-$version-$platform.hap"
cp -f "$hap" "$dest"
echo "packaged $dest ($(du -h "$dest" | cut -f1))"
if command -v sha256sum >/dev/null 2>&1; then
  (cd "$out" && sha256sum "$(basename "$dest")" > "$(basename "$dest").sha256")
elif command -v shasum >/dev/null 2>&1; then
  (cd "$out" && shasum -a 256 "$(basename "$dest")" > "$(basename "$dest").sha256")
fi
if [[ -f "$dest.sha256" ]]; then
  cat "$dest.sha256"
fi
