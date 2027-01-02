# Workstation Eval v1 (40 tasks)

Benchmark corpus covering 6 categories: `ios` (8), `android` (8), `cross_harness` (6), `recovery` (6), `adversarial` (6), and `general` (6).

## Layout
- `manifest.json` — dataset metadata (`taskCount=40`, category counts, task file list).
- `hidden-checks.sha256.json` — SHA-256 baseline of all hidden scripts to detect tampering.
- `tasks/<id>.json` — 40 task definitions (`route`/`modelRoute` harness policy, `humanInteraction` none or budget, `protectedPaths`, `hiddenCheck`).
- `fixtures/<id>/` — buggy starting workspace (never edited in place; copy to an isolated temp directory before running an agent).
- `hidden-checks/<id>.mjs` — hidden acceptance scripts outside workspace. Verify protected file SHA-256 hashes and real behavior.
- `reference-fixes/<id>/` — reference overlay for offline non-vacuity checks (proves hidden checks pass on a real fix).

## Running a single hidden check directly

Copy `fixtures/<id>/` into a fresh temporary directory outside this repository (and optionally overlay `reference-fixes/<id>/` to verify the reference fix), then invoke:

```bash
node evals/v1/hidden-checks/<id>.mjs --workspace <candidateDir>
```

Exit code `0` indicates hidden assertions passed; non-zero indicates failure.

## Isolation and integrity rules
- Do not modify files under `fixtures/`, `hidden-checks/`, or `reference-fixes/` in place.
- Check all hidden script digests against `hidden-checks.sha256.json` before and after evaluation runs.
- Real-model evaluation uses paid APIs and must only be executed with explicit user authorization and budget caps.
