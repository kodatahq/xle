#!/usr/bin/env bash
# Block until no `claude -p` process has run for $1 minutes (default 30), checking every minute.
# Shares the subscription fairly with other eval runs on this machine.
need=${1:-30}; quiet=0
while [ "$quiet" -lt "$need" ]; do
  if pgrep -f "claude -p" >/dev/null; then quiet=0; else quiet=$((quiet + 1)); fi
  [ "$quiet" -ge "$need" ] && break
  sleep 60
done
echo "quiet for $need min ($(date +%H:%M))"
