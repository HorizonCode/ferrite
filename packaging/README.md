# Packaging

Ferrite has source installers for Unix-like systems and Windows, plus optional
release bundles. Bundle scripts never publish anything; they write to `dist/`.

## Unix (macOS, Linux, FreeBSD)

```sh
./install.sh                         # build release and install to /usr/local
./install.sh --prefix "$HOME/.local"
./install.sh --from dist/ferrite-0.1.0-macos-aarch64/bin
./install.sh --uninstall             # delegates to uninstall.sh
```

`install.sh` installs `fe`, `fe-daemon`, `fe-runtime` and the wordmark/icon
assets under `share/ferrite/assets`. It does not install an init service; run
`fe save && fe startup --install` after installing.

```sh
./uninstall.sh                       # remove binaries, keep ~/.ferrite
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
step.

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

## Unix release tarball

```sh
packaging/build-release.sh
# dist/ferrite-<version>-<os>-<arch>.tar.gz
```

The tarball contains `bin/{fe,fe-daemon,fe-runtime}`, the installer and
uninstaller under `share/ferrite/`, and the wordmark/icon assets under
`share/ferrite/assets/`. It is built for the host OS/architecture; run it
separately on each target or point `--from` at prebuilt binaries.
