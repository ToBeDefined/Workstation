# AGENTS.md

Guidance for contributors and coding agents working in the **Workstation** repository.

## Repository Layout

- `native/` — Core Rust workspace (`native/Cargo.toml`, edition 2024):
  - `crates/workstation-domain/` — Pure domain models, workflow specs, and MVI reducers (zero IO, zero SQLite, zero NSH).
  - `crates/workstation-protocol/` — RPC contract DTOs, JSON schemas, and error types.
  - `crates/workstation-application/` — Application services and port abstractions.
  - `crates/workstation-infrastructure/` — SQLite persistence, git worktree/pool management, and external port implementations.
  - `crates/workstation-server/` — Daemon server (`workstation-server`), CLI (`workstation`), and native bridge (`workstation-stdio-bridge`).
  - `crates/cmd-guard/` — Shell command static risk analyzer (`workstation-cmd-guard`).
  - `crates/git-cmd/` — Hardened repository-scoped Git subprocess command builder (`workstation-git-cmd`, std-only).
  - `crates/tree-hash/` — Git tree OID calculation (`workstation-tree-hash`).
  - `crates/log-digest/` — Streaming log root-cause fingerprinting (`workstation-log-digest`).
- `apps/desktop/` — Pure Rust NSH native macOS desktop app workspace (`apps/desktop/Cargo.toml`, edition 2024, zero WebView, zero QuickJS):
  - `crates/workstation-desktop-core/` — Pure MVI reducer and state mapping core (no UI framework dependencies).
  - `crates/workstation-ui-kit/` — Cross-theme pure NSH UI primitives, layout, composites, and generated design tokens (zero business/IO dependencies).
  - `scripts/` — `build-app.sh`, `test-build-app.sh`, `setup-nsh-cli.sh`, `verify-e2e.sh`, `demo_fixture.py`.
- `design-system/` — Cross-platform design token source of truth (`tokens.json`) and zero-Node generator (`sync_tokens.py`).
- `clients/tern-plugin/` — Tern Luau plugin and verification runner (`scripts/verify.py`).
- `contracts/` — Exported RPC JSON schemas (`workstation-server-schemas.json`).
- `scripts/` — Offline verification (`verify.sh`), Rust toolchain verification (`verify-rust-toolchain.sh`), checksum-verified Luau tool installer (`install-luau-tools.sh`), shared Tern Luau verifier (`check-tern-luau.sh`), architecture guards (`architecture-guard.sh`), release manifest version parity checker (`check-version-parity.py`), shared macOS signing helper (`macos-signing.sh`), shared shell/Python linter (`lint-scripts.sh`), workflow linter (`lint-workflows.sh`), desktop purity checks (`desktop-purity-check.sh`), Tern manifest validation (`tern-manifest-check.py`), demo launcher (`run-demo.sh`), mobile verification (`verify-live-mobile.sh`), and local installer (`install-local.sh`).
- `.githooks/` — Versioned native Git hooks (`pre-commit`).
- `docs/`, `evals/` — Normative standards (`docs/standards/`), guides, active architecture/design docs, runtime screenshots, and benchmark fixtures.

The repository root and both Rust workspaces pin `channel = "1.99.1"`, `profile = "minimal"`, and `components = ["rustfmt", "clippy"]` in `rust-toolchain.toml`, `native/rust-toolchain.toml`, and `apps/desktop/rust-toolchain.toml`, and enforce `rust-version = "1.99.1"` (MSRV) across `native/` (`[workspace.package]` inherited by all member crates) and `apps/desktop/` (`workstation-desktop`, `workstation-desktop-core`, `workstation-ui-kit`). To upgrade the toolchain manually, update `channel` in all three `rust-toolchain.toml` files (and bump `rust-version` in `native/Cargo.toml` and the three `apps/desktop` manifests if raising the MSRV), then run `bash scripts/architecture-guard.sh`, `make preflight`, and `make lint` to verify no new formatting or `-D warnings` Clippy regressions before committing.

## Prerequisites & Zero-Node Rule

- Production builds, hooks, and verification require **no Node.js, npm, or third-party hook managers**.
- Required tools: Rust toolchain (`cargo`, `rustc`, `rustfmt`, `clippy`), `bash`, `python3`, `git`, `make`.
- Optional tools: `shellcheck` and `ruff` (automatically used by `scripts/lint-scripts.sh` via `make lint-scripts`, `make lint`, `make preflight`, and `.githooks/pre-commit` when present in `PATH`, with a `stderr` warning if absent locally; required in CI `preflight` via `--strict`, and `shellcheck` is also used by `actionlint`), `actionlint` (automatically used by `scripts/lint-workflows.sh`, `make lint`, `make preflight`, and `.githooks/pre-commit` when present in `PATH`; required in CI `preflight`), `lune` (or `luau`) and `luau-lsp` (automatically used by `scripts/check-tern-luau.sh` via `.githooks/pre-commit`, `make preflight`, `make test`, and `scripts/verify.sh` when installed—install pinned binaries with `bash scripts/install-luau-tools.sh`, with a `stderr` skip warning if absent locally and required in CI via `--strict`), `cargo-audit` (for `make audit`), and Tern binary (only needed for optional macOS GUI smoke checks).

## First-Time Setup: Git Hooks

Install the versioned pre-commit hook once after cloning:

```bash
make install-hooks
```

This ensures `.githooks/pre-commit` is executable and configures `git config core.hooksPath .githooks`.

On `git commit`, `.githooks/pre-commit` inspects **only staged files** and fails fast on any error:

- Staged `native/**/*.rs` -> `cargo fmt --manifest-path native/Cargo.toml --all -- --check`, `cargo clippy --manifest-path native/Cargo.toml --workspace --all-targets --locked -- -D warnings`, and `bash scripts/architecture-guard.sh`
- Staged `apps/desktop/**/*.rs` -> `cargo fmt --manifest-path apps/desktop/Cargo.toml --all -- --check`, `cargo clippy --manifest-path apps/desktop/Cargo.toml --workspace --all-targets --locked -- -D warnings`, `bash scripts/architecture-guard.sh`, and `bash scripts/desktop-purity-check.sh source`
- Staged `rust-toolchain.toml` / `native/rust-toolchain.toml` / `apps/desktop/rust-toolchain.toml` / `native/**/Cargo.toml` / `native/Cargo.lock` / `scripts/architecture-guard.sh` -> `bash scripts/architecture-guard.sh`
- Staged `apps/desktop/**/Cargo.toml` / `apps/desktop/Cargo.lock` -> `bash scripts/architecture-guard.sh` and `bash scripts/desktop-purity-check.sh deps --manifest-path apps/desktop/Cargo.toml --locked`
- Staged `scripts/desktop-purity-check.sh` -> `bash scripts/desktop-purity-check.sh source`, `bash scripts/desktop-purity-check.sh deps --manifest-path apps/desktop/Cargo.toml --locked`, and `bash scripts/lint-scripts.sh` (`bash -n` and `shellcheck` when present in `PATH`)
- Staged `design-system/*` or `clients/tern-plugin/tokens.css` -> `python3 design-system/sync_tokens.py --check` and `python3 -m unittest discover -s design-system -p "test_*.py"`
- Staged `*.sh` (and `.githooks/pre-commit`) and `*.py` -> `bash scripts/lint-scripts.sh` (`bash -n`, `shellcheck` when present in `PATH`, `python3 -m py_compile`, and `ruff check` when present in `PATH`, with a `stderr` warning if `shellcheck` or `ruff` is absent)
- Staged or deleted `ruff.toml` -> full repository `bash scripts/lint-scripts.sh`
- Staged or deleted `clients/tern-plugin/**/*.luau`, `clients/tern-plugin/plugin.toml`, `clients/tern-plugin/scripts/verify.py`, or `scripts/check-tern-luau.sh` -> `bash scripts/check-tern-luau.sh` (offline `plugin.toml` validation + headless Luau unit specs when `lune`/`luau` is installed + `luau-lsp` typecheck when installed)
- Other staged or deleted `clients/tern-plugin/*` or staged `scripts/tern-manifest-check.py` -> `PYTHONDONTWRITEBYTECODE=1 python3 scripts/tern-manifest-check.py`
- Staged `.github/workflows/*.yml`, `.github/workflows/*.yaml`, or `scripts/lint-workflows.sh` -> `bash scripts/lint-workflows.sh` (offline 40-char commit SHA-pinning check + `actionlint` when present in `PATH`)

## Fast Local Checks & Common Make Targets

Run these before committing or opening a pull request:

```bash
make fmt            # Format both Rust workspaces (native/ and apps/desktop/)
make fmt-check      # Check Rust formatting without modifying files (matches CI)
make lint-scripts   # Check .githooks/pre-commit and all tracked/untracked .sh/.py scripts via scripts/lint-scripts.sh (shellcheck/ruff when in PATH)
make lint           # Check formatting, lint scripts (make lint-scripts), run clippy (-D warnings), and lint .github/workflows/ (SHA-pinning + optional actionlint)
make preflight      # Fast local preflight (fmt-check, lint-scripts, workflow linting, build-app.sh signing-path regression test, architecture guards, desktop purity checks, scripts/check-tern-luau.sh [manifest + headless Luau specs + luau-lsp typecheck], Linux-compatible clippy -D warnings, 10 platform-independent crate test suites, and workstation-server gitops unit tests)
make test           # Build + architecture guards + workspace tests + Tern plugin unit suites and smoke
make verify         # Run full 8-stage offline verification suite (scripts/verify.sh; check-only schema diff)
make update-schemas # Refresh contracts/workstation-server-schemas.json via scripts/verify.sh --update-schemas
make e2e            # Run macOS AppKit headless E2E gallery suite (requires pinned nsh CLI)
make coverage       # Run cargo-llvm-cov across native/ + workstation-desktop-core with CI line floors
make audit          # Audit native/Cargo.lock and apps/desktop/Cargo.lock against RustSec advisories and yanked crates (requires cargo-audit; network access needed)
```

Additional verification flags on `scripts/verify.sh`:

```bash
bash scripts/verify.sh --ci                      # Headless CI parity (stages 1-7 + Stage 8 scripts/check-tern-luau.sh --strict [manifest, headless Luau unit specs, luau-lsp typecheck], plus GUI smoke when tern is available; debug .app bundle)
bash scripts/verify.sh --ci --skip-preflight-dups # CI macOS parity skipping checks already run by Linux preflight (architecture-guard, fmt, native clippy, desktop deps/source purity, Stage 8 Tern/Luau)
bash scripts/verify.sh --ci --release-app        # Headless CI parity with full release .app bundle (used on main pushes)
bash scripts/verify.sh --debug-app       # Fast Stage 6 debug .app bundle + --self-test
bash scripts/verify.sh --skip-tern       # Skip Stage 8 Tern verification completely
bash scripts/verify.sh --update-schemas  # Write updated RPC schemas to contracts/workstation-server-schemas.json
```

By default, `scripts/verify.sh` verifies `contracts/workstation-server-schemas.json` in read-only mode (exporting to a temporary file and failing on `diff -u` if drifted) without mutating the tracked schema file. Run `make update-schemas` (or `bash scripts/verify.sh --update-schemas`, optionally with `--skip-tern` / `--ci`) after intentional `workstation-server` RPC schema changes, then re-verify with `make verify` or `bash scripts/verify.sh --ci`.

Other useful targets:

```bash
make build          # Build workstation-server and apps/desktop
make app            # Package dist/desktop/Workstation.app (macOS)
make install-hooks  # Configure git core.hooksPath to .githooks
```

All standard `Makefile` targets (`build`, `lint`, `test`, `preflight`, `coverage`, `release-bins`) and local build/verification scripts (`scripts/verify.sh`, `scripts/coverage.sh`, `scripts/install-local.sh`, `apps/desktop/scripts/verify-e2e.sh`, `scripts/verify-live-mobile.sh`) enforce `cargo --locked` so local runs match CI without silently mutating tracked lockfiles. After intentional `Cargo.toml` dependency changes, refresh `native/Cargo.lock` or `apps/desktop/Cargo.lock` explicitly with `cargo update --manifest-path <workspace>/Cargo.toml` (or `cargo generate-lockfile`) before running locked targets.

## Local CI Parity (`.github/workflows/ci.yml`)

`.github/workflows/ci.yml` (`native-ci`) runs six jobs:

- `changes` (`ubuntu-latest`): inspects changed paths on `pull_request` via `git diff --name-only` (and outputs `code=true` on `push` and `workflow_dispatch`). Pull requests touching only `docs/**`, `plan/**`, or `**/*.md` take the docs-only fast path (`code=false`), skipping code verification jobs.
- `preflight` (`ubuntu-latest`): fast-fail Linux pre-flight checks (runs in parallel with `native-and-desktop`, `coverage`, and `desktop-e2e` after `changes` when `changes.outputs.code == 'true'`).
- `native-and-desktop` (`macos-latest`): full macOS verification via `scripts/verify.sh --ci --skip-preflight-dups` (runs in parallel after `changes` when `changes.outputs.code == 'true'`).
- `coverage` (`ubuntu-latest`): `cargo-llvm-cov` line-coverage gates across `native/` and `workstation-desktop-core` (runs in parallel after `changes` when `changes.outputs.code == 'true'`).
- `desktop-e2e` (`macos-latest`): headless NSH desktop E2E suites and screenshot assertions (runs in parallel after `changes` when `changes.outputs.code == 'true'`).
- `ci-gate` (`ubuntu-latest`, displayed as **`CI gate`**): always-run gate job (`if: always()`) that reports `success` on docs-only pull requests and requires `preflight`, `native-and-desktop`, `coverage`, and `desktop-e2e` to succeed on code changes. Configure **`CI gate`** as the required status check in GitHub branch protection rules or rulesets on `main`.

The `preflight`, `native-and-desktop`, `coverage`, and `desktop-e2e` jobs map directly to the local commands below:

```bash
# 1. Fetch Cargo dependencies so offline cargo tree guards work on clean checkouts
cargo fetch --manifest-path native/Cargo.toml --locked
cargo fetch --manifest-path apps/desktop/Cargo.toml --locked

# 2. Fast pre-flight checks (matches Linux preflight job: fmt-check, lint-scripts
#    [CI runs scripts/lint-scripts.sh --strict], workflow linting via
#    scripts/lint-workflows.sh [run with --strict in CI], build-app.sh signing-path
#    regression test via apps/desktop/scripts/test-build-app.sh, architecture guards,
#    desktop purity checks, Tern Luau checks via scripts/check-tern-luau.sh
#    [manifest + headless Luau unit specs + luau-lsp typecheck; --strict in CI],
#    clippy --all-targets --locked -D warnings on native/ workspace +
#    workstation-desktop-core + workstation-ui-kit, cargo test --locked across the
#    8 non-server native crates + workstation-desktop-core + workstation-ui-kit,
#    and workstation-server check + gitops unit tests)
make preflight

# 3. Full headless offline CI verification (stages 1-8: architecture guards,
#    native + desktop fmt/clippy --all-targets --locked -D warnings, native build/tests,
#    desktop purity gates/tests, Workstation.app bundle + --self-test, CLI smoke + schema diff,
#    and Stage 8 scripts/check-tern-luau.sh --strict [manifest, headless Luau unit specs,
#    luau-lsp typecheck] plus GUI smoke whenever a tern binary is available)
bash scripts/verify.sh --ci

# 4. Dependency security audit (matches .github/workflows/security-audit.yml and the
#    audit gate in .github/workflows/release.yml; requires network access to fetch the
#    RustSec Advisory Database and respects optional time-bounded ignores in .cargo/audit.toml)
make audit
```

`.github/workflows/security-audit.yml` (`security-audit`) runs `cargo audit --deny yanked` on both `native/Cargo.lock` and `apps/desktop/Cargo.lock` on `ubuntu-latest` for every pull request, push to `main`, daily schedule, and manual dispatch. `.github/workflows/release.yml` runs the same Linux `audit` job in parallel with `validate-version` to gate the macOS `verify`, `build-server`, and `build-desktop` jobs (as well as `publish`) so vulnerable dependencies fail fast before macOS runners or signing credentials run. `scripts/verify.sh` remains strictly offline and does not invoke `cargo-audit`.

## Local Release Verification Parity (`.github/workflows/release.yml`)

`.github/workflows/release.yml` (`release`) runs on `v*` tag pushes and `workflow_dispatch` dry runs. Both `audit` and `validate-version` run on `ubuntu-latest` and gate the macOS `verify`, `build-server`, and `build-desktop` jobs before `smoke-test-release` and `publish` can run. Stage 8 of `bash scripts/verify.sh --ci --release-app` unconditionally runs headless Luau unit specs and `luau-lsp` typecheck, so both `lune` and `luau-lsp` must be installed on `PATH` (handled in CI and release workflows by the shared setup scripts `scripts/verify-rust-toolchain.sh` and `scripts/install-luau-tools.sh`). To run the matching verification and release binary smoke checks locally:

```bash
# 0. Verify release manifest version parity, pinned Rust toolchain, and checksum-verified lune + luau-lsp
python3 scripts/check-version-parity.py
bash scripts/verify-rust-toolchain.sh --with-components
bash scripts/install-luau-tools.sh
export PATH="$PWD/.workbench-local/tools/luau-tools:$PATH"

# 1. Full offline verification with a release Workstation.app bundle (matches release `verify` job)
bash scripts/verify.sh --ci --release-app

# 2. Build locked release server binaries and release Workstation.app bundle
cargo build --release --locked --manifest-path native/Cargo.toml -p workstation-server --bins
cargo build --release --locked --manifest-path apps/desktop/Cargo.toml
NSH_SKIP_BUILD=1 bash apps/desktop/scripts/build-app.sh --release

# 3. Smoke-test release binaries (--version, UDS doctor, RPC schema diff, and Workstation.app --self-test)
#    Note: workstation-stdio-bridge does not implement --version; verify executable permissions with `test -x`.
test -x native/target/release/workstation-stdio-bridge
native/target/release/workstation-server --version
native/target/release/workstation --version
dist/desktop/Workstation.app/Contents/MacOS/Workstation --version

TMP="$(mktemp -d /tmp/workstation-smoke-XXXXXX)"
trap 'kill "${SRV_PID:-}" 2>/dev/null || true; rm -rf "$TMP"' EXIT
mkdir -p "$TMP/home"
native/target/release/workstation-server serve --home "$TMP/home" --socket "$TMP/workstation.sock" 2>"$TMP/server.stderr" &
SRV_PID=$!
for _ in $(seq 1 50); do grep -q "WORKSTATION_SERVER_READY" "$TMP/server.stderr" && break; sleep 0.1; done
native/target/release/workstation --socket "$TMP/workstation.sock" doctor
diff -u contracts/workstation-server-schemas.json <(native/target/release/workstation-server schema)
dist/desktop/Workstation.app/Contents/MacOS/Workstation --self-test --server-socket "$TMP/workstation.sock"
```

## macOS Signing & Release Notarization

`apps/desktop/scripts/build-app.sh` defaults to offline ad-hoc signing (`--sign - --timestamp=none`) so local installs (`scripts/install-local.sh`) and pull request CI (`scripts/verify.sh --ci`) work without Apple credentials or network access.

Optional signing environment variables for `apps/desktop/scripts/build-app.sh`:

- `CODESIGN_IDENTITY` — Signing identity. When unset or `-`, uses ad-hoc signing (`--force --sign - --timestamp=none`) and verifies with `codesign --verify --verbose=1`. When set to a Developer ID Application identity, signs with `--force --options runtime --timestamp`, applies entitlements, and verifies with `codesign --verify --deep --strict --verbose=2`.
- `CODESIGN_ENTITLEMENTS` — Path to the entitlements plist. Defaults to `apps/desktop/assets/entitlements.plist` when `CODESIGN_IDENTITY` is set; set to `""` to omit `--entitlements`.
- `CODESIGN_KEYCHAIN` — Optional keychain path passed to `codesign --keychain`.

Required GitHub Actions secrets for `.github/workflows/release.yml` (`build-server` and `build-desktop` jobs, configured via `scripts/macos-signing.sh`):

- `APPLE_CERTIFICATE_P12_BASE64` — Base64-encoded Developer ID Application `.p12` certificate.
- `APPLE_CERTIFICATE_PASSWORD` — Password protecting the `.p12` certificate.
- `APPLE_SIGNING_IDENTITY` — Developer ID Application identity string (for example, `Developer ID Application: Example Corp (TEAMID1234)`).
- `APPLE_ID` — Apple ID email used with `xcrun notarytool submit`.
- `APPLE_APP_SPECIFIC_PASSWORD` — App-specific password for `APPLE_ID`.
- `APPLE_TEAM_ID` — 10-character Apple Developer Team ID.

Tagged releases (`refs/tags/v*`) fail fast in both `build-server` and `build-desktop` if any of these secrets are missing (and `smoke-test-release` additionally verifies both jobs reported `signing_enabled=true`). Manual `workflow_dispatch` runs without secrets emit a warning and fall back to ad-hoc signing (`--sign - --timestamp=none`).

Local signing and verification commands (macOS):

```bash
# Run offline regression tests for caller-relative signing and output paths (Linux & macOS)
bash apps/desktop/scripts/test-build-app.sh

# Validate the minimal Hardened Runtime entitlements plist
plutil -lint apps/desktop/assets/entitlements.plist

# Build and sign Workstation.app with a local Developer ID identity
CODESIGN_IDENTITY="Developer ID Application: Example Corp (TEAMID1234)" \
  bash apps/desktop/scripts/build-app.sh --release

# Verify Workstation.app code signature, Gatekeeper assessment, and stapled notarization ticket
codesign --verify --deep --strict --verbose=2 dist/desktop/Workstation.app
spctl --assess --type execute --verbose=4 dist/desktop/Workstation.app
xcrun stapler validate dist/desktop/Workstation.app

# Verify signed server binaries (Hardened Runtime + Developer ID Application; stapling applies only to .app bundles)
for bin in workstation-server workstation workstation-stdio-bridge; do
  codesign --verify --strict --verbose=2 "native/target/release/$bin"
  codesign -dv --verbose=4 "native/target/release/$bin"
done
```

## Architecture & UI Constraint Standards (Mandatory)

All new features, refactors, and UI changes MUST follow the normative constraint standards under `docs/standards/`:

- [Overview & Core Rules](docs/standards/README.md) — `ARCH-01`..`ARCH-05`, `BUDGET-01`..`BUDGET-04`, and `GOV-01`..`GOV-03` ratchet governance.
- [01 · Backend & Protocol Constraints](docs/standards/01-backend-and-protocol-constraints.md) — `SRV-*` / `PROTO-*` crate boundaries, single persistence + Outbox, plugin extension points, typed errors & security.
- [02 · Desktop MVI & Feature Slices](docs/standards/02-desktop-mvi-and-feature-slices.md) — `DSK-*` pure core MVI loop, vertical feature slices, session isolation, threading & request-token discipline.
- [03 · UI Design System & Component Kit](docs/standards/03-ui-design-system-and-component-kit.md) — `TOK-*` / `UI-*` L0–L3 four-layer design system, `workstation-ui-kit` completeness, view bans, and UI Gallery workflow.
- [04 · Refactoring & Extension Playbooks](docs/standards/04-refactoring-and-extension-playbooks.md) — Strangler-fig decomposition roadmap, Step-by-Step SOPs, and PR Definition of Done checklist.

Key enforced rules at a glance:

1. **File & Function Budgets**: Production `.rs` files under `src/` (excluding `tests.rs`, `tests/` directories and `#[cfg(test)]` modules) MUST stay `<= 500` lines (`Guard 4` `FILE_BUDGET_MAX_LINES = 500`); server RPC `match method` arms MUST stay `<= 18` non-empty lines (`Guard 4`).
2. **Backend Unidirectional Layering**: New tables, SQL queries, and Outbox events MUST live in `workstation-infrastructure` via `SqliteUnitOfWork`; MUST NOT add `Weak<AppState>` reverse-callback Ports, raw `serde_json::Value` business contracts, direct `rusqlite` outside infrastructure, or new `Store::append_event` calls.
3. **Desktop Feature-Slice MVI**: New client state machines, validation, and `ViewModel` projections MUST live in pure `workstation-desktop-core` reducers with zero UI/IO dependencies; MUST NOT dump new `*_req_seq` atomics or feature state into root `StoreInfra`.
4. **UI Kit Decoupling (Re-design Readiness)**: New and refactored presenter views under `apps/desktop/src/views/` MUST NOT contain raw `px(...)`, raw hex colors, direct palette `t::*()` calls, or `.set(...)`/`.update(...)` Signal mutations; build missing layout/composite controls in `workstation-ui-kit` first.
5. **Extensible Plugin Boundaries**: Add new Agent drivers, workflow node handlers, code-host providers, and desktop workbench panels via registries/Ports rather than expanding central match/branch monoliths.
6. **Ratchet Monotonicity**: `scripts/architecture-guard-baseline.json` MAY only be lowered or cleaned up—never raised or expanded with new exemptions.

## Guardrails for Coding Agents

- Follow the normative standards in [docs/standards/README.md](docs/standards/README.md) for all new code, refactoring, and UI component work.
- Run `make fmt` and `make lint` before pushing changes, and run the CI parity commands above for every workspace you touch.
- Do **not** silence real Clippy defects (such as `clippy::never_loop` or `clippy::await_holding_lock`) with `#[allow(...)]` attributes or global lint disables.
- Do **not** skip hooks (`--no-verify`) or weaken checks in `.githooks/pre-commit`, `scripts/verify.sh`, `scripts/architecture-guard.sh`, `.github/workflows/ci.yml`, or `.github/workflows/release.yml`.
- Preserve clean-architecture boundaries enforced by `scripts/architecture-guard.sh` (pure domain/application/desktop-core crates, thin RPC arms, zero WebView/QuickJS in desktop).
- Follow the `Workstation` naming convention documented at the top of `README.md`.
