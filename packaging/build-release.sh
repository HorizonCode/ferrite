#!/bin/sh
# Build a self-contained Ferrite release directory and archive for a target.
# Run this on the target OS/architecture, or point --from at prebuilt binaries.
set -eu

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)}
TARGET=${TARGET:-}
OS=${OS:-}
OS_FROM_FLAG=0
ARCH=${ARCH:-}
FROM_DIR=${FROM_DIR:-}
DIST_DIR=${DIST_DIR:-"$ROOT/dist"}
FORMAT=${FORMAT:-}
CARGO=${CARGO:-cargo}
BUILD=1
WEB=1
PKG=1
CHECKSUM=1

usage() {
    cat <<'EOF'
Build a Ferrite release directory and archive for the current or a selected target.

Usage: packaging/build-release.sh [options]

Options:
  --version VERSION   package version (default: workspace version)
  --target TRIPLE     Rust target triple, e.g. aarch64-apple-darwin or
                      x86_64-pc-windows-msvc
  --os OS             override the archive OS label (macos, linux, windows, ...)
  --arch ARCH         override the archive architecture label
  --from DIR          use prebuilt binaries from DIR (implies --no-build)
  --no-build          do not run cargo build --release
  --no-web            do not rebuild the web UI before compiling
  --no-pkg            do not build a macOS .pkg on macOS
  --dist DIR          output directory (default: dist/)
  --format FORMAT     archive format: tar.gz or zip (default: zip for Windows,
                      tar.gz otherwise)
  --no-checksum       do not write a .sha256 file next to the archive
  -h, --help          show this help

When --target is set without --from, the build is written to
target/<triple>/release. The target must be installed with rustup and its linker
must be available. Native release runners are the simplest way to build every
platform; see .github/workflows/release-bundles.yml.
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version) VERSION=${2:?--version requires a value}; shift 2 ;;
        --target) TARGET=${2:?--target requires a value}; shift 2 ;;
        --os) OS=${2:?--os requires a value}; OS_FROM_FLAG=1; shift 2 ;;
        --arch) ARCH=${2:?--arch requires a value}; shift 2 ;;
        --from) FROM_DIR=${2:?--from requires a directory}; BUILD=0; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --no-web) WEB=0; shift ;;
        --no-pkg) PKG=0; shift ;;
        --dist) DIST_DIR=${2:?--dist requires a directory}; shift 2 ;;
        --format) FORMAT=${2:?--format requires a value}; shift 2 ;;
        --no-checksum) CHECKSUM=0; shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "build-release: unknown option $1" >&2; usage >&2; exit 2 ;;
    esac
done

if [ -z "$VERSION" ]; then
    echo "build-release: could not determine the version" >&2
    exit 1
fi

# Windows sets OS=Windows_NT in the environment. Treat any Windows-like
# value as the windows label, so the archive gets the right name and format.
if [ -n "$OS" ]; then
    OS=$(printf '%s' "$OS" | tr '[:upper:]' '[:lower:]')
    case "$OS" in
        windows_nt|windows*|mingw*|msys*|cygwin*) OS=windows ;;
    esac
fi

# The dashboard is embedded in fe-daemon at compile time, so build it before
# cargo reads crates/ferrite-assets/web. This keeps the bundle from shipping a
# stale UI.
build_web() {
    if ! command -v npm >/dev/null 2>&1; then
        echo "build-release: npm is required to rebuild the web UI; install Node.js or pass --no-web" >&2
        exit 1
    fi
    echo "rebuilding the web UI..."
    if [ -f "$ROOT/web/package-lock.json" ]; then
        (cd "$ROOT/web" && npm ci --no-audit --no-fund)
    else
        (cd "$ROOT/web" && npm install --no-audit --no-fund)
    fi
    (cd "$ROOT/web" && npm run build)
    if [ ! -f "$ROOT/crates/ferrite-assets/web/index.html" ]; then
        echo "build-release: the web build did not write crates/ferrite-assets/web/index.html" >&2
        exit 1
    fi
}

if [ "$BUILD" -eq 1 ]; then
    if [ "$WEB" -eq 1 ]; then
        build_web
    fi
    if [ -n "$TARGET" ]; then
        (cd "$ROOT" && "$CARGO" build --release --workspace --target "$TARGET")
        FROM_DIR="$ROOT/target/$TARGET/release"
    else
        (cd "$ROOT" && "$CARGO" build --release --workspace)
        FROM_DIR="$ROOT/target/release"
    fi
fi

if [ -z "$FROM_DIR" ]; then
    if [ -n "$TARGET" ]; then
        FROM_DIR="$ROOT/target/$TARGET/release"
    else
        FROM_DIR="$ROOT/target/release"
    fi
fi
if [ ! -d "$FROM_DIR" ]; then
    echo "build-release: release directory not found: $FROM_DIR" >&2
    exit 1
fi
case "$FROM_DIR" in
    /*) ;;
    *) FROM_DIR=$(CDPATH= cd -- "$FROM_DIR" && pwd) ;;
esac

if [ -n "$TARGET" ]; then
    if [ "$OS_FROM_FLAG" -eq 0 ]; then
        case "$TARGET" in
            *windows*) OS=windows ;;
            *apple-darwin*) OS=macos ;;
            *linux*) OS=linux ;;
            *freebsd*) OS=freebsd ;;
        esac
    fi
    case "$TARGET" in
        aarch64*|arm64*) [ -n "$ARCH" ] || ARCH=aarch64 ;;
        x86_64*|amd64*) [ -n "$ARCH" ] || ARCH=x86_64 ;;
        i686*|i386*) [ -n "$ARCH" ] || ARCH=x86 ;;
        armv7*|armv6*) [ -n "$ARCH" ] || ARCH=arm ;;
        riscv64*) [ -n "$ARCH" ] || ARCH=riscv64 ;;
    esac
    if [ -z "$ARCH" ]; then
        ARCH=${TARGET%%-*}
    fi
fi

if [ -z "$OS" ]; then
    case "$(uname -s)" in
        Darwin) OS=macos ;;
        Linux) OS=linux ;;
        FreeBSD) OS=freebsd ;;
        MINGW*|MSYS*|CYGWIN*|Windows_NT) OS=windows ;;
        *) OS=$(uname -s | tr '[:upper:]' '[:lower:]') ;;
    esac
fi
if [ -z "$ARCH" ]; then
    case "$(uname -m)" in
        arm64|aarch64) ARCH=aarch64 ;;
        x86_64|amd64) ARCH=x86_64 ;;
        i386|i686) ARCH=x86 ;;
        *) ARCH=$(uname -m) ;;
    esac
fi

EXE_SUFFIX=
case "$OS" in
    windows*) EXE_SUFFIX=.exe ;;
esac

if [ -z "$FORMAT" ]; then
    case "$OS" in
        windows*) FORMAT=zip ;;
        *) FORMAT=tar.gz ;;
    esac
fi
case "$FORMAT" in
    tar.gz|zip) ;;
    *) echo "build-release: unsupported archive format '$FORMAT' (use tar.gz or zip)" >&2; exit 2 ;;
esac

mkdir -p "$DIST_DIR"
STAGE="$DIST_DIR/ferrite-$VERSION-$OS-$ARCH"
rm -rf "$STAGE"
mkdir -p "$STAGE/bin"

for binary in fe fe-daemon fe-runtime; do
    source="$FROM_DIR/$binary$EXE_SUFFIX"
    if [ ! -f "$source" ]; then
        echo "build-release: missing $source" >&2
        exit 1
    fi
    cp "$source" "$STAGE/bin/$binary$EXE_SUFFIX"
    chmod 755 "$STAGE/bin/$binary$EXE_SUFFIX" 2>/dev/null || true
done

if [ "$EXE_SUFFIX" = ".exe" ]; then
    mkdir -p "$STAGE/assets"
    cp "$ROOT/install.ps1" "$ROOT/uninstall.ps1" "$ROOT/README.md" "$ROOT/LICENSE" "$STAGE/"
    cp "$ROOT"/assets/* "$STAGE/assets/"
else
    mkdir -p "$STAGE/share/ferrite/assets"
    cp "$ROOT/install.sh" "$ROOT/uninstall.sh" "$STAGE/share/ferrite/"
    cp "$ROOT/README.md" "$ROOT/LICENSE" "$STAGE/"
    cp "$ROOT"/assets/* "$STAGE/share/ferrite/assets/"
fi

if command -v xattr >/dev/null 2>&1; then
    xattr -cr "$STAGE"
fi

ARCHIVE="$DIST_DIR/ferrite-$VERSION-$OS-$ARCH.$FORMAT"
rm -f "$ARCHIVE"
case "$FORMAT" in
    tar.gz)
        tar -C "$DIST_DIR" -czf "$ARCHIVE" "$(basename "$STAGE")"
        ;;
    zip)
        if command -v zip >/dev/null 2>&1; then
            (cd "$DIST_DIR" && zip -qr "$(basename "$ARCHIVE")" "$(basename "$STAGE")")
        elif command -v python3 >/dev/null 2>&1; then
            python3 - "$STAGE" "$ARCHIVE" <<'PY'
import os
import sys
import zipfile

stage, archive = sys.argv[1], sys.argv[2]
base = os.path.dirname(stage)
with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
    for root, _dirs, files in os.walk(stage):
        for name in files:
            path = os.path.join(root, name)
            bundle.write(path, os.path.relpath(path, base))
PY
        elif command -v python >/dev/null 2>&1; then
            python - "$STAGE" "$ARCHIVE" <<'PY'
import os
import sys
import zipfile

stage, archive = sys.argv[1], sys.argv[2]
base = os.path.dirname(stage)
with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as bundle:
    for root, _dirs, files in os.walk(stage):
        for name in files:
            path = os.path.join(root, name)
            bundle.write(path, os.path.relpath(path, base))
PY
        else
            echo "build-release: zip or Python is required to create a .zip archive" >&2
            exit 1
        fi
        ;;
esac

if [ "$CHECKSUM" -eq 1 ]; then
    archive_name=$(basename "$ARCHIVE")
    if command -v sha256sum >/dev/null 2>&1; then
        (cd "$DIST_DIR" && sha256sum "$archive_name" > "$archive_name.sha256")
    elif command -v shasum >/dev/null 2>&1; then
        (cd "$DIST_DIR" && shasum -a 256 "$archive_name" > "$archive_name.sha256")
    fi
fi

# A macOS bundle also gets a .pkg, built from the same binaries.
if [ "$PKG" -eq 1 ] && [ "$OS" = macos ]; then
    if [ "$(uname -s)" != "Darwin" ]; then
        echo "build-release: skipping the .pkg; it can only be built on macOS" >&2
    elif ! command -v pkgbuild >/dev/null 2>&1; then
        echo "build-release: skipping the .pkg; pkgbuild not found (install Xcode command line tools)" >&2
    else
        echo "building the macOS package..."
        "$ROOT/packaging/macos/build-pkg.sh" \
            --version "$VERSION" \
            --arch "$ARCH" \
            --from "$FROM_DIR" \
            --no-build \
            --dist "$DIST_DIR"
    fi
fi

echo "created $ARCHIVE"
if [ "$CHECKSUM" -eq 1 ] && [ -f "$ARCHIVE.sha256" ]; then
    echo "sha256:  $ARCHIVE.sha256"
fi
echo "stage:   $STAGE"
if [ -f "$DIST_DIR/Ferrite-$VERSION-$ARCH.pkg" ]; then
    echo "pkg:     $DIST_DIR/Ferrite-$VERSION-$ARCH.pkg"
fi
