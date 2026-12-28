# Packaging and release

| Artifact | Built by | How |
|---|---|---|
| `sonde-linux-x86_64.tar.gz`, `sonde-linux-aarch64.tar.gz` | `build.yml` in an Ubuntu 22.04 container on Ubuntu 24.04 (x86_64 and arm64 runners), checked to need no glibc newer than 2.35 | `cargo build --release -p sonde-cli`: the CLI, the web viewer `sonde share` writes embedded. Dynamically linked: needs glibc 2.35 or newer. There is no static aarch64 build: `install.sh` refuses aarch64 on musl or an older glibc, saying so. |
| `sonde-linux-x86_64-musl.tar.gz` | `build.yml` on Ubuntu 24.04, `--target x86_64-unknown-linux-musl` (musl-tools) | The same, statically linked: runs on Alpine, distroless, old distributions (checked in `alpine`). `install.sh` takes it on musl systems, with `SONDE_STATIC=1`, or when the glibc build cannot start (glibc older than 2.35). |
| `sonde-macos-aarch64.tar.gz` | `build.yml` on macOS 26 (arm64), in the job that makes the app (below) | The same. Macs with an Intel processor: until 46.2.0 (`install.sh` says so, D-814). |
| `sonde-windows-x86_64.zip` | `build.yml` on Windows (`x86_64-pc-windows-msvc`) | The same, `sonde.exe` (signed when the signing secrets are set, below) in a `.zip`. |
| `sonde-macos.dmg` | `build.yml` on macOS 26 | `nsh package app/App.tsx --target macos` (`sonde.app`, AppKit runner with sonde's crate), then signed and notarized (below), and `scripts/macos-dmg.sh`. |
| `sonde-<version>-macos-<arch>.tar.gz` | `build.yml` on macOS 26 | The signed, stapled `.app` archived for the updater. |
| `sonde-<version>-linux-x86_64.tar.gz` | `build.yml` on Ubuntu 24.04 | `nsh package app/App.tsx --target linux`: the desktop app on GTK 4 and WebKitGTK 6 (needs `libgtk-4-1`, `libwebkitgtk-6.0-4`, GStreamer). |
| `sonde-<version>-windows-x86_64.zip` | `build.yml` on Windows | `nsh package app/App.tsx --target windows`, its `sonde.exe` signed, zipped again. |
| `latest.json` | `release.yml` | `nsh update-manifest`: what the updater reads (version, notes, URL and SHA-256 per platform). |
| `SHA256SUMS` | `release.yml` | Every artifact's SHA-256; each also ships as `<artifact>.sha256`. |
| Build provenance | `release.yml` (`actions/attest-build-provenance`) | Sigstore attestation of each archive, `.dmg`, `.nshpkg`, `latest.json`; `gh attestation verify <file> --repo hxddh/sonde`. |

The terminal binary is stripped by `Cargo.toml`'s release profile. The app is built in Native Shell's own workspace
(`app/.nsh/rust`), which that profile does not reach: `build.yml` sets `CARGO_PROFILE_RELEASE_STRIP=symbols` for
`nsh package`, and `scripts/check-stripped.sh` fails the Linux package that still holds a symbol table or debug
sections.

## What the package declares

From `app/nsh.json`, written into each platform's package by `nsh package`:

- **File type** `.sonde`: Open With, double click and a drop on the icon open it (`Application.on("openFiles")`).
  `.sonde.gz` is not declared (sonde does not claim every `.gz`); it opens by a drop on the window or File › Open.
- **Icon per platform**: macOS `assets/icon-macos.png` (artwork 824 of 1024 px, inset on transparency), Windows and
  Linux `assets/icon-fill.png` (edge to edge). Both made from `assets/icon.png` by `python3 scripts/icons.py`
  (Pillow); `--check` fails when either is stale.

On quit (`Application.on("quit")`) a recorded program and a running trial are ended and the run is written as
finished; the system waits 200 ms.

## Signing and notarization

Ready for when the keys exist. `ci.yml` passes `build.yml` these repository secrets by name, no others:

| Platform | Secrets | Steps |
|---|---|---|
| macOS | `MACOS_CERTIFICATE_P12` (base64 Developer ID Application `.p12`), `MACOS_CERTIFICATE_PASSWORD`, `MACOS_SIGNING_IDENTITY`; `APPLE_API_KEY` (an App Store Connect API key's `.p8`, as text or base64), `APPLE_API_KEY_ID`, `APPLE_API_ISSUER` | `scripts/macos-sign.sh` signs the `.app` inside out (nested code first, hardened runtime, timestamp); `scripts/macos-notarize.sh` notarizes it (notarytool) and staples it; the updater's archive and the `.dmg` are made from the stapled app; the `.dmg` is signed, notarized and stapled. |
| Windows | `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE` | Azure Artifact Signing (`.github/actions/sign-windows`, `azure/artifact-signing-action`) signs `sonde.exe` and the app's `sonde.exe` before they are zipped, and checks each signature. |

A step whose secrets are absent is skipped and says so: a notice, or a warning on `main`, whose build a release
publishes. Each release's notes say what it skipped.

## The CLI has no GUI dependency

```text
$ ldd target/release/sonde
	linux-vdso.so.1
	libgcc_s.so.1 => /lib/x86_64-linux-gnu/libgcc_s.so.1
	libm.so.6 => /lib/x86_64-linux-gnu/libm.so.6
	libc.so.6 => /lib/x86_64-linux-gnu/libc.so.6
	/lib64/ld-linux-x86-64.so.2
```

No GTK, GLib, Cairo, Pango, WebKit, X11 or Wayland. CI checks with `ldd` and
runs `sonde --version` in `debian:bookworm-slim`.

## CI

| Run | `ci.yml` jobs | `build.yml` builds |
|---|---|---|
| Pull request, Dependabot's too (a newer push cancels it) | the decisive jobs (`decisive.needs` in `ci.yml`) but the macOS and Windows unit tests, the macOS UI tests (`ui (macos)`), `timed` and `ui-perf` | Linux x86_64 (glibc, musl, desktop) |
| Push to `main` | every decisive job, and Linux's tour (`shots`, `shots-report`) | everything a release ships |
| Actions › CI › Run workflow | the same, and what informs: every platform's tour, the Windows UI tests, `advisories`, `java` (Maven Central), `minio` | everything a release ships |
| Nightly | as by hand; its decisive `build` is a pull request's, and the rest a release ships is built in `build-rest` (`build (nightly)`), which informs: a macOS runner GitHub cannot give is not a red | everything a release ships |

The nightly and a push to `main` are rerun once, by `ci-rerun.yml`, when the first attempt is red only because GitHub gave a macOS job
no runner (cancelled after about 30 minutes queued, "not acquired"): every job not green but `decisive` is such a
job. A failure, a timeout, a job cancelled on its runner, or a second cancel keeps the run red; `decisive`'s rule
is the same on every attempt. Both runs' summaries say it.

The tour's pictures are a record, not a gate ([the tour](../../CONTRIBUTING.md#the-tour-and-its-pictures)); a red
nightly job (an advisory, Maven, MinIO) holds nothing, and is told: an issue *CI, by schedule: red* names each job and its
step, and the next green night closes it (`scripts/nightly-word.sh`, for Fuzz and nsh next too); a night whose only
jobs not green are ones no machine took opens none. Rust's caches are a few
shared keys (`debug`, `release`, `lint`, `app`, …), each saved by one job of `main`'s runs, so a pull request's
never push out the ones every run reads. The Native Shell commit is read from `Cargo.toml` (`.github/actions/nsh`);
the viewer's web runtime is kept by that commit and Rust's version. `fuzz.yml` runs the fuzzers weekly,
`action-live.yml` the Action after each release and daily.

## Releasing

1. Update `CHANGELOG.md` (`## [x.y.z] - date`; a `### 中文` part at the section's end gives the Chinese notes the app
   shows in Chinese, the English otherwise: `scripts/changelog-section.sh x.y.z zh`) and the versions: `Cargo.toml` `workspace.package.version`,
   `app/nsh.json` `version` and `build`, `viewer/nsh.json` `version`; a new major also the action's `@vN` in
   `README.md`, `docs/ci.md` and `action.yml` (`scripts/check-readme-images.py` fails on one left behind).
2. Merge to `main`, then push tag `vx.y.z` on that commit, or run Actions › Release › Run workflow with `x.y.z` (it
   tags the chosen commit). `release.yml` builds nothing: it promotes CI's run of that commit on `main` (its push
   or one by hand; never a pull request's or the nightly's) once its decisive jobs are green (`decisive.needs` in
   `ci.yml`), whatever the informational jobs are at; a decisive job red refuses it at once, by name; decisive jobs
   at work are waited for an hour at most — and publishes that run's files (`scripts/release-wait.sh`). The release has the changelog
   section (`latest.json` carries its Chinese part as `notes.zh.md`), what it skipped for want of secrets (signing, notarization, Windows' Authenticode, the signed package),
   `SHA256SUMS` and a `.sha256` per file; each file is attested.
3. `action-tag.yml` then moves the major tag (`v51`) to the release, so `uses: hxddh/sonde@v51` installs it (a
   pre-release does not move it; to repair one: Actions › Action tag › Run workflow with `x.y.z`), and
   `action-live.yml` runs the Action against it.

| | |
|---|---|
| `install.sh` | Downloads the machine's binary, checks its `.sha256`, installs to `~/.local/bin`. `SONDE_INSTALL_DIR`, `SONDE_VERSION` (`34.0.0`; `34`: the newest 34.x; `34.0`: the newest 34.0.x), `SONDE_STATIC=1`; the static build, too, when the glibc one cannot start. Installs nothing that does not start (`sonde --version`). Runs `gh attestation verify` when `gh` is signed in (`SONDE_VERIFY=1` requires it, `0` skips). |
| `scripts/shots.sh` | CI's `shots` job, [the tour](../../CONTRIBUTING.md#the-tour-and-its-pictures). The screens of measured figures show committed runs (`app/tests/fixtures/runs`). |

## Signed packages of the app's code

A TSX-only release can reach installed apps as a signed package (Native Shell OTA, `docs/dev/signed-packages.md`
there). Off until the project has keys:

1. Once, offline: `nsh keygen root` (keep `root.secret` off servers); add `root.pub` to `app/nsh.json`:
   `"updater": { "github": "hxddh/sonde", "packages": { "roots": ["<root.pub>"] } }`.
2. A release key: `nsh keygen release`, then `nsh certify --root root.secret --key release.pub --app dev.sonde.app`.
3. Secrets `NSH_PACKAGE_KEY` (the release key's `.secret`) and `NSH_PACKAGE_CERT` (its certificate).

The release then signs `sonde-<version>.nshpkg` (`nsh publish`) and names it in `latest.json`; Settings › Updates
offers it first ("Update and restart"), and it runs on trial from the next start until healthy. Without the secrets
updates are whole apps.
