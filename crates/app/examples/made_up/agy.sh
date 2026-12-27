#!/bin/sh
# A made-up `agy` for pictures of the window. It answers what the app asks the
# real one, for a login that does not exist, and reaches no network.
case "$1" in
--version)
    echo "1.5.30"
    ;;
usage)
    week=$(date -u -v+4d +%Y-%m-%dT%H:00:00Z)
    soon=$(date -u -v+3H +%Y-%m-%dT%H:00:00Z)
    printf '{"status":"SUCCESS","command":{"name":"usage","data":{"groups":[{"name":"Gemini models","buckets":[{"id":"a","window":"weekly","remaining_fraction":0.71,"reset_time":"%s"},{"id":"b","window":"5h","remaining_fraction":0.93,"reset_time":"%s"}]},{"name":"Other models","buckets":[{"id":"c","window":"weekly","remaining_fraction":0.16,"reset_time":"%s"}]}]}}}\n' "$week" "$soon" "$week"
    ;;
esac
