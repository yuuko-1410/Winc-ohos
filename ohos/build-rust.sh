#!/usr/bin/env bash
# Cross-compile Winc's shared app + HarmonyOS host into ohos/entry/libs/arm64-v8a/libwinc_ohos.so
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)

probe_sdk() {
  local cand
  if [ -n "${OHOS_NDK:-}" ] && [ -x "${OHOS_NDK}/llvm/bin/clang" ]; then echo "$OHOS_NDK"; return 0; fi
  for cand in \
    "$HOME/.harmonybrew/Cellar/ohos-sdk-native"/* \
    "$HOME/DevEco/Sdk"/*/openharmony/native \
    "$HOME/DevEco/Sdk"/*/native \
    "${DEVECO_SDK_HOME:-}/"*/*/native \
    "${DEVECO_SDK_HOME:-}/"*/native; do
    if [ -x "$cand/llvm/bin/clang" ] && [ -d "$cand/sysroot" ]; then echo "$cand"; return 0; fi
  done
  return 1
}
OHOS_NDK=$(probe_sdk) || { echo "OHOS NDK not found; set OHOS_NDK" >&2; exit 1; }
export OHOS_NDK
target=aarch64-unknown-linux-ohos
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER="$root/ohos/scripts/ohos-clang.sh"
export CC_aarch64_unknown_linux_ohos="$root/ohos/scripts/ohos-clang.sh"
export AR_aarch64_unknown_linux_ohos="$OHOS_NDK/llvm/bin/llvm-ar"

stubs="$root/ohos/.stubs"
mkdir -p "$stubs"
cat > "$stubs/unwind.c" <<'C'
#include <stdlib.h>
void _Unwind_Resume(void *e) { (void)e; abort(); }
void _Unwind_DeleteException(void *e) { (void)e; }
void *_Unwind_RaiseException(void *e) { (void)e; abort(); }
int _Unwind_Backtrace(void *t, void *a) { (void)t; (void)a; return 5; }
unsigned long _Unwind_GetIP(void *c) { (void)c; return 0; }
int _Unwind_GetIPInfo(void *c, int *b) { (void)c; if (b) *b=0; return 0; }
void *_Unwind_GetLanguageSpecificData(void *c) { (void)c; return 0; }
unsigned long _Unwind_GetRegionStart(void *c) { (void)c; return 0; }
unsigned long _Unwind_GetTextRelBase(void *c) { (void)c; return 0; }
unsigned long _Unwind_GetDataRelBase(void *c) { (void)c; return 0; }
unsigned long _Unwind_GetGR(void *c, int i) { (void)c; (void)i; return 0; }
void _Unwind_SetGR(void *c, int i, unsigned long v) { (void)c; (void)i; (void)v; }
void _Unwind_SetIP(void *c, unsigned long v) { (void)c; (void)v; }
unsigned long _Unwind_GetCFA(void *c) { (void)c; return 0; }
C
# Compile the stub with the same cross target/sysroot as the Rust linker; on x86_64 CI hosts
# the NDK clang defaults to the host architecture otherwise.
"$root/ohos/scripts/ohos-clang.sh" -c -fPIC -fvisibility=hidden -o "$stubs/unwind.o" "$stubs/unwind.c"
"$OHOS_NDK/llvm/bin/llvm-ar" rcs "$stubs/libunwind.a" "$stubs/unwind.o"

old="${CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_RUSTFLAGS:-${RUSTFLAGS:-}}"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_RUSTFLAGS="$old -L native=$stubs -Cpanic=abort \
  -Clink-arg=-Wl,-soname,libwinc_ohos.so \
  -Clink-arg=-lace_napi.z -Clink-arg=-lace_ndk.z \
  -Clink-arg=-lnative_window -Clink-arg=-lhilog_ndk.z \
  -Clink-arg=-lohfileuri -Clink-arg=-lpasteboard -Clink-arg=-ludmf -Clink-arg=-lohfileshare -Clink-arg=-lchild_process -Clink-arg=-lunwind"

(cd "$root" && cargo build -p winc-ohos --profile ohos --target "$target")
src="$root/target/$target/ohos/libwinc_ohos.so"
[ -f "$src" ] || { echo "missing $src" >&2; exit 1; }
if command -v readelf >/dev/null 2>&1; then
  readelf -d "$src" | grep -q 'NEEDED.*libunwind' && { echo "artifact needs libunwind.so" >&2; exit 1; } || true
fi
dst="$root/ohos/entry/libs/arm64-v8a"; mkdir -p "$dst"; cp -f "$src" "$dst/libwinc_ohos.so"
echo "installed $dst/libwinc_ohos.so ($(du -h "$dst/libwinc_ohos.so" | cut -f1))"
if command -v readelf >/dev/null 2>&1; then
  echo -n "NEEDED: "; readelf -d "$dst/libwinc_ohos.so" | sed -n 's/.*Shared library: \[\(.*\)\]/\1/p' | tr '\n' ' '; echo
fi
