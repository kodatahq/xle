#!/usr/bin/env bash
# Hard inputs (large / feature-rich files), Haiku and Sonnet, both arms, 2 repeats. Arm B pinned to
# .cache/frozen/r3b (commit 27970ab: audit + find). Subscription only; 3 jobs; stops on a usage limit.
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
export XLE_SKILL="$PWD/.cache/frozen/r3b/SKILL.md" XLE_BIN_DIR="$PWD/.cache/frozen/r3b/bin" XLE_BUILD_LABEL="27970ab"
for rep in 1 2; do
  for model in haiku sonnet; do
    echo "=== $model r3-$model-rep$rep: hard ($(date +%H:%M))"
    $PY run.py --bench hard --arms A,B --model $model --run-id r3-$model-rep$rep --jobs 3
    [ $? -eq 3 ] && { echo "=== STOPPED"; exit 3; }
  done
done
echo "=== HARD DONE ($(date +%H:%M))"
