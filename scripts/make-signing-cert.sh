#!/bin/sh
# Make Duckify's own self-signed code signing certificate, once.
#
# Why: signed with the same certificate, every release has the same designated
# requirement, so macOS sees one app and not a new one each time. The key also signs
# the packages for the updater (scripts/update-key.sh).
#
# Keychain still wants the password for each new build, because it trusts only Apple's
# certificates across builds. Updates from inside the app avoid that: the old version
# gives the login to the new one (bin/duckify/src/handover.rs).
#
# It does not replace a paid Developer ID: Gatekeeper still warns on first open.
#
# Usage: scripts/make-signing-cert.sh [output folder]
# Then on GitHub (Settings → Secrets and variables → Actions) add:
#   MACOS_SIGN_P12           contents of duckify-sign.p12.base64
#   MACOS_SIGN_P12_PASSWORD  the password this script prints
# Keep the .p12 somewhere safe: with a new certificate, installed versions refuse the
# next update and it has to be downloaded by hand.
set -eu

out="${1:-.}"
mkdir -p "$out"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cat > "$tmp/cert.cnf" <<'CNF'
[req]
distinguished_name=dn
x509_extensions=ext
prompt=no
[dn]
CN=Duckify Self Signed
[ext]
basicConstraints=critical,CA:false
keyUsage=critical,digitalSignature
extendedKeyUsage=critical,codeSigning
CNF

password=$(openssl rand -hex 16)
openssl req -x509 -newkey rsa:2048 -nodes -days 7300 \
    -keyout "$tmp/key.pem" -out "$tmp/cert.pem" -config "$tmp/cert.cnf" 2>/dev/null
# -legacy: macOS `security import` does not read the newer p12 encryption.
openssl pkcs12 -export -legacy -inkey "$tmp/key.pem" -in "$tmp/cert.pem" \
    -out "$out/duckify-sign.p12" -passout "pass:$password" 2>/dev/null \
    || openssl pkcs12 -export -inkey "$tmp/key.pem" -in "$tmp/cert.pem" \
        -out "$out/duckify-sign.p12" -passout "pass:$password"
base64 < "$out/duckify-sign.p12" | tr -d '\n' > "$out/duckify-sign.p12.base64"

echo "Made $out/duckify-sign.p12 and $out/duckify-sign.p12.base64"
echo "MACOS_SIGN_P12_PASSWORD: $password"
