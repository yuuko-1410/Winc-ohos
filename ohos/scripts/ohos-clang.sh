#!/bin/sh
set -eu
if [ -z "${OHOS_NDK:-}" ]; then
  for cand in \
    "$HOME/.harmonybrew/Cellar/ohos-sdk-native"/* \
    "$HOME/DevEco/Sdk"/*/openharmony/native \
    "$HOME/DevEco/Sdk"/*/native \
    "${DEVECO_SDK_HOME:-}/"*/*/native \
    "${DEVECO_SDK_HOME:-}/"*/native; do
    if [ -x "$cand/llvm/bin/clang" ] && [ -d "$cand/sysroot" ]; then OHOS_NDK="$cand"; fi
  done
fi
[ -n "${OHOS_NDK:-}" ] && [ -x "$OHOS_NDK/llvm/bin/clang" ] || {
  echo "ohos-clang.sh: OHOS NDK not found" >&2; exit 1;
}
exec "$OHOS_NDK/llvm/bin/clang" --target=aarch64-linux-ohos --sysroot="$OHOS_NDK/sysroot" "$@"
