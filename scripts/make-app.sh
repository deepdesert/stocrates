#!/bin/sh
# Builds Stocrates.app: the release program inside a Mac app bundle, with
# its icon, so that it can be started from the Finder or kept in the Dock.
# The bundle is written to target/release/Stocrates.app.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# A file of your own can name features to build with, such as
# STOCRATES_FEATURES=some-feature. It is not part of the repository.
STOCRATES_FEATURES=
if [ -f "$root/scripts/own.sh" ]; then
    . "$root/scripts/own.sh"
fi

if command -v mise >/dev/null 2>&1; then
    mise exec -- cargo build --release -p stocrates --features "$STOCRATES_FEATURES"
else
    cargo build --release -p stocrates --features "$STOCRATES_FEATURES"
fi

app="$root/target/release/Stocrates.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$root/target/release/stocrates" "$app/Contents/MacOS/stocrates"

# The icon: the drawing in crates/app/assets/icon.svg at the sizes the system asks for.
work=$(mktemp -d)
iconset="$work/AppIcon.iconset"
mkdir "$iconset"
sips -s format png "$root/crates/app/assets/icon.svg" --out "$work/icon.png" >/dev/null
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$work/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$work/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$work"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Stocrates</string>
    <key>CFBundleDisplayName</key>
    <string>Stocrates</string>
    <key>CFBundleIdentifier</key>
    <string>dev.stocrates.app</string>
    <key>CFBundleExecutable</key>
    <string>stocrates</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${version}</string>
    <key>CFBundleVersion</key>
    <string>${version}</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHumanReadableCopyright</key>
    <string>Copyright © 2026 Haris Khan</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.finance</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# A local signature, which a Mac with Apple silicon asks of every program.
codesign --force --sign - "$app" >/dev/null 2>&1 || true

echo "$app"
