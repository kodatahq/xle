#!/usr/bin/env bash
# Hill-climb round 3: dev splits only, 2 repeats, 3 jobs at a time, Claude subscription only (run.py
# refuses API credentials). SpreadsheetBench 2 is new, so both arms run on it; on the older benches
# only arm B runs (arm A is unchanged; its r1 runs are the baseline). Stops at the first usage limit
# (exit 3); rerun to resume (finished runs are kept).
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
for rep in 1 2; do
  for b in "ssb2 --split dev --arms A,B" "tickmark --split dev --arms B" "own --arms B" "ssbv --split dev --limit 30 --arms B"; do
    echo "=== rep $rep: $b ($(date +%H:%M))"
    $PY run.py --bench $b --run-id r3-rep$rep --jobs 3
    rc=$?
    if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit (rep $rep, $b)"; exit 3; fi
    if [ $rc -ne 0 ]; then echo "=== run.py exited $rc (rep $rep, $b)"; exit $rc; fi
  done
done
echo "=== ALL DONE ($(date +%H:%M))"
