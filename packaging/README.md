# Packaging

Ferrite has source installers for Unix-like systems and Windows, plus
cross-platform release bundles. Bundle scripts never publish anything; they
write to `dist/`.

## Installers

`install.sh`, `install.ps1`, `uninstall.sh` and `uninstall.ps1` build and
install Ferrite, and the installed binaries can remove themselves with
`fe uninstall --self`. Their flags, the update steps and the uninstall steps are
in [INSTALLATION.md](../INSTALLATION.md).

## macOS .pkg

On macOS with Xcode command-line tools:

```sh
packaging/macos/build-pkg.sh
packaging/macos/build-pkg.sh --arch x86_64 --prefix /opt/ferrite --sign "Developer ID Installer: ..."
```

The result is `dist/Ferrite-<version>-<arch>.pkg`, installing the three
binaries and the wordmark/icon assets under the selected prefix (default
`/usr/local`). The architecture label comes from `--arch` and defaults to the
host (`aarch64` or `x86_64`), so the arm64 and x86_64 packages of one release
have different names. The package is unsigned unless `--sign` is supplied;
notarization is a separate release step. Use `--dist DIR` to write the package
somewhere else.

`packaging/build-release.sh` builds this package automatically when the bundle
OS is macOS and the host is macOS with `pkgbuild` available. Pass `--no-pkg` to
skip it.

## Windows .exe installer

On Windows with Rust and [NSIS 3](https://nsis.sourceforge.io/):

```powershell
.\packaging\windows\build-installer.ps1
.\packaging\windows\build-installer.ps1 -NoBuild -Version 0.1.0
```

Install NSIS with `choco install nsis` or from the NSIS site. The script looks
for `makensis.exe` on PATH and in `Program Files (x86)\NSIS`.

The result is `dist\ferrite-<version>-windows-<arch>.exe` (default arch `x86_64`). It installs per-user under
`%LOCALAPPDATA%\Ferrite`, adds `%LOCALAPPDATA%\Ferrite\bin` to the user PATH,
ships the wordmark/icon assets, and uses the Ferrite icon for the installer and
uninstall entry. Pass `-From DIR` to use binaries from another directory (the
release workflow uses the build output), and `-Dist DIR` to write the `.exe`
somewhere else. `-NoBuild` skips `cargo build`.


## Cross-platform release bundles

`packaging/build-release.sh` stages one release and writes it to `dist/`. When
it compiles, it first rebuilds the dashboard with `npm ci` and `npm run build`
so the embedded web UI is current; pass `--no-web` to use the existing
`crates/ferrite-assets/web` files. It uses the host OS/architecture by default,
or a Rust target triple:

```sh
packaging/build-release.sh
packaging/build-release.sh --target aarch64-apple-darwin
packaging/build-release.sh --target x86_64-unknown-linux-gnu
packaging/build-release.sh --target x86_64-pc-windows-msvc
```

The archive is named `ferrite-<version>-<os>-<arch>.tar.gz` on macOS, Linux and
FreeBSD, and `ferrite-<version>-windows-<arch>.zip` on Windows. A `.sha256`
file is written next to it when `sha256sum` or `shasum` is available. On macOS
with `pkgbuild`, the same run also writes `Ferrite-<version>-<arch>.pkg`;
`--no-pkg` skips it.

When `--target` is set without `--from`, the script runs
`cargo build --release --workspace --target <triple>` and reads binaries from
`target/<triple>/release`. Install the target with `rustup target add <triple>`
and provide its linker; building on a native runner avoids cross-linker setup.
To stage binaries built elsewhere, use `--from`:

```sh
packaging/build-release.sh --target x86_64-pc-windows-msvc --from /path/to/binaries
```

### Unix bundle layout

The `.tar.gz` contains `bin/{fe,fe-daemon,fe-runtime}`, the installer and
uninstaller under `share/ferrite/`, and the wordmark/icon assets under
`share/ferrite/assets/`. Install from an extracted bundle with:

```sh
sudo ./ferrite-<version>-<os>-<arch>/share/ferrite/install.sh \
  --yes --from ./ferrite-<version>-<os>-<arch>/bin
```

### Windows bundle layout

The `.zip` contains `bin/{fe,fe-daemon,fe-runtime}.exe`, `install.ps1`,
`uninstall.ps1`, and the assets under `assets/`. Install from an extracted
bundle with:

```powershell
.\ferrite-<version>-windows-<arch>\install.ps1 -From .\ferrite-<version>-windows-<arch>\bin
```

### Automated bundles

`.github/workflows/release-bundles.yml` builds the macOS (arm64 and x86_64),
Linux (x86_64 and arm64), and Windows (x86_64) bundles on native runners. It
runs for `v*` tags, for a newly created release and for manual dispatches, and
uploads each archive, the `.pkg`, the Windows `.exe` installer and the checksum
as workflow artifacts. The Windows runner installs NSIS with Chocolatey and
builds the `.exe` from the same binaries.

On a tag push or a release event the `attach` job adds every archive, package
and checksum to the release for that tag. If the tag has no release yet, the job
creates one with GitHub's generated notes, so a `v*` tag push always ends with a
release that holds the bundles.
