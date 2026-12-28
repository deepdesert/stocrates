#!/bin/sh
# Tries a disk image: whether the app in it is whole, and whether it starts on
# both kinds of Mac.
#
#     sh scripts/release/try.sh <Stocrates.dmg> [folder for pictures]
#
# With a folder it also opens the image and the app as a person does, in the light
# and in the dark look, and takes pictures of them. That is for GitHub's Macs,
# which have never seen the app: it opens windows, switches the look of the Mac
# and puts the app into Applications.
set -eu

dmg=$1
pictures=${2:-}
if [ -n "$pictures" ] && [ -z "${CI:-}" ]; then
    echo "Pictures are taken on GitHub's Macs only. This would change yours." >&2
    exit 1
fi

volume=$(mktemp -d)
finish() {
    hdiutil detach -quiet -force "$volume" 2>/dev/null || true
    rmdir "$volume" 2>/dev/null || true
}
trap finish EXIT

hdiutil attach -quiet -nobrowse -readonly -mountpoint "$volume" "$dmg"
[ "$(readlink "$volume/Applications")" = /Applications ]
codesign --verify --strict "$volume/Stocrates.app"
program="$volume/Stocrates.app/Contents/MacOS/stocrates"
kinds=$(lipo -archs "$program")
for kind in $kinds; do
    if arch "-$kind" /usr/bin/true 2>/dev/null; then
        said=$(arch "-$kind" "$program" --version)
        echo "$kind: $said"
    else
        echo "$kind: not tried, since this Mac cannot run it"
        # GitHub's Macs can run both.
        [ -z "${CI:-}" ] || exit 1
    fi
done

[ -n "$pictures" ] || exit 0
ditto "$volume/Stocrates.app" /Applications/Stocrates.app
finish
mkdir -p "$pictures"

# The names under the icons have to be readable in both looks. The Finder takes no
# notice when the setting is only written, so the system is asked to switch.
for look in light dark; do
    dark=false
    [ "$look" = light ] || dark=true
    osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $dark"

    open "$dmg"
    sleep 10
    screencapture -x "$pictures/image-$look.png"
    hdiutil detach -quiet -force /Volumes/Stocrates

    open /Applications/Stocrates.app
    sleep 15
    screencapture -x "$pictures/app-$look.png"
    if ! pgrep -xq stocrates; then
        echo "The app did not stay open." >&2
        exit 1
    fi
    pkill -x stocrates
done
