#!/usr/bin/env bash
# Round 3 model ladder: same model, arm A (usual tools) vs arm B (xle + skill), dev only. Claude
# subscription only (run.py refuses API credentials); 3 jobs; stops at the first usage limit (exit 3).
# Arm B is pinned to a frozen xle + skill (.cache/frozen/r3a, commit e2d89e9) so development in the repo
# does not change it mid-batch. Rerun to resume: finished runs are kept.
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
export XLE_SKILL="$PWD/.cache/frozen/r3a/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/r3a/bin" XLE_BUILD_LABEL="e2d89e9"
OPUS_SSB2="Debugging/07_02,Debugging/08_05,Financial_Model/02_04,Financial_Model/18_03,Template/06_19,Template/07_02,Template/16_09,Template/01_07"
step() {  # model run-id bench-args...
  local model=$1 rid=$2; shift 2
  echo "=== $model $rid: $* ($(date +%H:%M))"
  $PY run.py --model "$model" --run-id "$rid" --jobs 3 "$@"
  local rc=$?
  if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit ($model $rid $*)"; exit 3; fi
  if [ $rc -ne 0 ]; then echo "=== run.py exited $rc ($model $rid $*)"; fi
}
for rep in 1 2; do
  step sonnet r3-sonnet-rep$rep --bench ssb2 --split dev --arms A,B
  step sonnet r3-sonnet-rep$rep --bench ssbvf --split dev --arms A,B
  step haiku  r3-haiku-rep$rep  --bench ssbvf --split dev --arms A,B
  step haiku  r3-haiku-rep$rep  --bench ssbv --split dev --limit 30 --arms A,B
  step haiku  r3-haiku-rep$rep  --bench tickmark --split dev --arms A,B
  step haiku  r3-haiku-rep$rep  --bench ssb2 --split dev --arms A,B
  step sonnet r3-sonnet-rep$rep --bench tickmark --split dev --arms B
  if [ $rep -eq 1 ]; then
    step opus r3-opus-rep1 --bench ssbvf --split dev --limit 10 --arms A,B
    step opus r3-opus-rep1 --bench ssb2 --split dev --only "$OPUS_SSB2" --arms A,B
    step opus r3-opus-rep1 --bench tickmark --split dev --limit 8 --arms A,B
  fi
done
echo "=== ALL DONE ($(date +%H:%M))"
