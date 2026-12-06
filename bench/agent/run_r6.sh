#!/usr/bin/env bash
# Round 6 measurement of main (docs/benchmark-results.md): arms A and B, Sonnet, 1 repeat, 2 jobs, Claude
# subscription only (run.py refuses API credentials). Arm B is frozen: .cache/frozen/r6 is xle and its skill
# built at main 337e006 (round-6 fixes #44-#47 merged); sha256 in the results doc.
#
#   ./run_r6.sh north      SSB Verified held-out 300 and our 16 integrity tasks (r6-rep1), as regression checks
#
# Tickmark and SpreadsheetBench 2 are not run this round (owner's scope cut, 2026-12-04).
# Stops at the first usage limit (exit 3); rerun the same command to resume (finished runs are kept).
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
export XLE_SKILL="$PWD/.cache/frozen/r6/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/r6/bin" XLE_BUILD_LABEL="337e006"
step() {
  local rid=$1; shift
  echo "=== $rid: $* ($(date '+%a %H:%M'))"
  $PY run.py --model sonnet --run-id "$rid" --jobs 2 --arms A,B "$@"
  local rc=$?
  if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit ($rid $*) at $(date '+%a %H:%M')"; exit 3; fi
  if [ $rc -ne 0 ]; then echo "=== run.py exited $rc ($rid $*)"; exit $rc; fi
}
case "${1:-}" in
  north)
    step r6-rep1 --bench ssbv --split heldout --i-am-reporting
    step r6-rep1 --bench own ;;
  *) echo "usage: $0 north"; exit 2 ;;
esac
echo "=== DONE $1 ($(date '+%a %H:%M'))"
