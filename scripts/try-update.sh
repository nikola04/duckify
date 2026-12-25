#!/bin/sh
# Try the updater on macOS without publishing a release.
#
# Builds two versions of a separate app, "Duckify Test" 0.0.1 and 0.0.2, and serves the
# second one from this computer as if it were on GitHub. The app runs in demo mode (test
# tones, no Spotify) with its own settings folder, so the real Duckify is not touched.
# The key is made for the test; release builds do not know it.
#
#   try-update.sh build    builds both versions (several minutes)
#   try-update.sh auto     installs 0.0.1 with automatic updates and opens it
#   try-update.sh manual   the same, with automatic updates turned off
#   try-update.sh bad      the same as manual, but the package was changed after signing
#   try-update.sh clean    removes everything this script made
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
work="$root/target/try-update"
app="/Applications/Duckify Test.app"
port=8765
source="http://127.0.0.1:$port"
old=0.0.1
new=0.0.2
dmg="Duckify-v$new-macos.dmg"
list="Duckify-v$new-update.txt"

stop() {
    # Only processes of this test: its app, and the server whose number was saved.
    pkill -f "^$app/Contents/MacOS/" 2>/dev/null && sleep 1 || true
    if [ -f "$work/server.pid" ]; then
        pid=$(cat "$work/server.pid")
        case "$(ps -p "$pid" -o command= 2>/dev/null)" in
            *"http.server $port"*) kill "$pid" ;;
        esac
        rm -f "$work/server.pid"
    fi
}

build() {
    version=$1
    # A copy, because the version is in Cargo.toml.
    mkdir -p "$work/src"
    (cd "$root" && git archive HEAD) | tar -x -C "$work/src"
    sed -i '' "s/^version = \".*\"/version = \"$version\"/" "$work/src/Cargo.toml"
    (cd "$work/src" && CARGO_TARGET_DIR="$work/cargo" \
        DUCKIFY_UPDATE_KEY="$key" DUCKIFY_UPDATE_SOURCE="$source" \
        cargo build --release -p duckify)
    bundle="$work/$version/Duckify.app"
    rm -rf "$work/$version"
    mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
    cp "$work/cargo/release/duckify" "$bundle/Contents/MacOS/Duckify-program"
    # Also after the restart, so the test never opens the real settings.
    cat > "$bundle/Contents/MacOS/Duckify" <<EOF
#!/bin/sh
export HOME="$work/home"
exec "\$(dirname "\$0")/Duckify-program" --demo
EOF
    chmod +x "$bundle/Contents/MacOS/Duckify"
    cp "$root/packaging/icons/Duckify.icns" "$bundle/Contents/Resources/"
    cp "$root/packaging/macos/Info.plist" "$bundle/Contents/Info.plist"
    for change in "CFBundleIdentifier dev.duckify.test" "CFBundleName Duckify Test" \
        "CFBundleDisplayName Duckify Test" "CFBundleShortVersionString $version" \
        "CFBundleVersion $version"; do
        /usr/libexec/PlistBuddy -c "Set :$change" "$bundle/Contents/Info.plist"
    done
    codesign --force --deep --sign - "$bundle"
}

start() {
    if [ ! -f "$work/ready" ]; then
        echo "Run '$0 build' first." >&2
        exit 1
    fi
    stop
    served="$work/server/download/v$new"
    cp "$work/$dmg" "$served/$dmg"
    [ "$1" != bad ] || printf 'changed' >> "$served/$dmg"
    rm -rf "$app" "$work/home"
    ditto "$work/$old/Duckify.app" "$app"
    config="$work/home/Library/Application Support/duckify"
    mkdir -p "$config"
    automatic=false
    [ "$1" != auto ] || automatic=true
    printf 'version = 1\n[ui]\nlanguage = "sr"\n[updates]\nautomatic = %s\n' "$automatic" \
        > "$config/config.toml"
    nohup python3 -m http.server $port --bind 127.0.0.1 --directory "$work/server" \
        > "$work/server.log" 2>&1 &
    echo $! > "$work/server.pid"
    sleep 1
    open "$app"
    echo "Opened Duckify Test $old ($1). Version $new is waiting at $source."
}

case "${1:-}" in
    build)
        stop
        rm -rf "$work/ready" "$work/server"
        mkdir -p "$work/key" "$work/server/download/v$new"
        MACOS_SIGN_P12_PASSWORD=$("$root/scripts/make-signing-cert.sh" "$work/key" | sed -n 's/^MACOS_SIGN_P12_PASSWORD: //p')
        MACOS_SIGN_P12=$(cat "$work/key/duckify-sign.p12.base64")
        export MACOS_SIGN_P12 MACOS_SIGN_P12_PASSWORD
        key=$("$root/scripts/update-key.sh" public)
        build $old
        build $new
        hdiutil create -quiet -ov -volname "Duckify Test" -srcfolder "$work/$new" "$work/$dmg"
        served="$work/server/download/v$new"
        (cd "$work" && shasum -a 256 "$dmg") > "$served/$list"
        "$root/scripts/update-key.sh" sign "$served/$list"
        printf '{"tag_name":"v%s","assets":[{"name":"%s"},{"name":"%s"},{"name":"%s.sig"}]}\n' \
            "$new" "$dmg" "$list" "$list" > "$work/server/latest.json"
        touch "$work/ready"
        echo "Ready. Next: $0 auto"
        ;;
    auto | manual | bad)
        start "$1"
        ;;
    clean)
        stop
        rm -rf "$app" "$work"
        echo "Removed Duckify Test."
        ;;
    *)
        sed -n '2,/^set -eu/p' "$0" | sed -e '/^set -eu/d' -e 's/^# \{0,1\}//'
        exit 2
        ;;
esac
