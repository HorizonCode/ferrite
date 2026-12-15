#!/bin/sh
# Build and install Ferrite (fe, fe-daemon, fe-runtime) on Unix-like systems.
# macOS, Linux and FreeBSD are supported for the daemon; Windows uses install.ps1.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PREFIX=${PREFIX:-}
BINDIR=${BINDIR:-}
FROM_DIR=${FROM_DIR:-}
CARGO=${CARGO:-cargo}
BUILD=1
UNINSTALL=0
PURGE=0
ASSUME_YES=0
NO_RUST=0
NO_PATH=0
NO_COMPLETIONS=0
PREFIX_EXPLICIT=0
BUILD_EXPLICIT=0
PATH_MODIFIED_FILES=
PATH_RELOAD_CMD=

# The script may be piped from the web, so there is no checkout next to it.
# A checkout may hold uninstall.sh, but source builds always download the
# selected ref: the latest release tag by default, or main with --main.
SOURCE_ROOT=
LOCAL_ROOT=
WORK_DIR=
REPO_SLUG=${FERRITE_REPO:-HorizonCode/ferrite}
# REPO_REF is the release tag or branch to install. REF_KIND is "tag" or
# "branch". Empty values mean: install the latest release tag.
REPO_REF=
REF_KIND=
REPO_FETCHED=0
if [ -f "$SCRIPT_DIR/Cargo.toml" ]; then
    LOCAL_ROOT=$SCRIPT_DIR
fi

cleanup() {
    if [ -n "$WORK_DIR" ] && [ -d "$WORK_DIR" ]; then
        rm -rf "$WORK_DIR"
    fi
}
trap cleanup EXIT HUP INT TERM

download() {
    if command -v curl >/dev/null 2>&1; then
        curl --proto '=https' --tlsv1.2 -fsSL "$1" -o "$2"
    elif command -v wget >/dev/null 2>&1; then
        wget -qO "$2" "$1"
    else
        printf 'install: curl or wget is required to download the source.\n' >&2
        return 1
    fi
}

fetch_source() {
    if [ -z "$REF_KIND" ]; then
        # main is always the development branch, so install the latest tag.
        if ! REPO_REF=$(latest_tag); then
            printf 'install: could not find the latest release tag for %s.\n' "$REPO_SLUG" >&2
            printf 'install: pass --tag TAG to pick one, or --main for the main branch.\n' >&2
            exit 1
        fi
        REF_KIND=tag
    fi
    case "$REF_KIND" in
        tag) _ref_path="refs/tags/$REPO_REF" ;;
        *) _ref_path="refs/heads/$REPO_REF" ;;
    esac
    printf 'Downloading %s (%s %s)...\n' "$REPO_SLUG" "$REF_KIND" "$REPO_REF"
    WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/ferrite-install.XXXXXX")
    if ! download "https://codeload.github.com/$REPO_SLUG/tar.gz/$_ref_path" "$WORK_DIR/source.tar.gz"; then
        printf 'install: could not download %s %s of %s.\n' "$REF_KIND" "$REPO_REF" "$REPO_SLUG" >&2
        exit 1
    fi
    mkdir -p "$WORK_DIR/src"
    if ! tar -xzf "$WORK_DIR/source.tar.gz" -C "$WORK_DIR/src"; then
        printf 'install: could not extract the repository.\n' >&2
        exit 1
    fi
    SOURCE_ROOT=$(find "$WORK_DIR/src" -mindepth 1 -maxdepth 1 -type d | head -n 1)
    if [ -z "$SOURCE_ROOT" ] || [ ! -f "$SOURCE_ROOT/Cargo.toml" ]; then
        printf 'install: the downloaded archive does not look like Ferrite.\n' >&2
        exit 1
    fi
    REPO_FETCHED=1
    printf 'Source:   %s (%s %s)\n' "$SOURCE_ROOT" "$REF_KIND" "$REPO_REF"
}

# The latest release tag of $REPO_SLUG, from the GitHub releases API.
latest_tag() {
    _file=$(mktemp "${TMPDIR:-/tmp}/ferrite-tag.XXXXXX") || return 1
    _tag=
    if download "https://api.github.com/repos/$REPO_SLUG/releases/latest" "$_file" 2>/dev/null; then
        _tag=$(grep -o '"tag_name"[[:space:]]*:[[:space:]]*"[^"]*"' "$_file" |
            head -n 1 | sed 's/.*"\([^"]*\)"$/\1/')
    fi
    rm -f "$_file"
    [ -n "$_tag" ] || return 1
    printf '%s\n' "$_tag"
}

# The short commit hash of a branch, from the GitHub commits API.
ref_commit() {
    _file=$(mktemp "${TMPDIR:-/tmp}/ferrite-commit.XXXXXX") || return 1
    _sha=
    if download "https://api.github.com/repos/$REPO_SLUG/commits/$1" "$_file" 2>/dev/null; then
        _sha=$(grep -o '"sha"[[:space:]]*:[[:space:]]*"[0-9a-f]\{40\}"' "$_file" |
            head -n 1 | sed 's/.*"\([0-9a-f]*\)"$/\1/')
        _sha=$(printf '%.7s' "$_sha")
    fi
    rm -f "$_file"
    [ -n "$_sha" ] || return 1
    printf '%s\n' "$_sha"
}

# The dashboard is embedded in fe-daemon, so build it before cargo reads it.
build_web() {
    if [ ! -f "$SOURCE_ROOT/web/package.json" ]; then
        return 0
    fi
    if [ -f "$SOURCE_ROOT/crates/ferrite-assets/web/index.html" ]; then
        return 0
    fi
    if ! command -v npm >/dev/null 2>&1; then
        printf 'install: npm not found; the daemon will run without the dashboard.\n' >&2
        return 0
    fi
    printf 'Building the web dashboard...\n'
    if ! (
        cd "$SOURCE_ROOT/web" || exit 1
        if [ -f package-lock.json ]; then
            npm ci --no-audit --no-fund
        else
            npm install --no-audit --no-fund
        fi
        npm run build
    ); then
        printf 'install: the dashboard failed to build; the daemon will run without it.\n' >&2
    fi
}

if [ -n "$PREFIX" ]; then
    PREFIX_EXPLICIT=1
fi
if [ -n "$FROM_DIR" ]; then
    BUILD=0
fi

usage() {
    cat <<'EOF'
Install Ferrite from source or a staged release directory.

Usage: ./install.sh [options]

Run without options from a terminal for an interactive install. The installer
detects the OS, offers an install location, installs Rust with rustup if Cargo
is missing, and adds the binary directory to your shell's PATH.

The script can also be piped from the web. It downloads the repository first,
also when it sits inside a checkout. It installs the latest release tag; main
is the development branch. Use --tag for another release tag, or --main for
the main branch:

  curl -fsSL \
    https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.sh | sudo sh

Without sudo the installer uses ~/.local when /usr/local/bin is not writable:

  curl -fsSL \
    https://raw.githubusercontent.com/HorizonCode/ferrite/refs/heads/main/install.sh | sh

Options:
  --prefix DIR       installation prefix (interactive default: ~/.local for
                     non-root, /usr/local for root)
  --bindir DIR       binary directory (default: PREFIX/bin)
  --from DIR         install fe, fe-daemon and fe-runtime from DIR instead of building
  --tag TAG          build and install the release tag TAG (default: the latest tag)
  --main             build and install the main branch; a dev build shows its
                     commit hash in `fe --version` and in `fe --help`
  --build            force a release build (default when --from is absent)
  --uninstall        run uninstall.sh with the same prefix/bindir
  --purge            when uninstalling, also remove the Ferrite home directory
  -y, --yes          accept defaults and do not prompt
  --no-rust          never install Rust automatically; fail if it is missing
  --no-path          do not add the binary directory to your shell profile
  --no-completions   do not write fish completions
  -h, --help         show this help

Environment:
  PREFIX, BINDIR, FROM_DIR, CARGO, CARGO_HOME, FERRITE_REPO, FERRITE_TAG,
  FERRITE_REF (FERRITE_TAG picks a tag; FERRITE_REF picks a branch)
EOF
}

detect_platform() {
    UNAME_S=$(uname -s 2>/dev/null || printf 'unknown')
    ARCH=$(uname -m 2>/dev/null || printf 'unknown')
    case "$UNAME_S" in
        Darwin) OS_NAME=macOS ;;
        Linux) OS_NAME=Linux ;;
        FreeBSD) OS_NAME=FreeBSD ;;
        MINGW*|MSYS*|CYGWIN*) OS_NAME=Windows ;;
        *) OS_NAME=$UNAME_S ;;
    esac
}

ask_yes_no() {
    _question=$1
    _default=$2
    if [ "$INTERACTIVE" -ne 1 ]; then
        [ "$_default" = y ]
        return
    fi
    while :; do
        printf '%s ' "$_question"
        if ! IFS= read -r _answer; then
            printf '\n'
            exit 1
        fi
        case "$_answer" in
            '') [ "$_default" = y ]; return ;;
            y|Y|yes|YES) return 0 ;;
            n|N|no|NO) return 1 ;;
            *) printf 'Please answer yes or no.\n' ;;
        esac
    done
}

ask_value() {
    _label=$1
    _default=$2
    if [ "$INTERACTIVE" -ne 1 ]; then
        REPLY=$_default
        return 0
    fi
    printf '%s [%s]: ' "$_label" "$_default" >&2
    if ! IFS= read -r REPLY; then
        printf '\n' >&2
        exit 1
    fi
    if [ -z "$REPLY" ]; then
        REPLY=$_default
    fi
}

expand_path() {
    case "$1" in
        '~') printf '%s\n' "$HOME" ;;
        '~/'*) printf '%s\n' "$HOME/${1#~/}" ;;
        *) printf '%s\n' "$1" ;;
    esac
}

tilde_path() {
    case "$1" in
        "$HOME") printf '~' ;;
        "$HOME"/*) printf '~/%s' "${1#"$HOME"/}" ;;
        *) printf '%s' "$1" ;;
    esac
}

path_in_list() {
    case ":$PATH:" in
        *":$1:"*) return 0 ;;
        *) return 1 ;;
    esac
}

shell_reload_command() {
    _target=$(tilde_path "$1")
    case "$_target" in
        *" "*|*'$'*|*'`'*|*'"'*|*"'"*|*'\'*) printf 'source "%s"' "$_target" ;;
        *) printf 'source %s' "$_target" ;;
    esac
}

append_posix_path_block() {
    _file=$1
    _dir=$2
    {
        printf '\n# >>> ferrite >>>\n'
        printf '# Added by the Ferrite installer; safe to remove.\n'
        printf 'case ":$PATH:" in\n'
        printf '    *":%s:"*) ;;\n' "$_dir"
        printf '    *) PATH="%s:$PATH" ;;\n' "$_dir"
        printf 'esac\n'
        printf 'export PATH\n'
        printf '# <<< ferrite <<<\n'
    } >>"$_file"
}

append_fish_path_block() {
    _file=$1
    _dir=$2
    {
        printf '\n# >>> ferrite >>>\n'
        printf '# Added by the Ferrite installer; safe to remove.\n'
        printf 'if not contains "%s" $PATH\n' "$_dir"
        printf '    set -gx PATH "%s" $PATH\n' "$_dir"
        printf 'end\n'
        printf '# <<< ferrite <<<\n'
    } >>"$_file"
}

# Add DIR to the user's shell profile once, idempotently. Sets PATH_RELOAD_CMD
# and appends every changed file to PATH_MODIFIED_FILES.
persist_path() {
    _dir=$1
    # Under `sudo` the profile files belong to root, not to the user who ran
    # the installer, so leave them alone.
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "${SUDO_USER}" != root ]; then
        printf 'install: %s is not on PATH for %s; add it to that shell by hand.\n' "$_dir" "$SUDO_USER" >&2
        return 0
    fi
    _shell_name=${SHELL:-sh}
    _shell_name=${_shell_name##*/}
    _reload_file=
    _modified=0

    if [ "$_shell_name" = fish ]; then
        _fish_config=${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish
        _fish_dir=${_fish_config%/*}
        if [ ! -f "$_fish_config" ] || ! grep -Fq -e "$_dir" "$_fish_config" 2>/dev/null; then
            if ! mkdir -p "$_fish_dir" 2>/dev/null || ! append_fish_path_block "$_fish_config" "$_dir"; then
                printf 'install: cannot update %s; add %s to PATH manually.\n' "$_fish_config" "$_dir" >&2
                return 1
            fi
            _modified=1
            PATH_MODIFIED_FILES="$PATH_MODIFIED_FILES
$_fish_config"
        fi
        _reload_file=$_fish_config
    else
        case "$_shell_name" in
            zsh) _files="${ZDOTDIR:-$HOME}/.zshrc" ;;
            bash)
                _files="$HOME/.bashrc"
                if [ -f "$HOME/.bash_profile" ]; then
                    _files="$_files
$HOME/.bash_profile"
                fi
                ;;
            *) _files="$HOME/.profile" ;;
        esac
        while IFS= read -r _file; do
            [ -n "$_file" ] || continue
            if [ -f "$_file" ] && grep -Fq -e "$_dir" "$_file" 2>/dev/null; then
                [ -n "$_reload_file" ] || _reload_file=$_file
                continue
            fi
            _parent=${_file%/*}
            if [ ! -d "$_parent" ] && ! mkdir -p "$_parent" 2>/dev/null; then
                printf 'install: cannot create %s; add %s to PATH manually.\n' "$_parent" "$_dir" >&2
                continue
            fi
            if append_posix_path_block "$_file" "$_dir"; then
                _modified=1
                PATH_MODIFIED_FILES="$PATH_MODIFIED_FILES
$_file"
            else
                printf 'install: cannot update %s; add %s to PATH manually.\n' "$_file" "$_dir" >&2
            fi
            [ -n "$_reload_file" ] || _reload_file=$_file
        done <<EOF
$_files
EOF
    fi

    if [ "$_modified" -eq 1 ]; then
        PATH_RELOAD_CMD=$(shell_reload_command "$_reload_file")
    fi
    return 0
}

# Fish reads ~/.config/fish/completions itself, so the installer writes the
# generated completions there when fish is in use. `--no-completions` skips it.
# Under `sudo` the file goes to the home of the user who called sudo, not root's.
install_fish_completions() {
    if [ "$NO_COMPLETIONS" -eq 1 ]; then
        return 0
    fi
    _fish_home=$HOME
    _owner=
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "${SUDO_USER}" != root ]; then
        _sudo_home=$(eval echo "~$SUDO_USER" 2>/dev/null || true)
        if [ -n "$_sudo_home" ] && [ -d "$_sudo_home" ]; then
            _fish_home=$_sudo_home
            _owner=$SUDO_USER
        fi
    fi
    if [ -n "$_owner" ]; then
        _fish_dir=$_fish_home/.config/fish
    else
        _fish_dir=${XDG_CONFIG_HOME:-$HOME/.config}/fish
    fi
    case "${SHELL:-}" in
        *fish) ;;
        *) [ -d "$_fish_dir" ] || return 0 ;;
    esac
    _dir=$_fish_dir/completions
    _file=$_dir/fe.fish
    if ! mkdir -p "$_dir" 2>/dev/null; then
        printf 'install: cannot create %s; fish completions skipped.\n' "$_dir" >&2
        return 0
    fi
    _tmp=$(mktemp "${TMPDIR:-/tmp}/ferrite-fish.XXXXXX") || return 0
    if ! {
        printf '# Ferrite shell completions, written by the Ferrite installer.\n'
        "$BINDIR/fe" completion fish
    } >"$_tmp" 2>/dev/null; then
        rm -f "$_tmp"
        printf 'install: could not generate fish completions.\n' >&2
        return 0
    fi
    if ! cp "$_tmp" "$_file" 2>/dev/null; then
        rm -f "$_tmp"
        printf 'install: cannot write %s; fish completions skipped.\n' "$_file" >&2
        return 0
    fi
    rm -f "$_tmp"
    if [ -n "$_owner" ]; then
        chown "$_owner" "$_dir" "$_file" 2>/dev/null || true
    fi
    printf 'Installed fish completions: %s\n' "$_file"
}

ensure_rust() {
    _cargo_home=${CARGO_HOME:-$HOME/.cargo}
    _rust_bootstrapped=0
    case ":$PATH:" in
        *":$_cargo_home/bin:"*) ;;
        *) PATH="$_cargo_home/bin:$PATH" ;;
    esac
    case ":$PATH:" in
        *":$HOME/.cargo/bin:"*) ;;
        *) PATH="$HOME/.cargo/bin:$PATH" ;;
    esac
    export PATH

    if command -v "$CARGO" >/dev/null 2>&1 && command -v rustc >/dev/null 2>&1; then
        return 0
    fi

    if [ "$NO_RUST" -eq 1 ]; then
        printf 'install: Rust/Cargo is required to build from source.\n' >&2
        printf 'install: install Rust from https://rustup.rs or pass --from DIR.\n' >&2
        exit 1
    fi

    if [ "$INTERACTIVE" -eq 1 ]; then
        if ! ask_yes_no "Rust/Cargo was not found. Install the stable Rust toolchain with rustup? [Y/n]" y; then
            printf 'install: Rust is required to build from source. Re-run with --from DIR or install Rust from https://rustup.rs.\n' >&2
            exit 1
        fi
    elif [ "$ASSUME_YES" -eq 1 ]; then
        printf 'Rust/Cargo not found; installing the stable toolchain with rustup...\n'
    else
        printf 'install: Rust/Cargo was not found. Re-run with --yes to install it automatically, install Rust from https://rustup.rs, or pass --from DIR.\n' >&2
        exit 1
    fi

    _rust_bootstrapped=1
    if command -v rustup >/dev/null 2>&1; then
        if ! rustup toolchain install stable --profile minimal; then
            printf 'install: rustup could not install the stable toolchain.\n' >&2
            exit 1
        fi
        if ! rustup default stable; then
            printf 'install: rustup could not select the stable toolchain.\n' >&2
            exit 1
        fi
    else
        _installer=$(mktemp "${TMPDIR:-/tmp}/rustup.XXXXXX")
        _downloaded=0
        if command -v curl >/dev/null 2>&1; then
            if curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o "$_installer"; then
                _downloaded=1
            fi
        fi
        if [ "$_downloaded" -eq 0 ] && command -v wget >/dev/null 2>&1; then
            if wget -qO "$_installer" https://sh.rustup.rs; then
                _downloaded=1
            fi
        fi
        if [ "$_downloaded" -ne 1 ]; then
            rm -f "$_installer"
            printf 'install: could not download the Rust installer.\n' >&2
            printf 'install: install Rust from https://rustup.rs or pass --from DIR.\n' >&2
            exit 1
        fi
        if ! sh "$_installer" -y --profile minimal --no-modify-path; then
            rm -f "$_installer"
            printf 'install: the Rust installer failed.\n' >&2
            exit 1
        fi
        rm -f "$_installer"
    fi

    if [ -f "$_cargo_home/env" ]; then
        # shellcheck disable=SC1091
        . "$_cargo_home/env"
    fi
    case ":$PATH:" in
        *":$_cargo_home/bin:"*) ;;
        *) PATH="$_cargo_home/bin:$PATH" ;;
    esac
    export PATH

    if ! command -v "$CARGO" >/dev/null 2>&1 || ! command -v rustc >/dev/null 2>&1; then
        printf 'install: Rust was installed but Cargo is not on PATH.\n' >&2
        printf 'install: add %s/bin to PATH and re-run this installer.\n' "$_cargo_home" >&2
        exit 1
    fi
    if [ "$_rust_bootstrapped" -eq 1 ]; then
        if [ "$NO_PATH" -eq 0 ]; then
            persist_path "$_cargo_home/bin" || true
        fi
        printf 'Rust toolchain installed in %s/bin.\n' "$_cargo_home"
    fi
}

while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) PREFIX=${2:?--prefix requires a directory}; PREFIX_EXPLICIT=1; shift 2 ;;
        --bindir) BINDIR=${2:?--bindir requires a directory}; shift 2 ;;
        --from) FROM_DIR=${2:?--from requires a directory}; BUILD=0; shift 2 ;;
        --tag) REPO_REF=${2:?--tag requires a tag name}; REF_KIND=tag; shift 2 ;;
        --main) REPO_REF=main; REF_KIND=branch; shift ;;
        --build) BUILD=1; BUILD_EXPLICIT=1; shift ;;
        --uninstall) UNINSTALL=1; shift ;;
        --purge) PURGE=1; shift ;;
        -y|--yes) ASSUME_YES=1; shift ;;
        --no-rust) NO_RUST=1; shift ;;
        --no-path) NO_PATH=1; shift ;;
        --no-completions) NO_COMPLETIONS=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) printf 'install: unknown option %s\n' "$1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$REF_KIND" ]; then
    if [ -n "${FERRITE_TAG:-}" ]; then
        REPO_REF=$FERRITE_TAG
        REF_KIND=tag
    elif [ -n "${FERRITE_REF:-}" ]; then
        REPO_REF=$FERRITE_REF
        REF_KIND=branch
    fi
fi

detect_platform
printf 'Detected %s (%s).\n' "$OS_NAME" "$ARCH"

if [ "$OS_NAME" = Windows ]; then
    printf 'install: install.sh is for Unix-like systems; use install.ps1 from PowerShell on Windows.\n' >&2
    exit 1
fi

INTERACTIVE=0
if [ "$ASSUME_YES" -eq 0 ] && [ -t 0 ] && [ -t 1 ]; then
    INTERACTIVE=1
fi

if [ "$UNINSTALL" -eq 1 ] && [ ! -f "$SCRIPT_DIR/uninstall.sh" ]; then
    fetch_source
fi

if [ "$UNINSTALL" -eq 1 ]; then
    if [ "$PREFIX_EXPLICIT" -eq 0 ]; then
        if [ "$INTERACTIVE" -eq 1 ]; then
            _default_uninstall_prefix=/usr/local
            if [ -x "$HOME/.local/bin/fe" ] && [ ! -x /usr/local/bin/fe ]; then
                _default_uninstall_prefix="$HOME/.local"
            fi
            ask_value "Ferrite prefix to uninstall" "$_default_uninstall_prefix"
            PREFIX=$(expand_path "$REPLY")
        else
            PREFIX=/usr/local
        fi
    fi
    if [ -z "$BINDIR" ]; then
        BINDIR="$PREFIX/bin"
    fi
    if [ "$INTERACTIVE" -eq 1 ]; then
        if ! ask_yes_no "Remove Ferrite from $BINDIR? [y/N]" n; then
            printf 'Cancelled.\n'
            exit 0
        fi
    fi
    set -- --prefix "$PREFIX" --bindir "$BINDIR"
    if [ "$PURGE" -eq 1 ]; then
        set -- "$@" --purge
    fi
    UNINSTALL_SCRIPT="$SCRIPT_DIR/uninstall.sh"
    if [ ! -f "$UNINSTALL_SCRIPT" ]; then
        UNINSTALL_SCRIPT="$LOCAL_ROOT/uninstall.sh"
    fi
    if [ ! -f "$UNINSTALL_SCRIPT" ]; then
        UNINSTALL_SCRIPT="$SOURCE_ROOT/uninstall.sh"
    fi
    "$UNINSTALL_SCRIPT" "$@"
    exit $?
fi

if [ -z "$PREFIX" ]; then
    if [ "$INTERACTIVE" -eq 1 ]; then
        if [ "$(id -u)" -eq 0 ]; then
            _default_prefix=/usr/local
        else
            _default_prefix="$HOME/.local"
        fi
        ask_value "Install prefix" "$_default_prefix"
        PREFIX=$(expand_path "$REPLY")
    elif [ "$(id -u)" -eq 0 ] || { [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; }; then
        # Piped from the web there is no prompt. Use the system prefix only
        # when this user can write it.
        PREFIX=/usr/local
    else
        PREFIX="$HOME/.local"
        printf 'install: /usr/local/bin is not writable; installing for your user in %s.\n' "$PREFIX"
        printf 'install: run with sudo, or pass --prefix /usr/local for a system install.\n'
    fi
else
    PREFIX=$(expand_path "$PREFIX")
fi
if [ -z "$BINDIR" ]; then
    BINDIR="$PREFIX/bin"
else
    BINDIR=$(expand_path "$BINDIR")
fi
ASSET_DIR="$PREFIX/share/ferrite/assets"

if [ -n "$FROM_DIR" ]; then
    FROM_DIR=$(expand_path "$FROM_DIR")
fi

if [ "$BUILD" -eq 1 ] && [ "$BUILD_EXPLICIT" -eq 0 ] && [ "$INTERACTIVE" -eq 1 ]; then
    if ! ask_yes_no "Build Ferrite from source now? [Y/n]" y; then
        ask_value "Path to prebuilt binaries" ""
        FROM_DIR=$(expand_path "$REPLY")
        BUILD=0
    fi
fi

if [ "$BUILD" -eq 0 ] && [ -z "$FROM_DIR" ]; then
    if [ "$INTERACTIVE" -eq 1 ]; then
        ask_value "Path to prebuilt binaries" ""
        FROM_DIR=$(expand_path "$REPLY")
    fi
    if [ -z "$FROM_DIR" ]; then
        printf 'install: no build requested and no prebuilt binary directory was provided.\n' >&2
        exit 1
    fi
fi

if [ "$BUILD" -eq 1 ]; then
    fetch_source
elif [ -z "$SOURCE_ROOT" ] && [ -n "$LOCAL_ROOT" ]; then
    # --from in a checkout still installs the local logo and icon files.
    SOURCE_ROOT=$LOCAL_ROOT
fi

if [ "$BUILD" -eq 1 ]; then
    ensure_rust
fi

if [ "$INTERACTIVE" -eq 1 ]; then
    printf '\nInstall summary:\n'
    printf '  OS:       %s (%s)\n' "$OS_NAME" "$ARCH"
    printf '  Prefix:   %s\n' "$PREFIX"
    printf '  Binaries: %s\n' "$BINDIR"
    if [ "$BUILD" -eq 1 ]; then
        printf '  Source:   build from source\n'
    else
        printf '  Source:   %s\n' "$FROM_DIR"
    fi
    if ! ask_yes_no "Proceed? [Y/n]" y; then
        printf 'Cancelled.\n'
        exit 0
    fi
fi

if [ "$BUILD" -eq 1 ]; then
    printf 'Building Ferrite (release)...\n'
    build_web
    if [ "$REPO_FETCHED" -eq 1 ]; then
        # The archive has no .git, so tell the build which version it is.
        if [ "$REF_KIND" = tag ]; then
            FERRITE_BUILD_TAG=$REPO_REF
            FERRITE_BUILD_COMMIT=
        else
            FERRITE_BUILD_TAG=
            if ! FERRITE_BUILD_COMMIT=$(ref_commit "$REPO_REF"); then
                FERRITE_BUILD_COMMIT=
                printf 'install: could not read the commit hash of %s; the build will not show it.\n' "$REPO_REF" >&2
            fi
        fi
        export FERRITE_BUILD_TAG FERRITE_BUILD_COMMIT
    fi
    if ! (cd "$SOURCE_ROOT" && "$CARGO" build --release --workspace); then
        printf 'install: cargo build failed.\n' >&2
        exit 1
    fi
    FROM_DIR="$SOURCE_ROOT/target/release"
fi

if [ -z "$FROM_DIR" ] || [ ! -d "$FROM_DIR" ]; then
    printf 'install: release directory not found: %s\n' "${FROM_DIR:-<empty>}" >&2
    exit 1
fi

for binary in fe fe-daemon fe-runtime; do
    if [ ! -f "$FROM_DIR/$binary" ]; then
        printf 'install: missing %s\n' "$FROM_DIR/$binary" >&2
        exit 1
    fi
done

if ! install -d "$BINDIR" 2>/dev/null; then
    printf 'install: cannot create %s; run with sudo or choose --prefix.\n' "$BINDIR" >&2
    exit 1
fi

printf 'Installing into %s...\n' "$BINDIR"
for binary in fe fe-daemon fe-runtime; do
    if ! install -m 755 "$FROM_DIR/$binary" "$BINDIR/$binary"; then
        printf 'install: cannot write %s; run with sudo or choose --prefix.\n' "$BINDIR/$binary" >&2
        exit 1
    fi
done

if [ -n "$SOURCE_ROOT" ] && [ -d "$SOURCE_ROOT/assets" ]; then
    if ! install -d "$ASSET_DIR"; then
        printf 'install: cannot create %s; run with sudo or choose --prefix.\n' "$ASSET_DIR" >&2
        exit 1
    fi
    for asset in ferrite-icon-dark.svg ferrite-icon-light.svg ferrite-logo-dark.svg ferrite-logo-light.svg ferrite-icon-dark.ico ferrite-icon-dark.icns; do
        if [ -f "$SOURCE_ROOT/assets/$asset" ]; then
            install -m 644 "$SOURCE_ROOT/assets/$asset" "$ASSET_DIR/$asset"
        fi
    done
    printf 'Installed assets: %s\n' "$ASSET_DIR"
else
    printf 'install: assets directory not found; skipping logo and icon files.\n' >&2
fi

printf 'Installed: %s/fe\n' "$BINDIR"
"$BINDIR/fe" --version

if [ "$NO_PATH" -eq 0 ] && ! path_in_list "$BINDIR"; then
    if [ "$INTERACTIVE" -eq 1 ]; then
        if ! ask_yes_no "Add $BINDIR to PATH in your shell profile? [Y/n]" y; then
            NO_PATH=1
        fi
    fi
    if [ "$NO_PATH" -eq 0 ]; then
        persist_path "$BINDIR" || true
    fi
fi

if [ -n "$PATH_MODIFIED_FILES" ]; then
    printf '\nAdded to PATH in:\n'
    printf '%s\n' "$PATH_MODIFIED_FILES" | while IFS= read -r _file; do
        [ -n "$_file" ] || continue
        printf '  %s\n' "$(tilde_path "$_file")"
    done
    if [ -n "$PATH_RELOAD_CMD" ]; then
        printf 'Reload your shell to use `fe` right now:\n'
        printf '  %s\n' "$PATH_RELOAD_CMD"
        printf 'New terminals pick it up automatically.\n'
    fi
elif ! path_in_list "$BINDIR"; then
    printf '\nAdd %s to PATH to run `fe` directly.\n' "$BINDIR"
fi

install_fish_completions

printf '\nnext:\n'
printf '  %s/fe web                     # dashboard URL + token\n' "$BINDIR"
printf '  %s/fe start ./your-app\n' "$BINDIR"
printf '  %s/fe save && %s/fe startup\n' "$BINDIR" "$BINDIR"
if [ -f "$SCRIPT_DIR/uninstall.sh" ]; then
    printf '\nuninstall with: %s/uninstall.sh --prefix %s\n' "$SCRIPT_DIR" "$PREFIX"
else
    printf '\nuninstall with the same command and --uninstall, or with uninstall.sh from a checkout.\n'
fi
