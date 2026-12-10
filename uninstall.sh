#!/bin/sh
# Remove Ferrite binaries installed by install.sh on macOS, Linux or FreeBSD.
set -eu

PREFIX=${PREFIX:-/usr/local}
BINDIR=${BINDIR:-}
PURGE=0
REMOVE_SERVICE=0

usage() {
    cat <<'EOF'
Uninstall Ferrite.

Usage: ./uninstall.sh [options]

This removes the binaries and assets for the prefix, the PATH block that
install.sh added for it, and the fish completions it wrote. PATH entries for
other prefixes and unrelated profile content are left alone.

Options:
  --prefix DIR       installation prefix (default: /usr/local)
  --bindir DIR       binary directory (default: PREFIX/bin)
  --service          remove the `ferrite` init service first (may require sudo)
  --purge            also delete the Ferrite home directory (tokens, logs, modules)
  -h, --help         show this help

Environment:
  PREFIX, BINDIR, FERRITE_HOME, PM2_HOME
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) PREFIX=${2:?--prefix requires a directory}; shift 2 ;;
        --bindir) BINDIR=${2:?--bindir requires a directory}; shift 2 ;;
        --service) REMOVE_SERVICE=1; shift ;;
        --purge) PURGE=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "uninstall: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$BINDIR" ]; then
    BINDIR="$PREFIX/bin"
fi

tilde_path() {
    case "$1" in
        "$HOME") printf '~' ;;
        "$HOME"/*) printf '~/%s' "${1#"$HOME"/}" ;;
        *) printf '%s' "$1" ;;
    esac
}

# Drop the managed PATH block that install.sh wrote for DIR, leaving blocks for
# other prefixes and all unrelated profile content untouched.
# Remove the fish completion file that install.sh wrote, and nothing else.
remove_fish_completions() {
    _home=$HOME
    if [ "$(id -u)" -eq 0 ] && [ -n "${SUDO_USER:-}" ] && [ "${SUDO_USER}" != root ]; then
        _sudo_home=$(eval echo "~$SUDO_USER" 2>/dev/null || true)
        if [ -n "$_sudo_home" ] && [ -d "$_sudo_home" ]; then
            _home=$_sudo_home
        fi
    fi
    _file="$_home/.config/fish/completions/fe.fish"
    [ -f "$_file" ] || return 0
    if ! sed -n '1p' "$_file" 2>/dev/null | grep -Fq '# Ferrite shell completions'; then
        return 0
    fi
    if rm -f "$_file"; then
        printf 'removed fish completions %s\n' "$(tilde_path "$_file")"
    else
        echo "uninstall: cannot remove $_file; run with sudo" >&2
    fi
}

remove_path_block() {
    _dir=$1
    _posix_line="    *) PATH=\"$_dir:\$PATH\" ;;"
    _fish_line="    set -gx PATH \"$_dir\" \$PATH"
    _removed_files=

    for _file in "${ZDOTDIR:-$HOME}/.zshrc" "$HOME/.bashrc" "$HOME/.bash_profile" "$HOME/.profile" "${XDG_CONFIG_HOME:-$HOME/.config}/fish/config.fish"; do
        [ -f "$_file" ] || continue
        if [ ! -r "$_file" ] || [ ! -w "$_file" ]; then
            echo "uninstall: cannot update $_file; run with sudo" >&2
            continue
        fi
        _tmp=$(mktemp "${TMPDIR:-/tmp}/ferrite-profile.XXXXXX") || continue
        if ! awk -v posix_line="$_posix_line" -v fish_line="$_fish_line" '
            function flush_pending() {
                if (pending != "") {
                    printf "%s", pending
                    pending = ""
                }
            }
            $0 == "# >>> ferrite >>>" {
                inblock = 1
                drop = 0
                buf = $0 "\n"
                next
            }
            inblock {
                buf = buf $0 "\n"
                if ($0 == posix_line || $0 == fish_line) drop = 1
                if ($0 == "# <<< ferrite <<<") {
                    inblock = 0
                    if (drop) {
                        if (pending != "") pending = substr(pending, 1, length(pending) - 1)
                    } else {
                        flush_pending()
                        printf "%s", buf
                    }
                }
                next
            }
            $0 == "" { pending = pending "\n"; next }
            {
                flush_pending()
                print
            }
            END { flush_pending() }
        ' "$_file" >"$_tmp"; then
            rm -f "$_tmp"
            echo "uninstall: could not rewrite $_file" >&2
            continue
        fi
        if cmp -s "$_file" "$_tmp"; then
            rm -f "$_tmp"
            continue
        fi
        if ! cat "$_tmp" >"$_file"; then
            rm -f "$_tmp"
            echo "uninstall: cannot update $_file; run with sudo" >&2
            continue
        fi
        rm -f "$_tmp"
        _removed_files="$_removed_files
$_file"
    done

    if [ -n "$_removed_files" ]; then
        printf '%s\n' "$_removed_files" | while IFS= read -r _file; do
            [ -n "$_file" ] || continue
            printf 'removed the PATH entry for %s from %s\n' "$_dir" "$(tilde_path "$_file")"
        done
    fi
}

FER_HOME=${FERRITE_HOME:-${PM2_HOME:-$HOME/.ferrite}}
FE_BIN="$BINDIR/fe"
if [ ! -x "$FE_BIN" ]; then
    FE_BIN=$(command -v fe 2>/dev/null || true)
fi

if [ -f "$FER_HOME/ferrite.pid" ] && [ -n "$FE_BIN" ] && [ -x "$FE_BIN" ]; then
    daemon_pid=$(sed -n '1p' "$FER_HOME/ferrite.pid" 2>/dev/null || true)
    if [ -n "$daemon_pid" ] && kill -0 "$daemon_pid" 2>/dev/null; then
        echo "stopping the Ferrite daemon..."
        "$FE_BIN" kill >/dev/null 2>&1 || true
        count=0
        while [ -f "$FER_HOME/ferrite.pid" ] && [ "$count" -lt 50 ]; do
            sleep 0.1
            count=$((count + 1))
        done
    fi
fi

if [ "$REMOVE_SERVICE" -eq 1 ]; then
    if [ -n "$FE_BIN" ] && [ -x "$FE_BIN" ]; then
        if ! "$FE_BIN" unstartup --install; then
            echo "uninstall: could not remove the init service; continuing with binaries" >&2
        fi
    else
        echo "uninstall: fe not found; cannot remove the init service" >&2
    fi
fi

removed=0
for binary in fe fe-daemon fe-runtime; do
    path="$BINDIR/$binary"
    if [ -f "$path" ]; then
        if ! rm -f "$path"; then
            echo "uninstall: cannot remove $path; run with sudo" >&2
            exit 1
        fi
        echo "removed $path"
        removed=$((removed + 1))
    fi
done

ASSET_DIR="$PREFIX/share/ferrite/assets"
for asset in ferrite-icon-dark.svg ferrite-icon-light.svg ferrite-logo-dark.svg ferrite-logo-light.svg ferrite-icon-dark.ico ferrite-icon-dark.icns; do
    if [ -f "$ASSET_DIR/$asset" ]; then
        rm -f "$ASSET_DIR/$asset"
        removed=$((removed + 1))
    fi
done
rmdir "$ASSET_DIR" 2>/dev/null || true

remove_path_block "$BINDIR"
remove_fish_completions

if [ "$PURGE" -eq 1 ]; then
    purge_target=${FER_HOME%/}
    if [ -z "$purge_target" ] || [ "$purge_target" = "/" ] || [ "$purge_target" = "." ] || [ "$purge_target" = "${HOME%/}" ]; then
        echo "uninstall: refusing to purge unsafe home '$FER_HOME'" >&2
        exit 1
    fi
    if [ -d "$FER_HOME" ]; then
        rm -rf "$FER_HOME"
        echo "removed $FER_HOME"
    fi
else
    echo "kept the Ferrite home at $FER_HOME (use --purge to remove it)"
fi

if [ "$removed" -eq 0 ]; then
    echo "uninstall: no Ferrite binaries found in $BINDIR" >&2
fi
