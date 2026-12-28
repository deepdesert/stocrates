# The window of the disk image, for dmgbuild: its size, what is in it and where.
# The places go with the picture in background.svg.

app = defines["app"]  # noqa: F821 (dmgbuild brings it)

files = [app]
symlinks = {"Applications": "/Applications"}
icon = app + "/Contents/Resources/AppIcon.icns"
background = defines["background"]  # noqa: F821

window_rect = ((240, 240), (520, 328))
icon_size = 96
text_size = 13
icon_locations = {"Stocrates.app": (132, 133), "Applications": (388, 133)}

# Smaller than the usual kind, and every Mac since 2015 reads it.
format = "ULFO"
# Room is left for the signature, which goes into the app while it is in here.
shrink = False
