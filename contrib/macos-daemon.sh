#!/bin/sh
# macOS: run `clauth daemon` at every login, so the selected profile stays the
# one every Claude Code session uses. Claude Code reads its login from the
# Keychain, and a running session can write an older account back into it; only
# the daemon puts the active one back (about 30 s). The TUI alone does not.
#
# Install or restart (also after replacing the binary):  sh contrib/macos-daemon.sh
# Remove:                                                sh contrib/macos-daemon.sh --remove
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
