#!/bin/sh
# macOS: run `clauth daemon` at every login, so the selected profile stays the
# one every Claude Code session uses. Claude Code reads its login from the
# Keychain, and a running session can write an older account back into it; only
# the daemon puts the active one back (about 30 s). The TUI alone does not.
#
# It also installs the resume hook (clauth-continue.sh): a session stopped on a
# usage limit carries on by itself once the profile changes.
#
# Install or restart (also after replacing the binary):  sh contrib/macos-daemon.sh
# Remove the daemon:                                     sh contrib/macos-daemon.sh --remove
set -eu

label=dev.clauth.daemon
plist="$HOME/Library/LaunchAgents/$label.plist"
domain="gui/$(id -u)"

launchctl bootout "$domain/$label" 2>/dev/null || true
if [ "${1:-}" = "--remove" ]; then
    rm -f "$plist"
    echo "removed $label"
    exit 0
fi

bin=$(command -v clauth) || { echo "clauth is not on PATH" >&2; exit 1; }
mkdir -p "$HOME/Library/LaunchAgents" "$HOME/.clauth"
cat >"$plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key><array><string>$bin</string><string>daemon</string><string>--standby</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>$HOME/.clauth/daemon.launchd.log</string>
  <key>StandardErrorPath</key><string>$HOME/.clauth/daemon.launchd.log</string>
</dict></plist>
PLIST

# bootout returns before the old job is gone, so the first bootstrap can fail.
for try in 1 2 3 4 5; do
    launchctl bootstrap "$domain" "$plist" 2>/dev/null && break
    [ "$try" = 5 ] && { echo "launchctl could not load $plist" >&2; exit 1; }
    sleep 1
done
echo "installed $label ($bin daemon)"

mkdir -p "$HOME/.claude/hooks"
cp "$(dirname "$0")/clauth-continue.sh" "$HOME/.claude/hooks/"
python3 - "$HOME/.claude/settings.json" <<'PY'
import json, os, shutil, sys
path = os.path.realpath(sys.argv[1])
settings = {}
if os.path.exists(path):
    shutil.copy2(path, path + ".bak-clauth")
    with open(path) as f:
        settings = json.load(f)
# Under CLAUDE_CODE_RETRY_WATCHDOG=1 a limited turn otherwise sleeps to the reset.
settings.setdefault("env", {})["CLAUDE_CODE_RETRY_WATCHDOG_MAX_USAGE_LIMIT_WAIT_MS"] = "1000"
groups = settings.setdefault("hooks", {}).setdefault("StopFailure", [])
groups[:] = [g for g in groups if "clauth-continue.sh" not in json.dumps(g)]
groups.append({"matcher": "rate_limit", "hooks": [{
    "type": "command", "command": 'sh "$HOME/.claude/hooks/clauth-continue.sh"',
    "asyncRewake": True, "timeout": 19000}]})
with open(path, "w") as f:
    json.dump(settings, f, indent=2)
    f.write("\n")
PY
echo "installed the resume hook"
