#!/bin/sh
# Build a macOS .pkg containing fe, fe-daemon and fe-runtime.
# Run on macOS with Xcode command-line tools (pkgbuild) installed.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
VERSION=${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}
ARCH=${ARCH:-}
PREFIX=${PREFIX:-/usr/local}
FROM_DIR=${FROM_DIR:-"$ROOT/target/release"}
DIST_DIR=${DIST_DIR:-"$ROOT/dist"}
BUILD=1
SIGN_ID=${SIGN_ID:-}

usage() {
    cat <<'EOF'
Build a macOS .pkg for Ferrite.

Usage: packaging/macos/build-pkg.sh [options]

Options:
  --version VERSION   package version (default: workspace version)
  --arch ARCH         architecture label (default: the host, e.g. aarch64)
  --prefix DIR        install prefix (default: /usr/local)
  --from DIR          use prebuilt binaries from DIR (implies --no-build)
  --no-build          do not run cargo build --release
  --dist DIR          output directory (default: dist/)
  --sign IDENTITY     codesign the package with this identity
  -h, --help          show this help

The output is written to dist/Ferrite-VERSION-ARCH.pkg, so the arm64 and x86_64
packages of one release have different names.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION=${2:?--version requires a value}; shift 2 ;;
        --arch) ARCH=${2:?--arch requires a value}; shift 2 ;;
        --prefix) PREFIX=${2:?--prefix requires a directory}; shift 2 ;;
        --from) FROM_DIR=${2:?--from requires a directory}; BUILD=0; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --dist) DIST_DIR=${2:?--dist requires a directory}; shift 2 ;;
        --sign) SIGN_ID=${2:?--sign requires an identity}; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "build-pkg: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ "$(uname -s)" != "Darwin" ]; then
    echo "build-pkg: macOS is required to build a .pkg" >&2
    exit 1
fi
if ! command -v pkgbuild >/dev/null 2>&1; then
    echo "build-pkg: pkgbuild not found; install Xcode command-line tools" >&2
    exit 1
fi
if [ "$BUILD" -eq 1 ]; then
    (cd "$ROOT" && cargo build --release --workspace)
    FROM_DIR="$ROOT/target/release"
fi

case "$PREFIX" in
    /*) ;;
    *) echo "build-pkg: --prefix must be absolute" >&2; exit 1 ;;
esac

if [ -z "$ARCH" ]; then
    case "$(uname -m)" in
        arm64|aarch64) ARCH=aarch64 ;;
        x86_64|amd64) ARCH=x86_64 ;;
        *) ARCH=$(uname -m) ;;
    esac
fi

mkdir -p "$DIST_DIR"
STAGE="$DIST_DIR/pkgroot"
rm -rf "$STAGE"
BIN_DIR="$STAGE$PREFIX/bin"
SHARE_DIR="$STAGE$PREFIX/share/ferrite"
ASSET_DIR="$SHARE_DIR/assets"
mkdir -p "$BIN_DIR" "$ASSET_DIR"
for binary in fe fe-daemon fe-runtime; do
    if [ ! -f "$FROM_DIR/$binary" ]; then
        echo "build-pkg: missing $FROM_DIR/$binary" >&2
        exit 1
    fi
    install -m 755 "$FROM_DIR/$binary" "$BIN_DIR/$binary"
done
cp "$ROOT/install.sh" "$ROOT/uninstall.sh" "$SHARE_DIR/"
cp "$ROOT/README.md" "$ROOT/LICENSE" "$SHARE_DIR/"
cp "$ROOT"/assets/* "$ASSET_DIR/"
if command -v xattr >/dev/null 2>&1; then
    xattr -cr "$STAGE"
fi

OUT="$DIST_DIR/Ferrite-$VERSION-$ARCH.pkg"
rm -f "$OUT"
if [ -n "$SIGN_ID" ]; then
    pkgbuild --root "$STAGE" --identifier dev.ferrite.cli --version "$VERSION" \
        --install-location / --sign "$SIGN_ID" "$OUT"
else
    pkgbuild --root "$STAGE" --identifier dev.ferrite.cli --version "$VERSION" \
        --install-location / "$OUT"
fi

echo "created $OUT"
