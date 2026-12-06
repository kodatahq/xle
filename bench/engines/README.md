# Choosing the formula evaluator

`xle calc` needed an embeddable evaluator. Two permissive Rust candidates were measured the same
way, with no agent runs:

1. **GRID spreadsheet-benchmark** ([GRID-is/spreadsheet-benchmark](https://github.com/GRID-is/spreadsheet-benchmark),
   Apache-2.0; ~102.7k Excel-checked cases from 8 suites). `engprobe.rs` loads each fixture with the
   engine's own xlsx reader, evaluates, and writes the requested cells; `xle-replay.ts.txt` is the
   harness runner (a copy of GRID's `replay/ironcalc-xlsx.ts` pointed at the probe; set
   `ENGPROBE_PATH`). Run with Node >= 24.17, `LC_ALL=en_US.UTF-8 TZ=UTC`, then `npm run score`.
   Our IronCalc run reproduces GRID's published IronCalc 0.9.1 report exactly (97,804 / 102,719),
   which validates the probe. Results: [grid-scores.md](grid-scores.md).
2. **Our corpus**: for every formula cell in the 30 corpus files, does the engine reproduce the value
   Excel saved? (`engprobe corpus <engine> FILE`.)

| | IronCalc 0.9.1 | Formualizer 0.16.0 |
|---|---:|---:|
| GRID, pooled | **95.22%** | 77.09% |
| GRID, mean of suites | **84.32%** | 81.99% |
| Corpus formula cells matching Excel's saved value | **5,271 / 5,646 (93.4%)** | 7,880 / 12,926 (61.0%) |
| Corpus files it cannot evaluate | 3 (1 crash, 1 load error, 1 hang) | 0 |

Formualizer wins 3 of the 8 GRID suites (HyperFormula, Gnumeric, fast-formula-parser) but its xlsx
loader does not resolve table (structured) references, which real workbooks use a lot. IronCalc's
weak spots (named formulas, some date inputs, three files) are contained by `xle calc`'s trust gate:
a value is reported only if the engine reproduced Excel on the original file, the crash is caught,
the hang times out. Decision: IronCalc. Revisit when Formualizer resolves tables.
