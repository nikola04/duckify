#!/bin/sh
# Pack an app bundle into a DMG with the Duckify background and an Applications
# shortcut. Usage: scripts/build-dmg.sh <Duckify.app> <output.dmg>
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
app="$1"
dmg="$2"
layout="$root/packaging/macos/dmg"
venv="$root/target/dmgbuild-venv"

# dmgbuild needs Python 3.11 or newer; the one from Xcode is older.
python=
for candidate in python3 python3.14 python3.13 python3.12 python3.11; do
	if command -v "$candidate" >/dev/null 2>&1 &&
		"$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 11))' 2>/dev/null; then
		python="$candidate"
		break
	fi
done
if [ -z "$python" ]; then
	echo "Building the DMG needs Python 3.11 or newer (brew install python)" >&2
	exit 1
fi

"$python" -m venv --clear "$venv"
"$venv/bin/python" -m pip install --quiet --disable-pip-version-check \
	--require-hashes --only-binary :all: -r "$layout/requirements.txt"

mkdir -p "$(dirname -- "$dmg")"
"$venv/bin/python" -m dmgbuild \
	-s "$layout/settings.py" \
	-D app="$app" \
	-D here="$layout" \
	"Duckify" "$dmg" >/dev/null
