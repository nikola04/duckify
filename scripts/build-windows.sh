#!/usr/bin/env bash
# Cross-builds the Windows app from macOS with MinGW-w64.
# Output: target/x86_64-pc-windows-gnu/debug/duckly-app.exe
#
# Debug profile on purpose: GPUI precompiles its Windows shaders with fxc.exe only when
# the build runs ON Windows in release. Built from a Mac, the shaders are compiled when
# the app starts, which only the debug code path does. Dependencies are still optimized
# (profile.dev.package."*" in Cargo.toml), so it is fast enough.
set -euo pipefail
cd "$(dirname "$0")/.."

TARGET=x86_64-pc-windows-gnu

need() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "missing: $1  ->  $2" >&2
    exit 1
  fi
}
need rustup "install it from https://rustup.rs (Homebrew's rust cannot add targets)"
need x86_64-w64-mingw32-gcc "brew install mingw-w64"
need cmake "brew install cmake (aws-lc-sys, the TLS crypto, may need it)"

echo "==> rust target $TARGET"
rustup target add "$TARGET"

echo "==> build"
cargo build --target "$TARGET"

# The built-in player: an unpacked libmpv build for Windows (decision 013), e.g. from
# `scripts/fetch-libmpv.sh x86_64-pc-windows-gnu <folder>`, goes next to the exe.
if [ -n "${LIBMPV_DIR:-}" ]; then
  cp "$LIBMPV_DIR"/*.dll "target/$TARGET/debug/"
  echo "==> libmpv copied next to the exe"
fi

echo
echo "==> done: target/$TARGET/debug/duckify.exe"
if [ -n "${LIBMPV_DIR:-}" ]; then
  echo "    copy the exe and the DLLs next to it to a Windows machine."
else
  echo "    copy it to a Windows machine and run it. For the built-in player, put"
  echo "    libmpv-2.dll (and its DLLs) next to it, or set LIBMPV_DIR when building."
fi
