# Completeness round: agent regression check

The completeness round added new workbooks, CSV and legacy import, sheet deletion, merges, layout,
validation, conditional formats and charts. These runs check that agents using xle (arm B) solve the
existing tasks as well as before. They are a regression check, not a benchmark of the new features.

**Setup.** Arm B (the `xle` CLI plus `skills/xle/SKILL.md`), with no other interpreter. Sonnet, Claude
subscription only (`run.py` refuses API credentials, and `claude auth status` showed a claude.ai login),
dev splits only, 2 jobs, stop at the first usage limit (none was hit). The build was frozen as
`.cache/frozen/complete`. Its label is `cc47782`, but it was built from the working tree that became
`94ae5e4`; the commits after that only touch docs and chart edge cases that these tasks never reach.
Scripts: `bench/agent/run_complete.sh` and `bench/agent/run_complete_ctrl.sh`.

| Bench (dev, Sonnet, arm B) | Tasks | Runs | Baseline right+undamaged | **This round** | Damaged outputs | Median s | $/run |
|---|---:|---:|---:|---:|---:|---|---|
| SSB Verified | 30 | 60 | 53/60 = 88% (r4-sonnet-rep1/2) | **55/60 = 92%** | 0 (was 0) | 9.9 → 9.9 | 0.064 → 0.074 |
| Own tasks | 16 | 32 | 31/32 = 97% (r2-rep1/2) | **29/32 = 91%** | 0 | 8.4 → 7.8 | 0.069 → 0.062 |

SSB Verified per task: 31628 went from 1/2 to 2/2, 48643 from 1/2 to 2/2, and nothing got worse.

**Own tasks.** Two tasks dropped: E2-xlsm-inputs (1/2 → 0/2) and K1-whatif (2/2 → 1/2). Own tasks
had not been run since round 2, while the skill and CLI on main changed in rounds 3 and 4. To separate
this round's effect from those changes, I ran the two tasks again with main's build and skill (`b4a0dda`,
whose xle code is the same as `991886f`) and with this round's build:

| Build | E2-xlsm-inputs | K1-whatif |
|---|---:|---:|
| main (`ctrl-main-rep1/2`) | 0/2 | 1/2 |
| this round (`complete-rep1..4`) | 2/4 | 3/4 |

Main does no better on these two tasks, so the drop is run-to-run variance (or comes from round 3/4,
which is already on main), not this round's changes. In the E2 failures the agent puts the combined
out-of-pocket maximum in the merged B12:C12 instead of D12. In the K1 failure it computes the what-if
by hand instead of running `xle calc`.
