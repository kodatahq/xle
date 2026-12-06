"""Grade one workbook with Tickmark's own evaluator (runs inside Tickmark's uv env).

Usage: uv run --project .cache/tickmark python grade_tickmark.py CASE_DIR WORKBOOK
Prints the report as JSON.
"""
import json
import sys
from contextlib import ExitStack

from tickmark.cases import load_case
from tickmark.evaluator import evaluate_workbook
from tickmark.recalculation import open_engine

case = load_case(sys.argv[1])
with ExitStack() as stack:
    engine = open_engine("libreoffice", stack)
    report = evaluate_workbook(case, sys.argv[2], engine)
d = report.to_dict()
print(json.dumps({"passed": report.passed, "scores": report.scores, "remarks": report.remarks[:5],
                  "correct": d.get("correct"), "auditable": d.get("auditable")}, default=str))
