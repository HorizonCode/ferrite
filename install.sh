#!/bin/sh
# Build and install Ferrite (fe, fe-daemon, fe-runtime) on Unix-like systems.
# macOS, Linux and FreeBSD are supported for the daemon; Windows uses install.ps1.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PREFIX=${PREFIX:-/usr/local}
BINDIR=${BINDIR:-}
FROM_DIR=${FROM_DIR:-}
BUILD=1
UNINSTALL=0
PURGE=0

usage() {
    cat <<'EOF'
Install Ferrite from source or a staged release directory.

Usage: ./install.sh [options]

Options:
  --prefix DIR       installation prefix (default: /usr/local)
  --bindir DIR       binary directory (default: PREFIX/bin)
  --from DIR         install fe, fe-daemon and fe-runtime from DIR instead of building
  --build            force a release build (default when --from is absent)
  --uninstall        run uninstall.sh with the same prefix/bindir
  --purge            when uninstalling, also remove the Ferrite home directory
  -h, --help         show this help

Environment:
  PREFIX, BINDIR, FROM_DIR, CARGO
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --prefix) PREFIX=${2:?--prefix requires a directory}; shift 2 ;;
        --bindir) BINDIR=${2:?--bindir requires a directory}; shift 2 ;;
        --from) FROM_DIR=${2:?--from requires a directory}; BUILD=0; shift 2 ;;
        --build) BUILD=1; shift ;;
        --uninstall) UNINSTALL=1; shift ;;
        --purge) PURGE=1; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "install: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$BINDIR" ]; then
    BINDIR="$PREFIX/bin"
fi
ASSET_DIR="$PREFIX/share/ferrite/assets"

if [ "$UNINSTALL" -eq 1 ]; then
    set -- --prefix "$PREFIX" --bindir "$BINDIR"
    if [ "$PURGE" -eq 1 ]; then
        set -- "$@" --purge
    fi
    exec "$SCRIPT_DIR/uninstall.sh" "$@"
fi

if [ "$BUILD" -eq 1 ]; then
    CARGO=${CARGO:-cargo}
    if ! command -v "$CARGO" >/dev/null 2>&1; then
        echo "install: cargo not found; install Rust from https://rustup.rs or pass --from" >&2
        exit 1
    fi
    echo "building Ferrite (release)..."
    (cd "$SCRIPT_DIR" && "$CARGO" build --release --workspace)
    FROM_DIR="$SCRIPT_DIR/target/release"
fi

if [ -z "$FROM_DIR" ] || [ ! -d "$FROM_DIR" ]; then
    echo "install: release directory not found: ${FROM_DIR:-<empty>}" >&2
    exit 1
fi

for binary in fe fe-daemon fe-runtime; do
    if [ ! -f "$FROM_DIR/$binary" ]; then
        echo "install: missing $FROM_DIR/$binary" >&2
        exit 1
    fi
done

if ! install -d "$BINDIR" 2>/dev/null; then
    echo "install: cannot create $BINDIR; run with sudo or choose --prefix" >&2
    exit 1
fi

echo "installing into $BINDIR"
for binary in fe fe-daemon fe-runtime; do
    if ! install -m 755 "$FROM_DIR/$binary" "$BINDIR/$binary"; then
        echo "install: cannot write $BINDIR/$binary; run with sudo or choose --prefix" >&2
        exit 1
    fi
done

if [ -d "$SCRIPT_DIR/assets" ]; then
    if ! install -d "$ASSET_DIR"; then
        echo "install: cannot create $ASSET_DIR; run with sudo or choose --prefix" >&2
        exit 1
    fi
    for asset in ferrite-icon-dark.svg ferrite-icon-light.svg ferrite-logo-dark.svg ferrite-logo-light.svg ferrite-icon-dark.ico ferrite-icon-dark.icns; do
        if [ -f "$SCRIPT_DIR/assets/$asset" ]; then
            install -m 644 "$SCRIPT_DIR/assets/$asset" "$ASSET_DIR/$asset"
        fi
    done
    echo "installed assets: $ASSET_DIR"
else
    echo "install: assets directory not found; skipping logo and icon files" >&2
fi

echo "installed: $BINDIR/fe"
"$BINDIR/fe" --version
echo
echo "next:"
echo "  $BINDIR/fe web                     # dashboard URL + token"
echo "  $BINDIR/fe start ./your-app"
echo "  $BINDIR/fe save && $BINDIR/fe startup --install"
echo
echo "uninstall with: $SCRIPT_DIR/uninstall.sh --prefix '$PREFIX'"
