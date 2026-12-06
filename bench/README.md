# Benchmark

See **[RESULTS.md](RESULTS.md)** for the results.

```sh
../corpus/fetch.sh                      # download the 30 corpus files (~95 MB)
npm install                             # Node >= 24 (modern-xlsx needs it)
pip install openpyxl==3.1.5             # Python engine
node run.mjs                            # edit + analyze + LibreOffice check -> out/results.json
node perf.mjs --runs 3                  # repeated timings on large files -> out/perf.json
node report.mjs                         # -> RESULTS.md
```

| File | Role |
|---|---|
| `edit.mjs`, `edit_openpyxl.py` | One adapter per engine: open, set A1 of the first visible worksheet, save |
| `analyze.py` | Engine-neutral comparison of original vs output (Python stdlib only) |
| `lo_check.py` | LibreOffice headless check that the file opens and shows the edit |
| `reanalyze.mjs` | Re-run `analyze.py` on existing outputs after an analyzer change |
| `results.json`, `perf.json` | Snapshot of the run behind RESULTS.md |

The analyzer normalizes harmless differences so that engines are not penalized for them: renumbered styles, `true`/`1`, explicit default attributes, `11` vs `11.0`, `#RRGGBB` vs `FFRRGGBB`, `\ ` escapes in number formats, CR LF line endings in text, and dropped `calcChain.xml`.
