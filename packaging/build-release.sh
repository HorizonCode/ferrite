#!/bin/sh
# Build a self-contained Ferrite release directory and tarball.
# Run this on the target OS/architecture (or point --from at prebuilt binaries).
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}
FROM_DIR=${FROM_DIR:-"$ROOT/target/release"}
BUILD=1

usage() {
    cat <<'EOF'
Build a Ferrite release directory and .tar.gz for the current Unix platform.

Usage: packaging/build-release.sh [options]

Options:
  --version VERSION   package version (default: workspace version)
  --from DIR          use prebuilt binaries from DIR (implies --no-build)
  --no-build          do not run cargo build --release
  -h, --help          show this help

The output is written to dist/.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION=${2:?--version requires a value}; shift 2 ;;
        --from) FROM_DIR=${2:?--from requires a directory}; BUILD=0; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "build-release: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$VERSION" ]; then
    echo "build-release: could not determine the version" >&2
    exit 1
fi

if [ "$BUILD" -eq 1 ]; then
    (cd "$ROOT" && cargo build --release --workspace)
    FROM_DIR="$ROOT/target/release"
fi

case "$(uname -s)" in
    Darwin) OS=macos ;;
    Linux) OS=linux ;;
    FreeBSD) OS=freebsd ;;
    *) OS=$(uname -s | tr '[:upper:]' '[:lower:]') ;;
esac
case "$(uname -m)" in
    arm64|aarch64) ARCH=aarch64 ;;
    x86_64|amd64) ARCH=x86_64 ;;
    *) ARCH=$(uname -m) ;;
esac

STAGE="$ROOT/dist/ferrite-$VERSION-$OS-$ARCH"
rm -rf "$STAGE"
mkdir -p "$STAGE/bin" "$STAGE/share/ferrite/assets"
for binary in fe fe-daemon fe-runtime; do
    if [ ! -f "$FROM_DIR/$binary" ]; then
        echo "build-release: missing $FROM_DIR/$binary" >&2
        exit 1
    fi
    install -m 755 "$FROM_DIR/$binary" "$STAGE/bin/$binary"
done
cp "$ROOT/README.md" "$ROOT/LICENSE" "$STAGE/"
cp "$ROOT/install.sh" "$ROOT/uninstall.sh" "$STAGE/share/ferrite/"
cp "$ROOT"/assets/* "$STAGE/share/ferrite/assets/"
if command -v xattr >/dev/null 2>&1; then
    xattr -cr "$STAGE"
fi

ARCHIVE="$ROOT/dist/ferrite-$VERSION-$OS-$ARCH.tar.gz"
rm -f "$ARCHIVE"
tar -C "$ROOT/dist" -czf "$ARCHIVE" "ferrite-$VERSION-$OS-$ARCH"

echo "created $ARCHIVE"
echo "stage:   $STAGE"
