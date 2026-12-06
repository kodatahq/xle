"""Freeze the dev / held-out split. Run once; the output (splits.json) is committed.

Rule: we look at, debug and tune on `dev` only. `heldout` is run only for a
reported score, never inspected task by task. Deterministic (sha256 of a salt + id),
so anyone can re-derive it.

SpreadsheetBench Verified: 100 dev / 300 held-out.
Tickmark: held-out = its 12-case public leaderboard set ("hard"), so a final
held-out number is comparable to the public board; dev = the other 23 cases.
"""
import hashlib
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
SALT = "xlsx-engine-agent-eval-v1"
TICKMARK_HARD = ["02_03", "02_06", "06_03", "06_13", "09_03", "09_04", "10_02", "11_01", "13_06", "14_06", "14_08", "16_01"]


def rank(i):
    return hashlib.sha256(f"{SALT}:{i}".encode()).hexdigest()


def main():
    ssb = json.load(open(os.path.join(HERE, ".cache/ssbv/dataset.json")))
    ids = sorted((str(t["id"]) for t in ssb), key=rank)
    tm_all = sorted(d for d in os.listdir(os.path.join(HERE, ".cache/tickmark/data/cases")) if d[:2].isdigit())
    out = {
        "salt": SALT,
        "ssbv": {"dev": ids[:100], "heldout": sorted(ids[100:])},
        "tickmark": {"dev": [c for c in tm_all if c not in TICKMARK_HARD], "heldout": TICKMARK_HARD},
    }
    json.dump(out, open(os.path.join(HERE, "splits.json"), "w"), indent=1)
    print({k: {s: len(v) for s, v in out[k].items()} for k in ("ssbv", "tickmark")})


if __name__ == "__main__":
    main()
