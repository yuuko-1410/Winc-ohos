# HarmonyOS packaging

HarmonyOS uses a platform project in `ohos/` (ArkTS entry + native Rust cdylib) because HAP
packaging and ArkTS compilation go through hvigor and `devecocli`, not Cargo alone. The release
helper lives here so the artifact layout matches the desktop platforms.

## Requirements

- HarmonyOS native SDK / NDK and the `aarch64-unknown-linux-ohos` Rust std target.
- `devecocli` and a local signing profile in `ohos/build-profile.json5` (ignored by Git; create
  your own from the project template or your team's signing configuration).
- Node.js (reads the version through `release/common/version.mjs`).

## Usage

From the repository root:

```sh
bash release/ohos/package.sh
```

The script rebuilds Rust via `ohos/build-rust.sh`, temporarily stamps the repository version into
`ohos/AppScope/app.json5`, runs `devecocli build`, verifies that the HAP contains
`libs/arm64-v8a/libwinc_ohos.so`, and copies the result to:

```text
release/out/ohos/Winc-<version>-ohos-arm64.hap
```

Environment variables:

| Variable | Meaning |
| --- | --- |
| `DEVECOCLI` | Path to `devecocli` when it is not on `PATH` |
| `OHOS_PRODUCT` | Build product from `build-profile.json5` (default `default`) |
| `OHOS_BUILD_MODE` | `debug` or `release` (default `debug`) |
| `OHOS_SKIP_RUST=1` | Skip `ohos/build-rust.sh` when the native library is already built |
| `OHOS_OUT_DIR` | Output directory (default `release/out/ohos`) |

## Notes

- Packaging needs a HarmonyOS toolchain and signing materials; a stock GitHub-hosted runner does
  not provide these. A CI job can call this script on a self-hosted HarmonyOS runner.
- The script restores `ohos/AppScope/app.json5` on exit, so the repository stays clean.
- Use a release signing profile in `ohos/build-profile.json5` for distribution builds; the local
  debug profile is intended for device testing only.
