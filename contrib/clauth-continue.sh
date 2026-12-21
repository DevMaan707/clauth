#!/bin/sh
# Claude Code StopFailure hook: carry a bare `claude` session on after a usage
# limit once clauth's auto-switch has moved the global account, so nobody has
# to type "continue".
#
# Why a hook: Claude Code's own auto-continue (autoContinueAtUsageLimit) waits
# for the limit to RESET (hours); a clauth switch does not end that wait early.
# This hook (asyncRewake) waits for the switch instead, then exits 2, which
# wakes the session; its next request goes out on the new account.
# No switch within 10 min: exit 0, and Claude Code's reset wait stays in charge.
#
# Install: copy to ~/.claude/hooks/clauth-continue.sh and add to
# ~/.claude/settings.json under "hooks":
#   "StopFailure": [{"matcher": "rate_limit", "hooks": [{"type": "command",
#     "command": "sh \"$HOME/.claude/hooks/clauth-continue.sh\"",
#     "asyncRewake": true, "timeout": 660}]}]
#
# Tested on Claude Code 2.1.353 against a fake API answering 429: no wake
# before the switch, wake within 15 s after it, the woken turn succeeds.
# ponytail: compares against the account active when the hook starts; a switch
# landing between the 429 and that read is missed (falls back to the reset wait).

# `clauth start` sessions run on their own CLAUDE_CONFIG_DIR and a global switch
# does not move them, so waking one would only hit the same limit again.
[ -n "$CLAUDE_CONFIG_DIR" ] && exit 0
cat >/dev/null

active() { sed -n 's/^active_profile = "\(.*\)"$/\1/p' "$HOME/.clauth/profiles.toml" 2>/dev/null; }
from=$(active)
i=0
while [ "$i" -lt 40 ]; do
  sleep 15
  to=$(active)
  if [ -n "$to" ] && [ "$to" != "$from" ]; then
    echo "A usage limit stopped this turn on '$from'; clauth has switched the account to '$to'. Continue the task from where it stopped." >&2
    exit 2
  fi
  i=$((i + 1))
done
exit 0
