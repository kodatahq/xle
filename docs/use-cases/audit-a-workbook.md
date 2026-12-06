# Audit a workbook for errors

**The job:** someone hands you a spreadsheet and you have to rely on its numbers. Before
you do, find the formulas that return errors and the patterns that are usually mistakes:
a total someone typed over, a sum that stops a row short, a number divided by zero.
Auditing never changes the file.

**Sample:** `budget-with-mistakes.xlsx` ([get the samples](README.md#get-the-sample-files)),
a department budget with three planted mistakes. See if you can spot them yourself in the
first read below.

## Ask your agent

> Audit ~/xle-samples/budget-with-mistakes.xlsx for errors and likely bugs. Don't change
> anything yet; explain each problem and how much it affects the totals.

In Claude Code, `/xle:check ~/xle-samples/budget-with-mistakes.xlsx` does the same. The
agent uses `xlsx_inspect` (`what: "errors"`, `"audit"`, `"precedents"`).

## With the command line

**1. Read the sheet with its formulas.** `--formulas` shows each formula next to its
saved result:

```sh
xle read budget-with-mistakes.xlsx Budget --formulas
```
<!-- expect: | 4 | Engineering | 88000 | 90000 | 91000 | 93000 | 352000 | 18 | -->

**2. Formula errors** (`#DIV/0!`, `#N/A`, `#REF!`, `#VALUE!`…):

```sh
xle errors budget-with-mistakes.xlsx
```
<!-- expect: Budget!H7: =F7/G7 → #DIV/0! -->

```text
1 formula error(s) (1 #DIV/0!)
  Budget!H7: =F7/G7 → #DIV/0!
```

**3. Likely bugs.** `xle audit` looks for patterns that are often mistakes. A finding is a
place to look, not proof of a bug:

```sh
xle audit budget-with-mistakes.xlsx
```
<!-- expect: Budget!F4: typed value 352000; the cells above and below hold the same formula -->
<!-- expect: Budget!E9: =SUM(E2:E7): SUM(E2:E7) leaves out E8 between the range and the formula -->

```text
audit: 3 finding(s) — patterns that are often bugs; check each, change only what is wrong
error (1): the formula's saved result is an error, or it contains #REF!
  Budget!H7: =F7/G7 → #DIV/0!
number-among-formulas (1): a typed number between formulas that agree with each other
  Budget!F4: typed value 352000; the cells above and below hold the same formula
range-stops-short (1): an aggregate's range stops before numbers that sit between it and the formula
  Budget!E9: =SUM(E2:E7): SUM(E2:E7) leaves out E8 between the range and the formula
```

So: Engineering's total is a typed number (and it is wrong: the quarters add up to
362,000), the Q4 total leaves out Support, and Legal's cost per head divides by a
headcount of 0.

**4. Follow a cell** to see what it reads (or, with `--dependents`, what reads it):

```sh
xle trace budget-with-mistakes.xlsx Budget!H7
xle trace budget-with-mistakes.xlsx Budget!F4 --dependents
```
<!-- expect: Budget!H7 reads Budget!G7 (1 non-empty) -->

**5. Fix the three mistakes** in a copy:

```sh
xle set budget-with-mistakes.xlsx -o budget-fixed.xlsx \
  'Budget!F4==SUM(B4:E4)' \
  'Budget!E9==SUM(E2:E8)' \
  'Budget!H2:H8==IF(G2=0,"",F2/G2)'
```
<!-- expect: Budget!F4: 352000 → =SUM(B4:E4) -->
<!-- expect: Nothing else changed. -->

**6. Audit again,** and compare the totals before and after:

```sh
xle audit budget-fixed.xlsx
xle errors budget-fixed.xlsx
xle diff budget-with-mistakes.xlsx budget-fixed.xlsx
```
<!-- expect: audit: no findings -->
<!-- expect: 0 formula error(s) -->
<!-- expect: Budget!F9: =SUM(F2:F8) (cached 935500) → =SUM(F2:F8) (cached 945500) -->

The grand total was 10,000 too low and the Q4 total 23,000 too low.

## Checking a model you changed

`--since` reports only what is new compared with an earlier version, so you can check
your own edits on a large workbook that already had findings:

```sh
xle audit budget-fixed.xlsx --since budget-with-mistakes.xlsx
```
<!-- expect: audit: no findings (new since the earlier file) -->

Every write command (`set`, `fill`, `add-sheet`…) also audits the cells it wrote and
prints `audit of the cells you wrote:` when it finds something, so mistakes are caught as
they are made.

## Going further

- `xle model FILE` maps a model: input rows, formula rows, which sheets feed which.
- `xle check FILE` raises each input by 10% and shows which results move, and which way.
  A cost that raises profit is a sign error; a result that moves with nothing is a typed
  number.
- `xle goal-seek FILE Budget!F9 1000000 Budget!B2` finds the input that gives a target.
