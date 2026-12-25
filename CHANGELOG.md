# Changelog

## Unreleased

- After resolving the OpenHarmony rustc target, install it with
  `rustup target add` when it is not already present. If rustup is missing,
  print a clear error instead of letting cargo fail later.

## 0.3.8

- Downloads prefer post-quantum key exchange (X25519MLKEM768), using the aws-lc-rs TLS provider instead of ring.
- Bump MSRV to 1.89
- Fix downloads on Linux accepting certificates from compromised emSign intermediates (RUSTSEC-2026-0382). macOS and Windows were not affected, as the operating system verifies certificates there.

## 0.3.7

- Downloads trust the operating system's root certificates instead of only the bundled Mozilla roots, so they work behind TLS-intercepting proxies whose CA the system trusts.

## 0.3.6

- `--download-prebuilt` picks from the LLVM releases built into cargo-ohos and needs no network for a cached toolchain; only unknown versions are looked up on GitHub.

## 0.3.5

- On Windows, `LIBCLANG_PATH` no longer points at a toolchain's `lib` directory when that only holds the import library `libclang.dll.a`.
- The emulator images move to harmony-contrib/ohos-qemu v20261107; older instances need `cargo ohos emulator reset`.
- The emulator's `/data` is 8 GiB instead of 2 GiB; `cargo ohos emulator start --data-size <GIB>` picks another size.

## 0.3.4

- Add `cargo ohos init emulator` to download an OpenHarmony 7.0 QEMU image of
  harmony-contrib/ohos-qemu, pinned by release tag and SHA-256, and
  `cargo ohos emulator start|stop|status|reset|delete` to run it with the host's QEMU.
- `cargo ohos run`/`test`/`bench` run on the running emulator of the target's architecture when
  no device is selected, ask which device to use when several can run the binaries, and take
  `--emulator[=NAME]` to start and use one explicitly.
- `cargo ohos <cargo command> --manifest-path <path>` now works outside the project's directory.

## 0.3.3

- Add `cargo ohos init sdk --version <VERSION>` to download and cache the OpenHarmony SDK from
  the `openharmony-rs/ohos-sdk` mirror. The archive is checked against published sha256 checksum, and against the mirror's build provenance attestation (requires `gh`).
  Releases after 7.0 require attestation when `gh` is installed.
  `--components` selects which SDK components to install and defaults to `all`, since hvigor
  refuses to build unless every component is present; `--components native,toolchains` is enough
  for a cross-compile and about a gigabyte smaller.
  The SDK can also be selected by OpenHarmony API level with `--api`, and `--list` prints the
  versions the mirror publishes.
- SDK discovery falls back to the newest SDK downloaded by `cargo ohos init sdk` when neither
  `--sdk` nor any of the SDK environment variables is set.
- cmake-rs builds now use Ninja (from the SDK), unless the `CMAKE_GENERATOR`
  variable is set.
  The `sdk` JSON object gained `ninja`.
  Users may need to `cargo clean` once after upgrading.
- Releases come with prebuilt binaries for Linux, Apple Silicon macOS and x86_64 Windows, which
  `cargo binstall cargo-ohos` installs.

## 0.3.2

- The JSON output has a new `runtime_libraries` array listing the toolchain libraries an
  application may need to bundle. Please check the Readme for more details and limitations.
- The `toolchain` JSON object gained `root` and `external`.
- `cargo ohos test`/`run`/`bench` support sending required toolchain libraries to the device.
- `cargo ohos test`/`run`/`bench` now require `ohos-test-runner` 0.1.5 or newer.

## 0.3.1

- Add progressbar (with `indicatif`) for `--download-prebuilt`.
- Validate `libclang` directory

## 0.3.0

- Always generate the cmake toolchain wrapper and set `OHOS_ARCH` in it, so
  cmake-based C dependencies of armv7/x86_64 builds no longer silently
  configure for the SDK toolchain file's `arm64-v8a` default
- Parse `apiVersion`/`version` from the SDK's `oh-uni-package.json`, expose
  them in the `sdk` JSON object and as `CARGO_OHOS_API_LEVEL`
- Add `--min-api N` to fail early when the SDK's API level is too old
- User defined `TARGET_CFLAGS`/`TARGET_CXXFLAGS`/
  `TARGET_CPPFLAGS`/`BINDGEN_EXTRA_CLANG_ARGS_<triple>` are appended instead of being overwritten.
  For non-prefixes `CFLAGS`-style variable a warning is emitted, that the value is ignored.
- `cargo ohos env` output no longer includes user-defined `RUSTFLAGS`.
- The JSON output now reports the `cargo-ohos` version as `cargo_ohos_version`.
- Make the cmake toolchain wrapper path absolute and keyed by content.

## 0.2.2

- Lower the minimum supported Rust version to 1.88 and use `fs4` for file locking
- `cargo ohos --help` now lists the supported cargo commands
- `cargo ohos build --help` (and friends) print help without requiring the SDK to be found

## 0.2.1

- Add `--download-prebuilt` and `CARGO_OHOS_DOWNLOAD_PREBUILT` for checksum- and attestation-verified, cached LLVM toolchains
- Bump MSRV to 1.89

## 0.2.0

- Default to building for aarch64 if not specified
- Some changes to the JSON schema
- more minor fixes
