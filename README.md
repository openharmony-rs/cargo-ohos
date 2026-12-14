# cargo-ohos

Cross-compile Rust for OpenHarmony. Sets up the environment for cargo, cc-rs, bindgen,
cmake-rs and pkg-config from the OpenHarmony SDK.

## Installation

```sh
# Prebuilt binaries are available for Linux, Apple Silicon macOS and x86_64 Windows
cargo binstall cargo-ohos
# or build it from source
cargo install --locked cargo-ohos
```

## Usage

```sh
export OHOS_SDK_NATIVE=/path/to/ohos-sdk/native
cargo ohos build -t aarch64 --release
```

Before invoking Cargo, `cargo ohos` runs `rustup target add <triple>` if the
target is available but not installed. A standalone toolchain without rustup
needs to provide the standard library for that target. Targets that rustup
does not publish, such as `loongarch64-unknown-linux-ohos`, are skipped.
`cargo ohos env` does not install targets.

The SDK can also be discovered from `DEVECO_SDK_HOME` or the standard DevEco Studio installation location
(currently only macOS)

### Downloading the SDK

`cargo-ohos` can download and cache the SDK from the
[openharmony-rs/ohos-sdk](https://github.com/openharmony-rs/ohos-sdk) mirror:

```sh
cargo ohos init sdk --version=6.0.0.1
cargo ohos init sdk --api=20
cargo ohos init sdk --list
```

`--version` takes a full or prefix SDK version (`6.0.0` selects the newest `6.0.0.x`); an exact
version always wins over a longer one. `--api` takes an OpenHarmony API level instead and installs
the newest SDK providing it. `--list` prints the versions the mirror publishes with their API
level.

The API level of a release is read from a `API version: <level>` line in its release notes, and
falls back to a table of the releases published before the mirror started declaring it. A new SDK
therefore works with `--api` without a cargo-ohos release.

The archive is checked against the SHA-256 the mirror publishes next to it, and, when the `gh` CLI
is installed and authenticated, against the mirror's build provenance attestation via
`gh attestation verify`. This is available for SDK releases 7.0 and newer.

By default every component the release ships is installed, because hvigor refuses to build
unless they are all present. A cross-compile needs less: `--components native,toolchains` is
enough for `cargo ohos build`, and skips about a gigabyte of `ets`, `js` and `previewer`.

The components are unpacked as `<version>/<host>/<api level>/<component>`, the layout hvigor and
DevEco Studio expect from an OpenHarmony SDK: point `OHOS_BASE_SDK_HOME` at the `<host>` directory
and an OpenHarmony app build finds them. The mirror only publishes the OpenHarmony SDK, so a
HarmonyOS build - which finds its SDK through `DEVECO_SDK_HOME` and wants `default/openharmony`
next to `default/hms` and an `sdk-pkg.json` - still needs the SDK from DevEco Studio or the
HarmonyOS command line tools.

`cargo ohos` falls back to the newest SDK in this cache when no SDK is configured, so a download
is enough to get going; the command still prints how to persist `OHOS_SDK_NATIVE` for other tools,
and an explicit `--sdk` or environment variable always wins. A variable that is set but does not
point at an SDK is an error rather than a reason to fall back. The downloaded SDK is cached under
`~/.cache/cargo-ohos/ohos-sdk` on Linux, `~/Library/Caches/cargo-ohos/ohos-sdk` on macOS, and
`%LOCALAPPDATA%\cargo-ohos\ohos-sdk` on Windows.

### Downloads behind a proxy

Downloads of SDKs, toolchains and emulator images use the proxy in `HTTPS_PROXY`, `ALL_PROXY` or
`HTTP_PROXY`, minus the hosts in `NO_PROXY`, and trust the certificates the operating system
trusts, so a TLS-intercepting proxy works once its CA certificate is installed in the system's
certificate store. On Linux, `SSL_CERT_FILE` or `SSL_CERT_DIR` replace that store when set.
When a server's certificate is rejected, the error lists the authorities of the certificates the
server presented, which names the proxy's CA if one intercepts the connection.

### Pre-set flags

The cargo subcommands (`cargo ohos build`, ...) prepend their flags to any user-defined
`RUSTFLAGS`/`CARGO_ENCODED_RUSTFLAGS`, `TARGET_CFLAGS`, `TARGET_CXXFLAGS`, `TARGET_CPPFLAGS`
and `BINDGEN_EXTRA_CLANG_ARGS_<triple>` values, so for example
`TARGET_CFLAGS=-fsanitize=address cargo ohos build` composes with the CFLAGS that `cargo ohos` sets.
User defined values come after the ones `cargo ohos` sets.

Unprefixed `CFLAGS`/`CXXFLAGS`/`CPPFLAGS`/`BINDGEN_EXTRA_CLANG_ARGS` are **not** considered:
cc-rs and bindgen use the most specific defined variable only, so they are masked once
cargo-ohos sets the `TARGET_`/triple-suffixed one. A warning is printed when this happens.
Note: Triple-specific variables such as `CFLAGS_aarch64_unknown_linux_ohos` outrank `TARGET_CFLAGS`
in cc-rs and completely replace the flags from cargo-ohos.

### CMake

cmake-rs builds use the SDK's CMake with the Ninja it ships alongside: `cargo ohos` sets
`CMAKE_GENERATOR_<triple>=Ninja` and points the generated toolchain file at the SDK's `ninja`.
A generator chosen through `CMAKE_GENERATOR`, `TARGET_CMAKE_GENERATOR` or
`CMAKE_GENERATOR_<triple>` is left alone.

### Prebuilt LLVM toolchains

It's generally recommend to use the LLVM toolchain bundled with the OpenHarmony SDK.
However, if a newer LLVM version is required, it's possible to use a prebuilt version
mirrored from
[openharmony-rs/ohos-llvm-toolchains](https://github.com/openharmony-rs/ohos-llvm-toolchains).
Use --download-prebuilt and pass the expected major version.
At the time of writing versions 19 and 21 are available.

```sh
cargo ohos build --download-prebuilt=19 --release
```

Each `cargo-ohos` release has the mirror's releases of its time built in, so it always picks the
same toolchain for e.g. `19`, and needs no network access once that toolchain is cached: a cache
directory copied from another machine works offline.
Only versions that none of the built-in releases matches are looked up on GitHub.

The archive is verified against its SHA-256 digest, from the built-in releases or as published by GitHub. 
When the `gh` CLI is installed and authenticated, its GitHub artifact attestation must also
identify the mirror repository's `mirror.yml` workflow on `main` as the signer.
This attests the mirroring and validation workflow, not how OpenHarmony originally built the toolchain.

The verified toolchain is by default located under
`$XDG_CACHE_HOME/cargo-ohos/ohos-llvm` (or `~/.cache/cargo-ohos/ohos-llvm`) on Linux,
`~/Library/Caches/cargo-ohos/ohos-llvm` on macOS, and
`%LOCALAPPDATA%\cargo-ohos\ohos-llvm` on Windows. 
An absolute `XDG_CACHE_HOME` takes precedence on every platform.
A regular OpenHarmony SDK is still required for the sysroot. 
Set the option for all invocations with:

```sh
export CARGO_OHOS_DOWNLOAD_PREBUILT=19
```

`--download-prebuilt` replaces `--llvm`/`OHOS_LLVM`. If GitHub's anonymous API rate limit is
insufficient, `cargo-ohos` and `gh` use `GITHUB_TOKEN` when it is set.

When using a custom LLVM toolchain and compiling C++, the custom LLVM libc++ should be used.
Upstream uses a different ABI namespace compared to the SDK and has the soname `libc++.so` rather
than the `libc++_shared.so` that apps use on OpenHarmony.
Similar considerations apply for other runtime libraries (e.g. for ASAN / TSAN, which we don't support yet).
When packaging a `.hap` you need to bundle these libraries, which are reported when running `cargo ohos env --format json` 
under `runtime_libraries`:

```json
"runtime_libraries": [
  # You can use `kind` to filter out libraries you know your app doesn't need, e.g.
  # if you don't have any dependencies using C++, then you don't need libc++. 
  # When you are packaging your .hap you could check `DT_NEEDED` and compare against
  # the libraries in this list to determine what to ship.
  {
    "path": "<path>/llvm/lib/aarch64-linux-ohos/libc++.so",
    "soname": "libc++.so",
    "kind": "cxx_stdlib"
  }
]
```

The array may be empty (if no runtime libraries are required).

**Attention**: If you use `cargo ohos build` and additionally `cargo ohos env` to determine the runtime libraries,
please make sure to use the same flags (specifically `--download-prebuilt` / `--llvm` must match), otherwise
you could end up with a list of wrong paths.

### Emulator

`cargo-ohos` can run OpenHarmony in QEMU, using the image of
[harmony-contrib/ohos-qemu](https://github.com/harmony-contrib/ohos-qemu) (OpenHarmony 7.0,
API 26) for the host's architecture, `x86_64` or `aarch64`, as a `phone` or a `2in1` device.
QEMU itself has to be installed: `apt install qemu-system-x86 qemu-utils` (or `qemu-system-arm`
on arm64), `brew install qemu`, or the [Windows installer](https://www.qemu.org/download/#windows).

```sh
cargo ohos init emulator            # the image of the host's architecture, as a phone
cargo ohos emulator start           # boots it and prints its hdc connect-key, 127.0.0.1:5555
cargo ohos test -t x86_64           # runs the tests on it
cargo ohos emulator stop
```

`init emulator --device 2in1` picks the 2in1 image and `--list` shows the images. Each version of
`cargo-ohos` installs one release of the images, pinned by its tag and the SHA-256 of every archive,
so an image cannot change without a `cargo-ohos` release. The images are built by the
harmony-contrib project and carry no build provenance attestation. They are unpacked next to the
SDKs in the cache, as sparse files: a phone image takes about 2.2 GB.

The image needs hardware acceleration: KVM on Linux (`/dev/kvm` must be readable and writable),
Hypervisor.framework on macOS and WHPX on Windows. If the hypervisor is not usable, `emulator
start` fails and says why. It does not fall back to QEMU's software emulation, which is too slow
for the images: their system services time out while booting, and the boot never completes. For
the same reason there are no emulators of other architectures than the host's.

`emulator start` returns once the guest has booted and hdc is connected to it, leaving QEMU
running in the background. The emulator is only reachable from the local machine: the guest's
hdc daemon runs as root and accepts every connection. Useful options:

- `--display vnc|gtk|sdl|cocoa` shows the screen, by default there is none.
- `--foreground` keeps QEMU in the terminal with the guest's serial console, `Ctrl-A X` quits.
- `--ephemeral` discards everything the guest writes during this run.
- `--data-size <GIB>` sets the size of the guest's `/data`, 8 GiB by default. The image's 2 GiB
  disk is grown before the guest boots, which then grows `/data` to fill it; disks are never
  shrunk.
- `-- <QEMU arguments>` passes further arguments to QEMU.

An emulator is an instance named `<arch>-<device>` by default; `emulator start my-name` creates
another one. Each instance keeps what the guest writes in qcow2 overlays of the
images, which needs `qemu-img`, and has an hdc port of its own. `emulator status` lists the
instances, `emulator reset` discards their disks and `emulator delete` removes them.

`cargo ohos run`/`test`/`bench` run the binaries on the only device that can run them, a
connected one or a running emulator of the target's architecture (going by the ABIs a device
lists in `const.product.cpu.abilist`), unless `OHOS_TEST_RUNNER_HDC_TARGET` selects a device
already. If there are several, they ask which one
to use when run in a terminal, and fail otherwise. `--emulator[=NAME]` asks for an emulator
explicitly, and starts it if needed.

## Releasing

Run `just update-prebuilt-releases` to build the newest LLVM toolchain releases into
`--download-prebuilt`, then bump the version in `Cargo.toml` and merge the change into `main`.
The `Release` workflow then builds the binaries and, in the `release` environment, tags the
commit as `<version>`, publishes the crate to crates.io and publishes the GitHub release with
the binaries attached.
If a release did not complete, run the `Release` workflow manually for its tag to finish it.

## License

MIT OR Apache-2.0
