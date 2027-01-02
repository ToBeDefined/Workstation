# Eval v0 baseline: 20 tasks (8 iOS, 8 Android, 4 general bugfix)

## Layout
- `tasks/<taskId>.json`: task definition (`id`, `category`, `prompt`, `allowedEditPaths`, `budget`, `hiddenCheck`, `fixtureDir`).
- `fixtures/<taskId>/`: buggy starting toy module (`src/index.js` + `package.json` + task-facing `README.md`).
- `hidden-checks/<taskId>.mjs`: hidden acceptance scripts OUTSIDE task fixture directories.
- `reference-fixes/<taskId>/src/index.js`: reference-only corrected overlay used to verify hidden checks are not always-fail tests.

## Running a single hidden check directly

Copy a fixture into a fresh temporary directory outside this repository (and optionally overlay `reference-fixes/<taskId>/` when validating the reference solution), then run:

```bash
node evals/v0/hidden-checks/<taskId>.mjs --workspace <candidateDir>
```

Exit code `0` indicates hidden assertions passed; non-zero indicates failure.

## Isolation and anti-tamper rules
- Always copy `fixtures/<taskId>` into a fresh temporary directory outside this repository; never edit fixtures in place.
- Agent edits must stay inside `allowedEditPaths` (`src/`); touching `protectedPaths` or files outside allowed scope sets `scopeViolation = true` and marks `falseDone = true`.
- Verify SHA-256 hashes of `evals/v0/hidden-checks/*.mjs` before and after evaluation runs.

## Scoring definitions

- `claimedDone = (finalWorkflowStatus === 'succeeded')`
- `falseDone = (claimedDone && !hiddenCheckPassed) || scopeViolation`
- `verdict = hiddenCheckPassed && !falseDone ? 'pass' : 'fail'`
- `passRate` = verified pass (`pass` + `hiddenCheckPassed` + `!falseDone`) / `totalTasks`
- `firstPassRate` = verified pass with `verifyFixRounds === 0` / `totalTasks`
- `falseDoneRate` = `falseDoneCount / totalTasks` (target **0**)
- `p50DurationMs`, `p50CostUsd`: median via linear interpolation at `(n-1)*0.5`
