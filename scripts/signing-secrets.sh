#!/bin/sh
# Gives GitHub what it needs to sign a release. It is run once, by hand, by the
# person whose Apple account it is:
#
#     sh scripts/signing-secrets.sh <certificate.p12> <AuthKey_….p8> [repositories]
#
# The first is a "Developer ID Application" certificate, exported from Xcode with
# a password. The second is a team key of App Store Connect with the role
# Developer. The script asks for the password and the issuer id and tries both.
#
# Both files become secrets of the organization on GitHub, for this repository
# or for those that are named, such as another-app,one-more. Repositories that
# have them already keep them. The password that opens the certificate does not
# go there: each of the repositories gets it in an environment, "release", which
# only a run for a version tag can use.
set -eu

certificate=$1
key=$2
root=$(cd "$(dirname "$0")/.." && pwd)
stop() {
    echo "$1" >&2
    exit 1
}

place=$(cd "$root" && gh repo view --json nameWithOwner --jq .nameWithOwner)
owner=${place%/*}
secrets=$(gh api --paginate "orgs/$owner/actions/secrets" --jq '.secrets[].name' 2>/dev/null) ||
    stop "Your GitHub login may not change the secrets of $owner yet. Allow it with
    gh auth refresh --hostname github.com --scopes admin:org
and start this again."
named=$(echo "${3:-${place#*/}}" | tr , '\n')
before=
if echo "$secrets" | grep -qx APPLE_CERTIFICATE; then
    before=$(gh api --paginate "orgs/$owner/actions/secrets/APPLE_CERTIFICATE/repositories" \
        --jq '.repositories[].name')
fi
repositories=$(printf '%s\n%s\n' "$named" "$before" | sort -u | grep .)
list=$(echo "$repositories" | paste -sd , -)

key_id=$(basename "$key" .p8)
key_id=${key_id#AuthKey_}

printf 'Password of the certificate (it is not shown): '
[ ! -t 0 ] || stty -echo
IFS= read -r PASSWORD
[ ! -t 0 ] || stty echo
export PASSWORD
printf '\nIssuer id, above the list of keys on the page: '
IFS= read -r issuer

# The system's own openssl reads what Xcode writes.
read_certificate() {
    /usr/bin/openssl pkcs12 -in "$certificate" -passin env:PASSWORD "$@" 2>/dev/null
}
about=$(read_certificate -nokeys -clcerts | /usr/bin/openssl x509 -noout -subject -enddate 2>/dev/null) ||
    stop "The certificate does not open with this password."
case "$about" in
*"Developer ID Application"*) ;;
*) stop "This is another kind of certificate. It has to be a Developer ID Application." ;;
esac
read_certificate -nocerts -nodes | grep -q "PRIVATE KEY" ||
    stop "The file has no private key. Export the certificate from Xcode, on the Mac it was made on."
echo "The certificate is right. It is good until ${about##*notAfter=}."

xcrun notarytool history --key "$key" --key-id "$key_id" --issuer "$issuer" >/dev/null ||
    stop "Apple does not accept the key."
echo "Apple accepts the key."

# They are handed over as input, so that no list of running programs shows them.
for name in $repositories; do
    gate="repos/$owner/$name/environments/release"
    echo '{"deployment_branch_policy":{"protected_branches":false,"custom_branch_policies":true}}' |
        gh api -X PUT "$gate" --input - --silent
    rules=$(gh api "$gate/deployment-branch-policies" \
        --jq '.branch_policies[] | .type + " " + .name')
    echo "$rules" | grep -qxF 'tag v*' ||
        gh api -X POST "$gate/deployment-branch-policies" -f name='v*' -f type=tag --silent
    printf %s "$PASSWORD" |
        gh secret set APPLE_CERTIFICATE_PASSWORD --env release --repo "$owner/$name"
done
give() {
    gh secret set "$1" --org "$owner" --repos "$list"
}
base64 -i "$certificate" | give APPLE_CERTIFICATE
give APPLE_API_KEY < "$key"
printf %s "$key_id" | give APPLE_API_KEY_ID
printf %s "$issuer" | give APPLE_API_ISSUER
echo "GitHub has them now, for: $list"
echo "Keep both files where you keep your passwords, and nowhere else."
