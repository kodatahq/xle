"""Checker self-test for SpreadsheetBench 2 (no agent): the golden file scored as the output must pass,
and the untouched input must fail. Run on the dev split by default.

  .cache/harness/bin/python ssb2_selftest.py [--split dev|heldout|all] [--jobs 4]
"""
import argparse
import json
import os
import tempfile
from concurrent.futures import ThreadPoolExecutor

import lib
import ssb2

ap = argparse.ArgumentParser()
ap.add_argument("--split", default="dev")
ap.add_argument("--jobs", type=int, default=4)
args = ap.parse_args()
split = json.load(open(os.path.join(lib.HERE, "splits.json")))["ssb2"]
keys = split["dev"] + split["heldout"] if args.split == "all" else split[args.split]
tasks = ssb2.load_tasks()


def one(k):
    t = tasks[k]
    g = ssb2.check(t, ssb2.recalced(ssb2.golden_path(t)))
    i = ssb2.check(t, ssb2.recalced(ssb2.input_path(t)))
    return k, g, i


bad = 0
with ThreadPoolExecutor(args.jobs) as ex:
    for k, g, i in ex.map(one, keys):
        ok = g["pass"] and not i["pass"]
        bad += not ok
        print(f"{'ok ' if ok else 'BAD'} {k:24} golden pass={g['pass']!s:5} input pass={i['pass']!s:5} "
              f"mod cells={g['modification'][1]:5} input mod acc={i['modification_accuracy']:.2f} "
              f"{'' if g['pass'] else g['errors'][:2]}", flush=True)
print(f"{len(keys) - bad}/{len(keys)} behave")
