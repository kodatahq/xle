#!/usr/bin/env bash
# Hill-climb round 2: dev splits only, arm B only (arm A is unchanged since round 1; its r1-rep1/r1-rep2
# results are the baseline), 2 repeats, 3 jobs at a time. Claude subscription only (run.py refuses API
# credentials). Stops at the first usage limit (exit 3); rerun to resume (finished runs are kept).
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
for rep in 1 2; do
  for b in "own" "ssbv --split dev --limit 30" "tickmark --split dev"; do
    echo "=== rep $rep: $b ($(date +%H:%M))"
    $PY run.py --bench $b --arms B --run-id r2-rep$rep --jobs 3
    rc=$?
    if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit (rep $rep, $b)"; exit 3; fi
    if [ $rc -ne 0 ]; then echo "=== run.py exited $rc (rep $rep, $b)"; exit $rc; fi
  done
done
echo "=== ALL DONE ($(date +%H:%M))"
