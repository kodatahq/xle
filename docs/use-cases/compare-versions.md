# Compare two versions

**The job:** you have two versions of a workbook (yours and the one a colleague sent
back, last month's and this month's, before and after an agent edited it) and you need
to know exactly what changed: which cells, from what to what, and whether anything else
in the file (formatting, charts, names) moved.

**Sample:** `price-list-v1.xlsx` and `price-list-v2.xlsx`
([get the samples](README.md#get-the-sample-files)).

## Ask your agent

> Compare ~/xle-samples/price-list-v1.xlsx with ~/xle-samples/price-list-v2.xlsx. Which
> prices changed, what was added, and did any formula change?

The agent calls `xlsx_diff` with `path` (before) and `against` (after).

## With the command line

```sh
xle diff price-list-v1.xlsx price-list-v2.xlsx
```
<!-- expect: Prices!D3: 79 → 84 -->
<!-- expect: Prices!H1: 0.1 → 0.12 -->
<!-- expect: Prices!E2: =(D2-C2)/D2 (cached 0.5172413793103449) → =IF(D2=0,0,(D2-C2)/D2) (cached 0.5172413793103449) -->
<!-- expect: Prices!A7: (empty) → "A-150" -->

```text
13 cell(s) changed in Prices. 8 of 9 parts byte-identical (same compressed bytes). In
edited sheets, everything except the listed cells is byte-identical apart from Prices:
used range (<dimension>) A1:H6 → A1:H7; new <row> elements added to hold new cells.
Nothing else changed.
  Prices!H1: 0.1 → 0.12
  Prices!E2: =(D2-C2)/D2 (cached 0.5172…) → =IF(D2=0,0,(D2-C2)/D2) (cached 0.5172…)
  Prices!D3: 79 → 84
  Prices!E3: =(D3-C3)/D3 (cached 0.5189…) → =IF(D3=0,0,(D3-C3)/D3) (cached 0.5476…)
  …
  Prices!D5: 15 → 16
  …
  Prices!A7: (empty) → "A-150"
  Prices!B7: (empty) → "Under-desk drawer"
  …
```

How to read it:

- `79 → 84`: a value changed.
- `=(D2-C2)/D2 → =IF(D2=0,0,(D2-C2)/D2)`: the formula itself changed. `cached` is the
  result saved in the file; when only the cached number differs, an input changed, not
  the formula.
- `(empty) → "A-150"`: a new cell; `(style null → 3)` means the cell's format changed.
- The first lines are about the rest of the file: "8 of 9 parts byte-identical" means
  only one internal part (this sheet) differs at all.

## Only the changes, as data

`--json` gives the same report for a script, a spreadsheet of changes, or an agent:

```sh
xle diff price-list-v1.xlsx price-list-v2.xlsx --json > changes.json
node -e 'const d=require("./changes.json"); console.log(d.cells_changed, "cells changed; lossless:", d.lossless)'
```
<!-- expect: 13 cells changed; lossless: true -->

## When it says ATTENTION

Things added on top of the old file (a sheet, a defined name, a chart, notes, validation or
conditional-format rules, frozen panes, column widths, a table that grew) are listed in plain
words. When something that was already there changed (a chart was restyled, a name now
points elsewhere, a rule was removed, the styles were rewritten by another tool), the report
says `ATTENTION` and names each part that changed. That is normal when comparing two files people edited in Excel; it is a red
flag right after an automated edit that should have changed only a few cells.

Comparing a file with itself after saving it from another program is a good way to see
what that program changes. For example, open a workbook in Excel, save it without
changes, and diff it with the original.

## Tips

- Large differences are capped at 200 listed cells by default; `--max-cells 1000` lists
  more.
- `xle diff` compares two `.xlsx`/`.xlsm` files. For `.xls`, convert both first with
  `xle import`.
