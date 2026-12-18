#!/bin/sh
# Build a Finder-launchable macOS app bundle.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
bundle="$root/target/release/Duckify.app"
release_tag="${DUCKIFY_RELEASE_TAG:-local}"
dmg="$root/target/release/Duckify-${release_tag}-macos.dmg"

mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"

if [ "${DUCKIFY_MACOS_UNIVERSAL:-0}" = "1" ]; then
    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    cargo build --release --target aarch64-apple-darwin -p duckify
    cargo build --release --target x86_64-apple-darwin -p duckify
    lipo -create \
        "$root/target/aarch64-apple-darwin/release/duckify" \
        "$root/target/x86_64-apple-darwin/release/duckify" \
        -output "$bundle/Contents/MacOS/Duckify"
else
    cargo build --release -p duckify
    cp "$root/target/release/duckify" "$bundle/Contents/MacOS/Duckify"
fi

cp "$root/packaging/macos/Info.plist" "$bundle/Contents/Info.plist"
chmod +x "$bundle/Contents/MacOS/Duckify"

# Ad-hoc signing lets macOS launch the local bundle from Finder. A proper
# Developer ID identity can be applied afterwards for distribution.
if command -v codesign >/dev/null 2>&1; then
	codesign --force --deep --sign - "$bundle" >/dev/null
fi

hdiutil create \
	-volname "Duckify" \
	-srcfolder "$bundle" \
	-ov \
	-format UDZO \
	"$dmg" >/dev/null

echo "$dmg"
