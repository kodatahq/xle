#!/usr/bin/env bash
# Held-out public scores: SpreadsheetBench Verified held-out (300) and Tickmark held-out (12), arms A and B,
# 3 repeats, 3 jobs at a time. Claude subscription only (run.py refuses API credentials). xle is frozen:
# .cache/arm-b-bin/xle is a copy built at main 60af109 (sha256 recorded in docs/benchmark-results.md); do not
# rebuild between repeats. Stops at the first usage limit (exit 3); rerun to resume (finished runs are kept).
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
for rep in 1 2 3; do
  for b in "tickmark" "ssbv"; do
    echo "=== rep $rep: $b ($(date +%H:%M))"
    $PY run.py --bench $b --split heldout --i-am-reporting --arms A,B --run-id ho-rep$rep --jobs 3
    rc=$?
    if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit (rep $rep, $b) $(date)"; exit 3; fi
    if [ $rc -ne 0 ]; then echo "=== run.py exited $rc (rep $rep, $b)"; exit $rc; fi
  done
done
echo "=== ALL DONE ($(date +%H:%M))"
