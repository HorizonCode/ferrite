#!/bin/sh
# Build and install Ferrite (fe, fe-daemon, fe-runtime).
set -eu

PREFIX="${PREFIX:-/usr/local}"
BINDIR="$PREFIX/bin"

if ! command -v cargo >/dev/null 2>&1; then
  echo "install: cargo not found. Install Rust from https://rustup.rs" >&2
  exit 1
fi

echo "building Ferrite (release)..."
cargo build --release --workspace

echo "installing into $BINDIR"
install -d "$BINDIR"
install -m 755 target/release/fe "$BINDIR/fe"
install -m 755 target/release/fe-daemon "$BINDIR/fe-daemon"
install -m 755 target/release/fe-runtime "$BINDIR/fe-runtime"

echo "installed: $BINDIR/fe"
"$BINDIR/fe" --version
echo
echo "next: fe start <your-app> && fe save && fe startup systemd --install"
