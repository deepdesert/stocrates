#!/bin/sh
# Signs the disk image and the app in it as the work of a known developer, and has
# Apple check both, so that a Mac opens them without a warning.
#
#     sh scripts/sign.sh <image from make-dmg.sh> <signed image>
#
# These say who signs and who asks Apple:
#
#     SIGN_AS         the certificate in the keychain, a "Developer ID Application"
#     NOTARY_KEY      the file of a team key of App Store Connect (.p8)
#     NOTARY_KEY_ID   the id of that key
#     NOTARY_ISSUER   the issuer id of the team
#
# It has the keys, so it runs nothing but Apple's own tools. The app is not
# started here, and the window is not laid out again.
set -eu

unsigned=$1
signed=$2
: "${SIGN_AS:?}" "${NOTARY_KEY:?}" "${NOTARY_KEY_ID:?}" "${NOTARY_ISSUER:?}"

work=$(mktemp -d)
volume="$work/volume"
finish() {
    hdiutil detach -quiet -force "$volume" 2>/dev/null || true
    rm -rf "$work"
}
trap finish EXIT

sign() {
    codesign --force --timestamp --sign "$SIGN_AS" "$@"
}
notary() {
    xcrun notarytool "$@" \
        --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
}

ask_apple() {
    answer="$work/answer.json"
    notary submit "$1" --wait --timeout 40m --output-format json > "$answer" || {
        cat "$answer" >&2
        exit 1
    }
    status=$(plutil -extract status raw -o - "$answer")
    echo "Apple says of ${1##*/}: $status"
    if [ "$status" != Accepted ]; then
        notary log "$(plutil -extract id raw -o - "$answer")" >&2
        exit 1
    fi
}

# What another Mac will say. One whose gatekeeper is switched off accepts
# everything, so the reason counts and not the answer.
is_trusted() {
    said=$(spctl --assess --verbose "$@" 2>&1) || {
        echo "$said" >&2
        exit 1
    }
    echo "$said"
    case "$said" in
    *"source=Notarized Developer ID"*) ;;
    *) exit 1 ;;
    esac
}

# The system may still be looking through the app.
detach() {
    for pause in 1 2 4 8 16; do
        ! hdiutil detach -quiet "$volume" || return 0
        sleep "$pause"
    done
    hdiutil detach "$volume"
}

# A copy that can be written to, so that the app is signed where it is.
hdiutil convert -quiet "$unsigned" -format UDRW -o "$work/open.dmg"
mkdir "$volume"
hdiutil attach -quiet -nobrowse -mountpoint "$volume" "$work/open.dmg"
app="$volume/Stocrates.app"
# Apple asks for the hardened runtime of every program, and takes an app only
# inside a file.
sign --options runtime "$app"
ditto -c -k --keepParent "$app" "$work/Stocrates.zip"
ask_apple "$work/Stocrates.zip"
# The answer goes along, for a Mac that has no connection.
xcrun stapler staple -q "$app"
is_trusted --type execute "$app"
rm -rf "$volume/.fseventsd" "$volume/.Trashes"
detach

rm -f "$signed"
hdiutil convert -quiet "$work/open.dmg" -format ULFO -o "$signed"
sign "$signed"
ask_apple "$signed"
xcrun stapler staple -q "$signed"
is_trusted --type open --context context:primary-signature "$signed"
