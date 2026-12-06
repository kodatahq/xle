"""Score an output file with a benchmark's own checker, without running an agent.

Zero-cost check used while building xle features: produce the output with a scripted
`xle` command, then score it exactly as an agent's output would be.

    .cache/harness/bin/python score_file.py --bench own --task E4-rename-header OUT.xlsx [--answer "text"]
"""
import argparse
import json
import os
import shutil
import sys
import tempfile

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import run  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", required=True, choices=list(run.BENCHES))
    ap.add_argument("--task", required=True)
    ap.add_argument("--answer", default="", help="the agent's final message, for tasks that check it")
    ap.add_argument("output", nargs="?")
    a = ap.parse_args()
    bench = run.BENCHES[a.bench]()
    ws = tempfile.mkdtemp(prefix="xle-score-")
    try:
        bench.prepare(a.task, ws)
        out = None
        if a.output:
            out = os.path.join(ws, "output" + os.path.splitext(a.output)[1])
            shutil.copy(a.output, out)
        print(json.dumps(bench.score(a.task, ws, out, {"result": a.answer}), indent=1, default=str))
    finally:
        shutil.rmtree(ws, ignore_errors=True)


if __name__ == "__main__":
    main()
