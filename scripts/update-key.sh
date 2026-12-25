#!/bin/sh
# The key that vouches for updates: the one in MACOS_SIGN_P12 (scripts/make-signing-cert.sh).
#
#   update-key.sh public              prints the public half in hex; the release build puts
#                                     it into the app as DUCKIFY_UPDATE_KEY
#   update-key.sh sign FILE           writes FILE.sig, which the app checks with it
#
# Needs MACOS_SIGN_P12 and MACOS_SIGN_P12_PASSWORD. Without them it does nothing, and
# the app only announces new versions instead of installing them.
set -eu

if [ -z "${MACOS_SIGN_P12:-}" ] || [ -z "${MACOS_SIGN_P12_PASSWORD:-}" ]; then
    echo "::warning::MACOS_SIGN_P12 or MACOS_SIGN_P12_PASSWORD is not set, so this release cannot be installed by the updater" >&2
    exit 0
fi

umask 077
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
printf '%s' "$MACOS_SIGN_P12" | base64 --decode > "$work/sign.p12"
# -legacy: the .p12 is in the older encryption that macOS reads.
openssl pkcs12 -legacy -in "$work/sign.p12" -passin env:MACOS_SIGN_P12_PASSWORD \
    -nocerts -nodes -out "$work/key.pem" 2>/dev/null \
    || openssl pkcs12 -in "$work/sign.p12" -passin env:MACOS_SIGN_P12_PASSWORD \
        -nocerts -nodes -out "$work/key.pem"

case "${1:-}" in
    public)
        openssl rsa -in "$work/key.pem" -RSAPublicKey_out -outform DER -out "$work/public.der" 2>/dev/null
        od -An -v -tx1 "$work/public.der" | tr -d ' \n'
        echo
        ;;
    sign)
        openssl dgst -sha256 -sign "$work/key.pem" -out "$2.sig" "$2"
        ;;
    *)
        echo "usage: $0 public | sign FILE" >&2
        exit 2
        ;;
esac
