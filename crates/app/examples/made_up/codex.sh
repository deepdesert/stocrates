#!/bin/sh
# A made-up `codex` for pictures of the window. It answers what the app asks
# the real one, for accounts that do not exist, and reaches no network.
who=$(basename "$(dirname "${CODEX_HOME:-/none/none}")")
four=01a2b400-0000-7000-8000-000000000004
case "$1" in
--version)
    echo "codex-cli 0.171.0"
    ;;
plugin)
    echo '{"installed":[{"pluginId":"stocrates@stocrates","version":"0.0.9","installed":true,"enabled":true}],"available":[]}'
    ;;
app-server)
    email=sam@example.net
    plan=prolite
    used=0
    if [ "$who" = "$four" ]; then
        email=sam@example.com
        plan=plus
        used=64
    fi
    week=$(($(date +%s) + 590000))
    while read -r line; do
        id=$(printf '%s' "$line" | sed -E 's/.*"id":([0-9]+).*/\1/')
        case "$line" in
        *'"initialize"'*) echo "{\"id\":$id,\"result\":{}}" ;;
        *model/list*) echo "{\"id\":$id,\"result\":{\"data\":[{\"model\":\"gpt-6.3-astra\",\"displayName\":\"GPT-6.3-Astra\",\"isDefault\":true,\"supportedReasoningEfforts\":[{\"reasoningEffort\":\"low\"},{\"reasoningEffort\":\"high\"}]},{\"model\":\"gpt-6-luna\",\"displayName\":\"GPT-6-Luna\"}],\"nextCursor\":null}}" ;;
        *account/read*) echo "{\"id\":$id,\"result\":{\"account\":{\"type\":\"chatgpt\",\"email\":\"$email\",\"planType\":\"$plan\"}}}" ;;
        *rateLimits/read*) echo "{\"id\":$id,\"result\":{\"rateLimits\":{\"limitId\":\"codex\",\"primary\":{\"usedPercent\":$used,\"windowDurationMins\":10080,\"resetsAt\":$week},\"secondary\":null}}}" ;;
        *login/start*) echo "{\"id\":$id,\"result\":{\"type\":\"chatgpt\",\"loginId\":\"1\",\"authUrl\":\"https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback\"}}" ;;
        esac
    done
    ;;
esac
