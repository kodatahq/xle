#!/usr/bin/env bash
# Resume the round-3 repeat-2 runs cut by the weekly limit: same frozen arm B (r3a, e2d89e9), 2 jobs.
# Subscription only; stops at the first usage limit (exit 3); finished runs are kept.
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
export XLE_SKILL="$PWD/.cache/frozen/r3a/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/r3a/bin" XLE_BUILD_LABEL="e2d89e9"
step() {
  local model=$1 rid=$2; shift 2
  echo "=== $model $rid: $* ($(date +%H:%M))"
  $PY run.py --model "$model" --run-id "$rid" --jobs 2 "$@"
  local rc=$?
  if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit ($model $rid $*) at $(date +%H:%M)"; exit 3; fi
  [ $rc -ne 0 ] && echo "=== run.py exited $rc"
}
step sonnet r3-sonnet-rep2 --bench ssbvf --split dev --arms A,B
step haiku  r3-haiku-rep2  --bench ssbvf --split dev --arms A,B
step sonnet r3-sonnet-rep2 --bench ssb2 --split dev --arms A,B
step haiku  r3-haiku-rep2  --bench ssbv --split dev --limit 30 --arms A,B
echo "=== ALL DONE ($(date +%H:%M))"
