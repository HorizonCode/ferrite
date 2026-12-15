# Installation

Ferrite installs one binary, `fe`, next to its daemon `fe-daemon`. The optional
`fe-runtime` binary manages containers.

## Requirements

| Need | When |
| --- | --- |
| Rust 1.89+ and Cargo | Only for a source build. The installers can add Rust with rustup. |
| Node.js | Only for the apps you run. Ferrite itself does not need it. |
| `npm` | Optional. The installers build the dashboard when it is present. |
| Git for Windows | Windows only, for apps that use a `.sh` script. |

Ferrite runs on macOS, Linux, FreeBSD and Windows 11. On Windows the Node
wrapper is Unix-only, so `cluster`, `wait_ready`, `shutdown_with_message`,
`trigger` and `reload` are not available; see
[COMPATIBILITY.md](COMPATIBILITY.md).

## One-line install

macOS, Linux and FreeBSD, system install with `sudo` (`/usr/local`):

```sh
curl -fsSL https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.sh | sudo sh
```

The same, for your user only and without `sudo` (`~/.local`):

```sh
curl -fsSL https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.ps1 | iex
```

The installer downloads the latest release tag, builds the release binaries,
copies them to a prefix and puts that prefix on PATH. It installs Rust with
rustup when Cargo is missing, and builds the dashboard when npm is present.

`main` is the development branch, so the installers always download the
selected source: the latest release tag by default, also when the script sits
inside a checkout. Pass `--tag TAG` (or `FERRITE_TAG`) on Unix, or `-Tag TAG`
on Windows, to install another release. Pass `--main` or `-Main` (or
`FERRITE_REF` on Unix) to build the `main` branch. A `main` build shows its
commit hash in `fe --version` and in `fe --help`, for example
`fe 0.3.0 (dev 7712085)`. A tag build shows only its version.

Piped from the web there is no prompt. With `sudo` the binaries land in
`/usr/local/bin`. Without `sudo` the installer uses `~/.local` when
`/usr/local/bin` is not writable, and changes only your own shell profile. To
pass options, keep them after `sh -s --`, for example
`curl -fsSL .../install.sh | sudo sh -s -- --yes --prefix /usr/local`, or
`curl -fsSL .../install.sh | sh -s -- --main`.

## Unix source install

From a checkout, the script downloads the latest release tag by default. It
does not build the local working tree. Use `--from` for prebuilt binaries:

```sh
./install.sh                               # interactive install of the latest tag
./install.sh --yes --prefix "$HOME/.local" # unattended, per-user install
./install.sh --tag 0.4.0                   # install a release tag
./install.sh --main                        # install the main branch (dev build)
./install.sh --from /path/to/bundle/bin    # use prebuilt binaries
./install.sh --no-rust                     # never install Rust
./install.sh --no-path                     # do not change shell profiles
./install.sh --uninstall                   # remove this prefix again
```

The installer detects macOS, Linux or FreeBSD and asks for a prefix. `--yes`
accepts every default. It writes a managed `# >>> ferrite >>>` block to the
profile of your shell (`~/.zshrc`, `~/.bashrc` and `~/.bash_profile`, the fish
`config.fish` or `~/.profile`), unless you pass `--no-path`, and prints the
`source` command that reloads the current shell. It installs `fe`,
`fe-daemon`, `fe-runtime` and the logo and icon assets under
`share/ferrite/assets`. When fish is in use (`SHELL` ends with `fish`, or
`~/.config/fish` exists), it also writes the completions to
`~/.config/fish/completions/fe.fish`; `--no-completions` skips that. To write
them by hand, run `fe completion fish > ~/.config/fish/completions/fe.fish`.

Open a new terminal, or run the printed `source` command, before you call `fe`.

## Windows source install

From a checkout in PowerShell, the script downloads the latest release tag by
default. It does not build the local working tree. Use `-From` for prebuilt
binaries:

```powershell
.\install.ps1                    # %LOCALAPPDATA%\Ferrite (latest release tag)
.\install.ps1 -System            # Program Files, needs an elevated prompt
.\install.ps1 -Prefix D:\Ferrite # custom prefix
.\install.ps1 -Tag 0.4.0         # install a release tag
.\install.ps1 -Main              # install the main branch (dev build)
.\install.ps1 -From .\dist\bin   # use prebuilt binaries
.\install.ps1 -NoPath            # do not change the user PATH
```

The installer copies `fe.exe`, `fe-daemon.exe`, `fe-runtime.exe`,
`uninstall.ps1` and the assets into the prefix, and adds `<prefix>\bin` to the
user PATH. Open a new terminal to use it.

The daemon uses two loopback TCP ports and a token in `daemon.json` instead of
Unix sockets. It needs no extra setup.

## Prebuilt bundles

Release bundles are built with the scripts in
[packaging/README.md](packaging/README.md):

- `.tar.gz` and `.zip` archives for every platform. Unpack one and run
  `install.sh --from <bundle>/bin`, or copy the three binaries to a directory
  on PATH yourself.
- `Ferrite-<version>-<arch>.pkg` for macOS (`aarch64` or `x86_64`). It installs
  under `/usr/local` by default.
- `ferrite-<version>-windows-<arch>.exe` for Windows. It installs per-user under
  `%LOCALAPPDATA%\Ferrite` and adds a **Settings > Apps** entry.

## Check the install

```sh
fe --version
fe ping          # starts the daemon if needed, then answers
fe ls            # empty list, not an error
```

If `fe` is not found, open a new terminal. If `fe-daemon` is not found, install
again; the CLI looks for it next to `fe` and then on PATH.

## First steps

```sh
fe setup                  # one-time: import PM2 apps or containers
fe start ./server.js      # start and supervise an app
fe list                   # status of every app
fe save                   # write the process list to the dump file
fe startup                # start the daemon at logon or boot
```

`fe startup` writes a service or a Task Scheduler task and enables it for the
next boot. A daemon that is running now is left alone, so no second one starts.
On Linux and macOS it writes the service file itself when it runs as root, and
calls `sudo` when it does not; on Windows it needs an elevated prompt. Use `fe startup --print` to see the file without changing anything, and
`fe startup --help` for the service names and the Windows `--boot` trigger.

## Updating

On Unix, `fe upgrade` runs the installer against the prefix of the running
`fe` and installs the latest release tag:

```sh
fe upgrade --check     # print the version and the source, then stop
fe upgrade --dry-run   # print the download and installer command
fe upgrade             # install the latest release tag
fe upgrade --ref main  # install the main branch (dev build)
```

`fe upgrade` reads the latest release tag from GitHub. When that tag is not
newer than the running build, it prints that the version is already the latest
and changes nothing. `--ref main` installs the `main` branch after a warning
that it is the development branch and may be unstable.

On Windows, `fe upgrade` stops and prints the PowerShell command to run
instead:

```powershell
irm https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.ps1 | iex
```

The daemon keeps the old build until it restarts. `fe update` restarts it and
keeps the process list.

## Uninstall

Unix:

```sh
./uninstall.sh              # binaries, assets, this prefix's PATH block
./uninstall.sh --service    # also remove the init service
./uninstall.sh --purge      # also delete ~/.ferrite
```

It also removes `~/.config/fish/completions/fe.fish` when the installer wrote
that file. Add `sudo` when the prefix is `/usr/local`.

Windows:

```powershell
.\uninstall.ps1             # binaries, assets, this prefix's PATH entry
.\uninstall.ps1 -System     # the same for a Program Files install
.\uninstall.ps1 -Purge      # also delete %USERPROFILE%\.ferrite
```

The uninstaller for another prefix keeps that prefix's PATH entries alone. The
`.exe` installer removes Ferrite through **Settings > Apps**.

Every installed copy can also remove itself:

```sh
fe uninstall --self
fe uninstall --self --purge
```

On Windows `fe uninstall --self` removes nothing itself; it prints the command
that runs `uninstall.ps1` from the prefix.

## Where Ferrite keeps its data

| Item | Location |
| --- | --- |
| Home | `~/.ferrite`; set `FERRITE_HOME` to change it |
| Settings | `~/.ferrite/config` |
| Dump for `resurrect` | `~/.ferrite/dump.ferrite` |
| Daemon pid and log | `~/.ferrite/ferrite.pid`, `~/.ferrite/ferrite.log` |
| Logs | `~/.ferrite/logs` |
| Unix sockets | `~/.ferrite/rpc.sock` and `~/.ferrite/pub.sock` |
| Windows ports and token | `~/.ferrite/daemon.json` |

`FERRITE_HOME` wins over `PM2_HOME`, so an existing PM2 home works too.
