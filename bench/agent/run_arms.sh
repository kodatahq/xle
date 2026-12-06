#!/usr/bin/env bash
# Arms C/D/E (other open-source Excel tools): dev sets x2 repeats, then held-out x1.
# Waits until no other `claude -p` has run for 30 min, then runs. Stops on a usage limit
# (exit 3); rerun to resume (finished runs are kept).
set -u
cd "$(dirname "$0")"
PY=.cache/harness/bin/python
ARMS=${ARMS:-C,D,E}
[ -n "${SKIP_WAIT:-}" ] || ./wait_quiet.sh 30
step() {
  echo "=== $1: $2 ($(date +%H:%M))"
  $PY run.py --bench $2 --arms $ARMS --run-id $1 --jobs ${JOBS:-2}
  rc=$?
  if [ $rc -eq 3 ]; then echo "=== STOPPED: usage limit ($1, $2)"; exit 3; fi
  if [ $rc -ne 0 ]; then echo "=== run.py exited $rc ($1, $2)"; exit $rc; fi
}
if [ -n "${SMOKE:-}" ]; then step arms-smoke "own --only $SMOKE"; exit 0; fi
for rep in 1 2; do
  for b in "own" "ssbv --split dev --limit 30" "tickmark --split dev"; do step arms-rep$rep "$b"; done
done
for b in "ssbv --split heldout --i-am-reporting" "tickmark --split heldout --i-am-reporting"; do step arms-ho "$b"; done
echo "=== ALL DONE ($(date +%H:%M))"
