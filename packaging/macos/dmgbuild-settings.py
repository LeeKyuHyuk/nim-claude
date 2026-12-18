# dmgbuild settings for the nim-claude DMG: a simple, pretty drag-to-install
# layout — gradient background, app icon left, Applications drop link right.
# Paths are passed through environment variables so this file stays
# location-independent (dmgbuild resolves relative paths from its own CWD).
import os

# Compressed, read-only image.
format = "UDZO"

# Contents: the .app bundle passed by the build script; dmgbuild adds the
# Applications symlink itself (see symlinks below).
files = [os.environ["NIM_DMG_APP"]]
symlinks = {"Applications": "/Applications"}

# Window: 660x400 icon view matching packaging/macos/dmg-background.png.
background = os.environ["NIM_DMG_BACKGROUND"]
window_rect = ((200, 120), (660, 400))
default_view = "icon-view"
icon_size = 100
text_size = 13

# Icon positions: app on the left, Applications shortcut on the right.
icon_locations = {
    "nim-claude.app": (165, 190),
    "Applications": (495, 190),
}
