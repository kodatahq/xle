#!/usr/bin/env bash
# Round 4: arm B (xle + skill, frozen build r4c = a2673ab) on the dev splits, Sonnet, 2 repeats, 2 jobs.
# Arm A is unchanged since round 1: its round-3 runs (r3-sonnet-rep1/2 for ssb2 and ssbvf, r1 for
# tickmark and ssbv) are the baseline for the gap. Subscription only; stops at the first usage limit
# (run.py exits 3); finished runs are kept and the script can be re-run to resume.
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
export XLE_SKILL="$PWD/.cache/frozen/r4c/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/r4c/bin" XLE_BUILD_LABEL="a2673ab"
step() {
  local rid=$1; shift
  echo "=== $rid: $* ($(date +%H:%M))"
  $PY run.py --model sonnet --run-id "$rid" --jobs 2 --arms B "$@"
  local rc=$?
  if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit ($rid $*) at $(date +%H:%M)"; exit 3; fi
  [ $rc -ne 0 ] && echo "=== run.py exited $rc"
}
for rep in 1 2; do
  step r4-sonnet-rep$rep --bench tickmark --split dev
  step r4-sonnet-rep$rep --bench ssb2 --split dev
  step r4-sonnet-rep$rep --bench ssbv --split dev --limit 30
done
echo "=== ALL DONE ($(date +%H:%M))"
