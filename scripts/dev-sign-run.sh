#!/bin/sh
# Cargo runner (macOS): potpisuje binarni fajl stalnim sertifikatom pa ga pokreće.
#
# Keychain pamti „Always Allow“ po potpisu programa. Svaki `cargo build` pravi novi
# ad-hoc potpis, pa macOS posle svake izmene koda ponovo traži lozinku. Sa stalnim
# sertifikatom potpis ostaje isti između buildova i pitanje se javlja samo jednom.
#
# Jednom: Keychain Access → Certificate Assistant → Create a Certificate…
#   Name: Duckify Dev, Identity Type: Self Signed Root, Certificate Type: Code Signing
# Drugo ime: DUCKIFY_SIGN_IDENTITY="Moje ime" cargo run -p duckify
set -e
bin="$1"
identity="${DUCKIFY_SIGN_IDENTITY:-Duckify Dev}"
if security find-identity -p codesigning 2>/dev/null | grep -q "\"$identity\""; then
    codesign --force --sign "$identity" --identifier dev.duckify.app "$bin" 2>/dev/null \
        || echo "duckify: potpisivanje nije uspelo, Keychain će pitati za lozinku" >&2
else
    echo "duckify: nema sertifikata „$identity“ (vidi scripts/dev-sign-run.sh); Keychain će pitati posle svakog builda" >&2
fi
exec "$@"
