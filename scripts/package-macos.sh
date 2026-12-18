#!/bin/sh
# Build a Finder-launchable macOS app bundle.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
bundle="$root/target/release/Duckify.app"

cargo build --release -p duckify
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp "$root/target/release/duckify" "$bundle/Contents/MacOS/Duckify"
cp "$root/packaging/macos/Info.plist" "$bundle/Contents/Info.plist"
chmod +x "$bundle/Contents/MacOS/Duckify"

# Ad-hoc signing lets macOS launch the local bundle from Finder. A proper
# Developer ID identity can be applied afterwards for distribution.
if command -v codesign >/dev/null 2>&1; then
	codesign --force --deep --sign - "$bundle" >/dev/null
fi

echo "$bundle"
