# Packaging

Ferrite has source installers for Unix-like systems and Windows, plus
cross-platform release bundles. Bundle scripts never publish anything; they
write to `dist/`.

## Unix (macOS, Linux, FreeBSD)

```sh
./install.sh                         # interactive install
./install.sh --yes --prefix "$HOME/.local"
./install.sh --from dist/ferrite-0.1.0-macos-aarch64/bin
./install.sh --uninstall             # delegates to uninstall.sh
```

`install.sh` detects macOS, Linux or FreeBSD and, when Cargo is missing, offers
to install the stable Rust toolchain with rustup. `--yes` accepts defaults for
unattended installs, and `--no-rust` disables the bootstrap. It adds the binary
directory to PATH in the matching shell profile (`~/.zshrc` for zsh,
`~/.bashrc` and an existing `~/.bash_profile` for bash, the fish `config.fish`,
or `~/.profile` otherwise) using a managed `# >>> ferrite >>>` block, and prints
the `source` command that reloads the current shell; `--no-path` skips the
profile edit. It installs `fe`, `fe-daemon`, `fe-runtime` and the
wordmark/icon assets under `share/ferrite/assets`. It does not install an init
service; run `fe save && fe startup --install` after installing.

```sh
./uninstall.sh                       # remove binaries + this prefix's PATH block, keep ~/.ferrite
./uninstall.sh --service             # also remove the init service
./uninstall.sh --purge               # also remove ~/.ferrite (logs, tokens, modules)
```

Alternatively, `fe uninstall --self` removes the three binaries in the current
executable's directory and stops a running daemon. Add `--purge` to remove the
Ferrite home too. This is what the installed binaries support on every OS.

## macOS .pkg

On macOS with Xcode command-line tools:

```sh
packaging/macos/build-pkg.sh
packaging/macos/build-pkg.sh --prefix /opt/ferrite --sign "Developer ID Installer: ..."
```

The result is `dist/Ferrite-<version>.pkg`, installing the three binaries and
the wordmark/icon assets under the selected prefix (default `/usr/local`). It
is unsigned unless `--sign` is supplied; notarization is a separate release
step. Use `--dist DIR` to write the package somewhere else.

`packaging/build-release.sh` builds this package automatically when the bundle
OS is macOS and the host is macOS with `pkgbuild` available. Pass `--no-pkg` to
skip it.

## Windows .exe installer

On Windows with Rust and [Inno Setup 6](https://jrsoftware.org/isdl.php):

```powershell
.\packaging\windows\build-installer.ps1
.\packaging\windows\build-installer.ps1 -NoBuild -Version 0.1.0
```

The result is `dist\Ferrite-Setup-<version>.exe`. It installs per-user under
`%LOCALAPPDATA%\Ferrite`, adds `%LOCALAPPDATA%\Ferrite\bin` to the user PATH,
ships the wordmark/icon assets, and uses the Ferrite icon for the installer and
uninstall entry.

Remove the installed app through **Settings > Apps > Installed apps** (or
**Control Panel > Programs and Features**). `fe uninstall --self` is a no-op on
Windows so it cannot bypass the installer's app-management entry.

For a binary-only install without building the installer:

```powershell
.\install.ps1
.\install.ps1 -From .\release
.\uninstall.ps1
.\uninstall.ps1 -Purge
```

**Windows limitation:** Ferrite's daemon currently requires Unix domain sockets.
The Windows installer ships and exposes the CLI binaries, but process
management does not run on Windows yet. The `.exe` is useful for command
generation, ecosystem files, deployment helpers and the SDKs, not as a working
background process manager.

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
with `pkgbuild`, the same run also writes `Ferrite-<version>.pkg`; `--no-pkg`
skips it.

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
runs for `v*` tags and manual dispatches, and uploads each archive and checksum
as a workflow artifact. It does not create a GitHub release or publish
anything.
