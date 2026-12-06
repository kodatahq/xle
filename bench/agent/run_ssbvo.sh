#!/usr/bin/env bash
# SpreadsheetBench V1 Verified, official style (docs/ssb-v1-official.md): all 400 tasks, arm B only,
# upstream prompt + upstream checker (bench `ssbvo`). Claude subscription only (run.py refuses API
# credentials). xle and the skill are frozen copies so repo edits do not change arm B mid-run.
#   ./run_ssbvo.sh <run-id> <model> [frozen-dir] [extra run.py args...]
# Exit 3 = usage limit hit: rerun the same command later to resume (finished tasks are kept).
set -u
cd "$(dirname "$0")"
RUN=$1; MODEL=$2; FROZEN=${3:-.cache/frozen/base}; shift 3 2>/dev/null || shift $#
export XLE_BIN_DIR=$PWD/$FROZEN XLE_SKILL=$PWD/$FROZEN/SKILL.md XLE_BUILD_LABEL=$(cat $FROZEN/LABEL 2>/dev/null || basename $FROZEN)
exec .cache/harness/bin/python run.py --bench ssbvo --split all --i-am-reporting --arms B --model "$MODEL" \
  --jobs 2 --run-id "$RUN" "$@"
