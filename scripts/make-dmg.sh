#!/bin/sh
# Builds Stocrates as it is released and packs it into target/dmg/Stocrates.dmg:
# the window that people see after a download, with the app and the Applications
# folder to drag it to.
#
#     sh scripts/make-dmg.sh
#
# The app is for every kind of Mac, and holds nothing from files of your own. The
# image is not signed, see scripts/sign.sh. This needs Python 3.11 or later,
# cargo-about, and Rust for both kinds of Mac:
#
#     cargo install cargo-about --locked
#     rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
app="$root/target/dmg/Stocrates.app"
dmg="$root/target/dmg/Stocrates.dmg"

both="aarch64-apple-darwin x86_64-apple-darwin"
STOCRATES_PLAIN=1 STOCRATES_APP="$app" STOCRATES_TARGETS="${STOCRATES_TARGETS:-$both}" \
    sh "$root/scripts/make-app.sh"
if [ ! -s "$app/Contents/Resources/Credits.rtf" ]; then
    echo "The app lacks the licenses of its packages. Install cargo-about and build it again." >&2
    exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The picture behind the icons, also for sharp screens.
picture="$root/scripts/release/background.svg"
sips -s format png "$picture" --out "$work/background.png" >/dev/null
sips -s format png -z 656 1040 "$picture" --out "$work/background@2x.png" >/dev/null

python3 -m venv "$work/tools"
"$work/tools/bin/pip" install --quiet --disable-pip-version-check \
    --require-hashes -r "$root/scripts/release/requirements.txt"
rm -f "$dmg"
"$work/tools/bin/dmgbuild" -s "$root/scripts/release/window.py" \
    -D app="$app" -D background="$work/background.png" Stocrates "$dmg" >/dev/null

sh "$root/scripts/release/try.sh" "$dmg"
echo "$dmg"
