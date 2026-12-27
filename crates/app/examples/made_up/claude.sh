#!/bin/sh
# A made-up `claude` for pictures of the window. It answers what the app asks
# the real one, for accounts that do not exist, and reaches no network.
who=$(basename "$(dirname "${CLAUDE_CONFIG_DIR:-/none/none}")")
one=01a2b400-0000-7000-8000-000000000001
two=01a2b400-0000-7000-8000-000000000002
case "$1 $2" in
"--version ")
    echo "2.1.358 (Claude Code)"
    ;;
"plugin list")
    echo '[]'
    ;;
"auth status")
    case "$who" in
    "$one") echo '{"loggedIn":true,"email":"sam@example.com","orgId":"o1","orgName":"sam@example.com'"'"'s Organization","subscriptionType":"max","planTier":"max_20x"}' ;;
    "$two") echo '{"loggedIn":true,"email":"sam@example.org","orgId":"o2","orgName":"Example Ltd","subscriptionType":"team"}' ;;
    *)
        echo '{"loggedIn":false}'
        exit 1
        ;;
    esac
    ;;
"auth login")
    "$BROWSER" 'https://claude.com/cai/oauth/authorize?code=true&redirect_uri=http%3A%2F%2Flocalhost%3A5123%2Fcallback'
    sleep 120
    ;;
"-p --setting-sources")
    # A conversation: a question on each line, and a made-up answer to each.
    say() { printf '%s\n' "$1"; }
    looks() { say "{\"type\":\"assistant\",\"message\":{\"content\":[{\"type\":\"tool_use\",\"name\":\"$1\",\"input\":$2}]}}"; }
    words() { say "{\"type\":\"stream_event\",\"event\":{\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"$1\"}}}"; }
    efforts='"supportedEffortLevels":["low","medium","high","xhigh","max"]'
    while read -r line; do
        case "$line" in
        *'"initialize"'*)
            # Greeted, it names the models of the plan.
            say "{\"type\":\"control_response\",\"response\":{\"subtype\":\"success\",\"request_id\":\"greet\",\"response\":{\"models\":[{\"value\":\"default\",\"resolvedModel\":\"m-1\"},{\"value\":\"opus\",\"resolvedModel\":\"m-1\",\"displayName\":\"Opus 5.6\",$efforts},{\"value\":\"fable\",\"displayName\":\"Fable 5.2\",$efforts},{\"value\":\"sonnet\",\"displayName\":\"Sonnet 5.6\",$efforts},{\"value\":\"haiku\",\"displayName\":\"Haiku 5.5\",$efforts}]}}}"
            continue
            ;;
        *"bring the insights"*)
            # A search for insights. The second look-up waits, so that a picture
            # can show it under way.
            looks mcp__stocks__portfolio '{}'
            looks mcp__stocks__compare '{"symbols":["SAMPLEB","SAMPLEA","^GSPC"],"range":"3m"}'
            looks WebSearch '{"query":"Sample D Company news 2 January 2026"}'
            looks WebFetch '{"url":"https://www.example.com/news/sample-d-forecast"}'
            sleep 3
            say "$(cat "$(dirname "$0")/insights.json")"
            continue
            ;;
        *limit*)
            say '{"type":"result","is_error":true,"result":"You have hit your weekly limit. It resets on Dec 28 at 1pm."}'
            continue
            ;;
        *own*)
            looks mcp__stocks__skill '{"name":"what-do-i-own"}'
            looks mcp__stocks__portfolio '{}'
            looks WebSearch '{"query":"Sample A Fund top ten holdings December 2026"}'
            looks WebFetch '{"url":"https://www.example.com/funds/sample-a/holdings"}'
            looks mcp__stocks__compare '{"symbols":["SAMPLEA","SAMPLEB","portfolio"],"range":"1y"}'
            sleep 60
            ;;
        esac
        if [ -f "$(dirname "$0")/answer.jsonl" ]; then
            sleep 2
            cat "$(dirname "$0")/answer.jsonl"
            continue
        fi
        looks mcp__stocks__skill '{"name":"what-moved"}'
        looks mcp__stocks__portfolio '{}'
        looks mcp__stocks__quote '{"symbols":["^GSPC","^IXIC"]}'
        looks WebSearch '{"query":"stock market 2 January 2026"}'
        looks WebFetch '{"url":"https://www.example.com/markets/close"}'
        words 'On Friday 2 January your portfolio rose **0.51%**, about as much as the market did (S&P 500 +0.48%).\n\n'
        words '**What moved it most**\n\n| Holding | Weight | Today | Points added |\n|---|---:|---:|---:|\n| SAMPLEA | 69.5% | +0.49% | +0.34 |\n| SAMPLED | 20.6% | +0.98% | +0.20 |\n| SAMPLEB | 8.1% | -0.50% | -0.04 |\n\n'
        words 'SAMPLED rose twice as much as the market. Its maker [raised its forecast](https://www.example.com/news) that morning, and two rivals rose with it.\n\n'
        words '- I found no news that explains the fall of SAMPLEB. It has now closed lower three days in a row.\n- One fund is priced a day late and is not in today'"'"'s figure.'
        say '{"type":"result","is_error":false,"result":"."}'
    done
    ;;
"-p /usage")
    case "$who" in
    "$one") printf '%s\n' '{"result":"Current session: 23% used · resets 11:59pm (America/New_York)\nCurrent week (all models): 52% used · day 6 of 7 · resets Dec 28 at 1pm (America/New_York)\nCurrent week (Fable): 100% used · resets Dec 28 at 1pm (America/New_York)"}' ;;
    "$two") printf '%s\n' '{"result":"Current week (all models): 86% used · resets Dec 30 at 9am (America/New_York)"}' ;;
    *) echo '{"result":""}' ;;
    esac
    ;;
esac
