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
cp "$root/packaging/icons/Duckify.icns" "$bundle/Contents/Resources/Duckify.icns"
chmod +x "$bundle/Contents/MacOS/Duckify"

# Signing. With MACOS_SIGN_P12 (base64 .p12 from scripts/make-signing-cert.sh) and
# MACOS_SIGN_P12_PASSWORD, every release has the same signature, so macOS Keychain
# asks for the password once instead of after every update. Without them: ad-hoc,
# which still lets Finder launch the bundle.
if command -v codesign >/dev/null 2>&1; then
	if [ -n "${MACOS_SIGN_P12:-}" ] && [ -n "${MACOS_SIGN_P12_PASSWORD:-}" ]; then
		work=$(mktemp -d)
		keychain="$work/sign.keychain-db"
		# Also when signing fails. Deleting it takes it off the search list too.
		trap 'security delete-keychain "$keychain" 2>/dev/null || true; rm -rf "$work"' EXIT
		kc_pass=$(openssl rand -hex 16)
		printf '%s' "$MACOS_SIGN_P12" | base64 --decode > "$work/sign.p12"
		security create-keychain -p "$kc_pass" "$keychain"
		security unlock-keychain -p "$kc_pass" "$keychain"
		# On GitHub's runners codesign finds only what is in a keychain on the search list,
		# even with --keychain. The list comes quoted, one keychain per line.
		eval "set -- $(security list-keychains -d user | tr '\n' ' ')"
		security list-keychains -d user -s "$keychain" "$@"
		security import "$work/sign.p12" -k "$keychain" -P "$MACOS_SIGN_P12_PASSWORD" -T /usr/bin/codesign >/dev/null
		security set-key-partition-list -S apple-tool:,apple: -s -k "$kc_pass" "$keychain" >/dev/null
		# Self-signed is "not trusted", so find-identity -v skips it; sign by its hash.
		identity=$(security find-identity -p codesigning "$keychain" | awk '/\)/ {print $2; exit}')
		codesign --force --deep --sign "$identity" --keychain "$keychain" \
			--identifier dev.duckify.app "$bundle"
		codesign -d -r- "$bundle" 2>&1 | grep designated || true
		security delete-keychain "$keychain"
		rm -rf "$work"
		trap - EXIT
	else
		echo "No MACOS_SIGN_P12: ad-hoc signature, Keychain will ask again after this update" >&2
		codesign --force --deep --sign - "$bundle" >/dev/null
	fi
fi

"$root/scripts/build-dmg.sh" "$bundle" "$dmg"

echo "$dmg"
