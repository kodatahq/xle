#!/usr/bin/env bash
# Completeness round (create, CSV/.xls import, delete-sheet, merge, layout, rules, charts): regression
# check of arm B (xle + skill, frozen build `complete` = cc47782) on own tasks and SSB Verified dev, Sonnet,
# 2 repeats, 2 jobs. Baselines: own = r2-rep1/2 (arm B), ssbv = r4-sonnet-rep1/2 (arm B).
# Subscription only (run.py refuses API credentials); stops at the first usage limit (run.py exits 3);
# finished runs are kept and the script can be re-run to resume.
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
export XLE_SKILL="$PWD/.cache/frozen/complete/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/complete/bin" XLE_BUILD_LABEL="cc47782"
step() {
  local rid=$1; shift
  echo "=== $rid: $* ($(date +%H:%M))"
  $PY run.py --model sonnet --run-id "$rid" --jobs 2 --arms B "$@"
  local rc=$?
  if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit ($rid $*) at $(date +%H:%M)"; exit 3; fi
  [ $rc -ne 0 ] && echo "=== run.py exited $rc"
}
for rep in 1 2; do
  step complete-rep$rep --bench own
  step complete-rep$rep --bench ssbv --split dev --limit 30
done
echo "=== ALL DONE ($(date +%H:%M))"
