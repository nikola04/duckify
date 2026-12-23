# Layout of the DMG window, read by dmgbuild (see scripts/build-dmg.sh).
# dmgbuild writes the window's .DS_Store itself, without Finder or AppleScript,
# so it also works on a CI runner.
import os

app = defines["app"]
here = defines["here"]

format = "UDZO"
files = [(app, "Duckify.app")]
symlinks = {"Applications": "/Applications"}

# Points, as drawn in background.svg. The window height includes the title bar.
# Finder draws labels over a picture in black, in dark mode too, so the picture is light.
background = os.path.join(here, "background.tiff")
window_rect = ((200, 160), (660, 420 + 28))
icon_locations = {
    "Duckify.app": (180, 200),
    "Applications": (480, 200),
}
icon_size = 128
text_size = 13
