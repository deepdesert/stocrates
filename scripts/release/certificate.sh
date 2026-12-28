#!/bin/sh
# Puts the certificate into a keychain of its own on GitHub's Mac, and tells the
# steps after it what to sign with. release.yml hands it the secrets as
# CERTIFICATE, PASSWORD and KEY.
set -eu

if [ -z "$CERTIFICATE" ] || [ -z "$PASSWORD" ] || [ -z "$KEY" ]; then
    echo "::error::GitHub has no certificate to sign with. Run scripts/signing-secrets.sh once."
    exit 1
fi
umask 077
cd "$RUNNER_TEMP"
trap 'rm -f certificate.p12 certificate.pem again.p12' EXIT

printf '%s\n' "$KEY" > key.p8
printf %s "$CERTIFICATE" | base64 --decode > certificate.p12
# It is locked anew with a word of this run only, since "security" takes the word
# on its command line, where every program can read it. The key itself goes from
# one to the other and is not written down.
SECRET=$(uuidgen)
export SECRET
unlock() {
    /usr/bin/openssl pkcs12 -in certificate.p12 -passin env:PASSWORD "$@"
}
if ! unlock -nokeys -out certificate.pem; then
    echo "::error::The password does not open the certificate."
    exit 1
fi
unlock -nocerts -nodes |
    /usr/bin/openssl pkcs12 -export -inkey /dev/stdin -in certificate.pem \
        -passout env:SECRET -out again.p12

keychain="$RUNNER_TEMP/release.keychain-db"
security create-keychain -p "$SECRET" "$keychain"
security set-keychain-settings -lut 7200 "$keychain"
security unlock-keychain -p "$SECRET" "$keychain"
# Only codesign may use it without asking.
security import again.p12 -k "$keychain" -P "$SECRET" -T /usr/bin/codesign
security set-key-partition-list -S apple-tool:,apple: -s -k "$SECRET" "$keychain" >/dev/null
security list-keychains -d user -s "$keychain"

found=$(security find-identity -p codesigning "$keychain" |
    sed -n 's/.*) \([0-9A-F]\{40\}\) "Developer ID Application.*/\1/p' | head -1)
if [ -z "$found" ]; then
    echo "::error::The certificate is not a Developer ID Application."
    exit 1
fi
{
    echo "SIGN_AS=$found"
    echo "NOTARY_KEY=$RUNNER_TEMP/key.p8"
} >> "$GITHUB_ENV"
