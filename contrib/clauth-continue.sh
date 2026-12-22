#!/bin/sh
# Claude Code StopFailure hook: carry a bare `claude` session on after a usage
# limit once the account changes, so nobody has to press Esc or type "continue".
#
# Why a hook: a session waiting out a limit sends nothing until the reset, so it
# never sees a new login. This hook (asyncRewake) watches clauth instead, then
# exits 2, which wakes the session; its next request goes out on the new login.
# If the selected account still has room it retries after 35 s. Otherwise it
# wakes on a profile switch, on a clauth write to the Keychain (the daemon
# putting the active login back), or after a full 5h window.
#
# Install: sh contrib/macos-daemon.sh does it, or copy this to
# ~/.claude/hooks/ and add to ~/.claude/settings.json:
#   "env": {"CLAUDE_CODE_RETRY_WATCHDOG_MAX_USAGE_LIMIT_WAIT_MS": "1000"}
#   "hooks": {"StopFailure": [{"matcher": "rate_limit", "hooks": [{"type": "command",
#     "command": "sh \"$HOME/.claude/hooks/clauth-continue.sh\"",
#     "asyncRewake": true, "timeout": 19000}]}]}
# The env cap matters under CLAUDE_CODE_RETRY_WATCHDOG=1: without it the turn
# sleeps inside Claude Code until the reset and no StopFailure ever fires.
#
# ponytail: polls two files every 15 s; a switch landing between the 429 and the
# first read is missed (the 5h wake still covers it).

# `clauth start` sessions run on their own CLAUDE_CONFIG_DIR and a global switch
# does not move them, so waking one would only hit the same limit again.
[ -n "$CLAUDE_CONFIG_DIR" ] && exit 0
input=$(cat)
transcript=$(printf '%s' "$input" | sed -n 's/.*"transcript_path" *: *"\([^"]*\)".*/\1/p')
session=$(printf '%s' "$input" | sed -n 's/.*"session_id" *: *"\([A-Za-z0-9-]*\)".*/\1/p')

# Replies from a real model (a limit notice is logged as "<synthetic>").
replies() { [ -f "$transcript" ] && grep -c '"model":"claude-' "$transcript"; }
state() {
    sed -n 's/^active_profile = "\(.*\)"$/\1/p' "$HOME/.clauth/profiles.toml" 2>/dev/null
    cat "$HOME/.clauth/keychain-item-stamp" 2>/dev/null
}
from=$(state)
seen=$(replies)

# Limited although the selected account has room: the session is holding another
# login. Claude Code re-reads it only when the credentials file's time moves,
# which a Keychain restore does not do. So move it and retry, once per 30 min.
active=$(sed -n 's/^active_profile = "\(.*\)"$/\1/p' "$HOME/.clauth/profiles.toml" 2>/dev/null)
cache="$HOME/.clauth/profiles/$active/usage_cache.json"
used() { sed -n "s/.*\"$1\":{\"utilization\":\([0-9]*\).*/\1/p" "$cache" 2>/dev/null; }
five=$(used five_hour)
week=$(used seven_day)
tried="$HOME/.clauth/continue-$session"
if [ -n "$five" ] && [ "$five" -lt 90 ] && [ "${week:-0}" -lt 100 ] &&
    [ -z "$(find "$tried" -mmin -30 2>/dev/null)" ]; then
    sleep "${CLAUTH_CONTINUE_SETTLE:-35}" # let the daemon restore the Keychain first
    [ "$(replies)" = "$seen" ] || exit 0
    : >"$tried"
    touch "$HOME/.claude/.credentials.json"
    echo "A usage limit stopped this turn on a stale login. Continue the task from where it stopped." >&2
    exit 2
fi
i=0
while [ "$i" -lt 1220 ]; do # 5h05m
    sleep "${CLAUTH_CONTINUE_POLL:-15}"
    # Somebody already carried the session on: stay quiet.
    [ "$(replies)" = "$seen" ] || exit 0
    if [ "$(state)" != "$from" ]; then
        echo "A usage limit stopped this turn and the account has changed since. Continue the task from where it stopped." >&2
        exit 2
    fi
    i=$((i + 1))
done
echo "A usage limit stopped this turn and its window has passed. Continue the task from where it stopped." >&2
exit 2
