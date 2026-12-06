#!/usr/bin/env bash
# Install (or reinstall) the demo as a per-user launchd agent: it starts at login,
# restarts if it crashes, and listens on 127.0.0.1:${PORT:-8787} only.
# Then exposes it to your tailnet (never the public internet) with `tailscale serve`.
#
# Usage: demo/install-launchd.sh            install + start + tailscale serve
#        demo/install-launchd.sh --uninstall stop + remove agent + tailscale serve config
set -euo pipefail
DIR="$(cd "$(dirname "$0")" && pwd)"
LABEL=dev.xle.demo
PLIST="$HOME/Library/LaunchAgents/$LABEL.plist"
PORT="${PORT:-8787}"
LOG="$HOME/Library/Logs/xle-demo.log"

if [ "${1:-}" = "--uninstall" ]; then
  launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
  rm -f "$PLIST"
  command -v tailscale >/dev/null && tailscale serve --https=443 off 2>/dev/null || true
  echo "uninstalled"
  exit 0
fi

NODE="$(command -v node)"
NODE="$(cd "$(dirname "$NODE")" && pwd -P)/$(basename "$NODE")"
case "$NODE" in */shims/*) NODE="$(mise which node 2>/dev/null || echo "$NODE")" ;; esac
PY="$(command -v python3)"

[ -d "$DIR/node_modules" ] || (cd "$DIR" && npm install --silent)

mkdir -p "$HOME/Library/LaunchAgents" "$(dirname "$LOG")"
cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$LABEL</string>
  <key>ProgramArguments</key><array><string>$NODE</string><string>$DIR/server.mjs</string></array>
  <key>WorkingDirectory</key><string>$DIR</string>
  <key>EnvironmentVariables</key><dict>
    <key>PORT</key><string>$PORT</string>
    <key>HOST</key><string>127.0.0.1</string>
    <key>PYTHON</key><string>$PY</string>
    <key>PATH</key><string>$(dirname "$NODE"):/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>$LOG</string>
  <key>StandardErrorPath</key><string>$LOG</string>
</dict>
</plist>
EOF
launchctl bootout "gui/$(id -u)/$LABEL" 2>/dev/null || true
launchctl bootstrap "gui/$(id -u)" "$PLIST"
echo "started: http://127.0.0.1:$PORT  (log: $LOG)"

if command -v tailscale >/dev/null && tailscale status >/dev/null 2>&1; then
  # Tailnet only. Do NOT use `tailscale funnel` (that would make it public).
  tailscale serve --bg --https=443 "http://127.0.0.1:$PORT" >/dev/null
  echo "tailnet: https://$(tailscale status --json | python3 -c 'import json,sys;print(json.load(sys.stdin)["Self"]["DNSName"].rstrip("."))')/"
else
  echo "Tailscale not available. Bound to localhost only."
fi
