#!/usr/bin/env bash
# Control for the two own tasks that dropped in run_complete.sh (E2-xlsm-inputs, K1-whatif): the same tasks
# with main's build and skill (b4a0dda, xle code = 991886f) x2, and the completeness build x2 more.
# Subscription only; 2 jobs; stops at the first usage limit.
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
ONLY=E2-xlsm-inputs,K1-whatif
for rep in 1 2; do
  XLE_SKILL="$PWD/.cache/frozen/main-991886f/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/main-991886f/bin" XLE_BUILD_LABEL="b4a0dda" \
    $PY run.py --model sonnet --run-id ctrl-main-rep$rep --jobs 2 --arms B --bench own --only $ONLY || [ $? -ne 3 ] || exit 3
  XLE_SKILL="$PWD/.cache/frozen/complete/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/complete/bin" XLE_BUILD_LABEL="cc47782" \
    $PY run.py --model sonnet --run-id complete-rep$((rep + 2)) --jobs 2 --arms B --bench own --only $ONLY || [ $? -ne 3 ] || exit 3
done
echo "=== ALL DONE"
