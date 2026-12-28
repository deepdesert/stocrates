#!/bin/sh
# Builds Stocrates.app: the release program inside a Mac app bundle, with
# its icon, so that it can be started from the Finder or kept in the Dock.
# The bundle is written to target/release/Stocrates.app.
#
# scripts/make-dmg.sh sets two things: STOCRATES_TARGETS names the kinds of Mac
# the program is for, when it is for more than this one, and STOCRATES_APP is
# where the bundle goes instead.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"

# A file of your own can name features to build with, such as
# STOCRATES_FEATURES=some-feature. It is not part of the repository, and
# STOCRATES_PLAIN=1 builds without it.
STOCRATES_FEATURES=
if [ -z "${STOCRATES_PLAIN:-}" ] && [ -f "$root/scripts/own.sh" ]; then
    . "$root/scripts/own.sh"
fi

run_cargo() {
    if command -v mise >/dev/null 2>&1; then
        mise exec -- cargo "$@"
    else
        cargo "$@"
    fi
}

set --
[ -z "${STOCRATES_PLAIN:-}" ] || set -- --locked
for target in ${STOCRATES_TARGETS:-}; do
    set -- "$@" --target "$target"
done
run_cargo build --release -p stocrates --features "$STOCRATES_FEATURES" "$@"

app=${STOCRATES_APP:-"$root/target/release/Stocrates.app"}
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
if [ -z "${STOCRATES_TARGETS:-}" ]; then
    cp "$root/target/release/stocrates" "$app/Contents/MacOS/stocrates"
else
    # One file that holds the program for each of them.
    set --
    for target in $STOCRATES_TARGETS; do
        set -- "$@" "$root/target/$target/release/stocrates"
    done
    lipo -create "$@" -output "$app/Contents/MacOS/stocrates"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The licenses of all packages in the program, for the About window. An app for
# others has to carry them. One for yourself is built without cargo-about too.
if command -v cargo-about >/dev/null 2>&1; then
    run_cargo about generate --locked --fail \
        --config "$root/scripts/release/about.toml" \
        --manifest-path "$root/crates/app/Cargo.toml" \
        --output-file "$work/licenses.html" "$root/scripts/release/licenses.hbs"
    textutil -convert rtf "$work/licenses.html" -output "$work/licenses.rtf"
    # The colors by their names, so that they follow the light and the dark look.
    sed -e 's/\\cssrgb\\c0\\c0\\c0;/\\cssrgb\\c0\\c0\\c0\\cname textColor;/' \
        -e 's/\\cssrgb\\c0\\c0\\c93333;/\\cssrgb\\c0\\c0\\c93333\\cname linkColor;/' \
        -e 's/\\cf0/\\cf2/g' \
        "$work/licenses.rtf" > "$app/Contents/Resources/Credits.rtf"
fi

# The icon: the drawing in crates/app/assets/icon.svg at the sizes the system asks for.
iconset="$work/AppIcon.iconset"
mkdir "$iconset"
sips -s format png "$root/crates/app/assets/icon.svg" --out "$work/icon.png" >/dev/null
for size in 16 32 128 256 512; do
    double=$((size * 2))
    sips -z "$size" "$size" "$work/icon.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$double" "$double" "$work/icon.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"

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
