"""Architecture guard checks (Guards 1-4) with exhaustive boundary discovery and ratchet baselines.

Zero external dependencies (Python 3.11+ standard library only) and offline-ready.
"""

from __future__ import annotations

import argparse
from collections.abc import Callable
from dataclasses import dataclass
import json
import pathlib
import re
import subprocess
import sys
import tomllib

RPC_ARM_MAX_LINES = 18

SIDE_EFFECT_TOKENS: tuple[str, ...] = (
    "std::fs",
    "std::env",
    "SystemTime::now",
)


@dataclass(frozen=True)
class CrateDependencyPolicy:
    workspace: str
    banned_exact: frozenset[str] = frozenset()
    banned_prefixes: tuple[str, ...] = ()
    direct_banned_exact: frozenset[str] = frozenset()
    direct_banned_prefixes: tuple[str, ...] = ()
    std_only: bool = False


_STANDALONE_UTILITY_BANNED_EXACT = frozenset(
    {
        "rusqlite",
        "reqwest",
        "hyper",
        "workstation-domain",
        "workstation-protocol",
        "workstation-application",
        "workstation-infrastructure",
        "workstation-server",
        "workstation-desktop-core",
        "workstation-ui-kit",
        "workstation-desktop",
    }
)

_UI_KIT_BANNED_BUSINESS = frozenset(
    {
        "rusqlite",
        "reqwest",
        "hyper",
        "nsh-js",
        "quickjs",
        "workstation-domain",
        "workstation-protocol",
        "workstation-application",
        "workstation-infrastructure",
        "workstation-server",
        "workstation-desktop-core",
        "workstation-desktop",
    }
)

CRATE_DEPENDENCY_POLICIES: dict[str, CrateDependencyPolicy] = {
    "workstation-domain": CrateDependencyPolicy(
        workspace="native",
        banned_exact=frozenset({"rusqlite", "reqwest", "hyper", "nsh-core", "nsh-base", "nsh-engine"}),
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-protocol": CrateDependencyPolicy(
        workspace="native",
        banned_exact=frozenset({"rusqlite", "reqwest", "hyper"}),
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-application": CrateDependencyPolicy(
        workspace="native",
        banned_exact=frozenset({"rusqlite", "reqwest", "hyper"}),
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-infrastructure": CrateDependencyPolicy(
        workspace="native",
        banned_exact=frozenset({"workstation-server", "nsh-core", "nsh-base", "nsh-engine"}),
        banned_prefixes=("nsh-",),
    ),
    "workstation-git-cmd": CrateDependencyPolicy(
        workspace="native",
        std_only=True,
    ),
    "workstation-cmd-guard": CrateDependencyPolicy(
        workspace="native",
        banned_exact=_STANDALONE_UTILITY_BANNED_EXACT
        | {"workstation-git-cmd", "workstation-tree-hash", "workstation-log-digest"},
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-log-digest": CrateDependencyPolicy(
        workspace="native",
        banned_exact=_STANDALONE_UTILITY_BANNED_EXACT
        | {"workstation-git-cmd", "workstation-tree-hash", "workstation-cmd-guard"},
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-tree-hash": CrateDependencyPolicy(
        workspace="native",
        banned_exact=_STANDALONE_UTILITY_BANNED_EXACT | {"workstation-cmd-guard", "workstation-log-digest"},
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-server": CrateDependencyPolicy(
        workspace="native",
        banned_exact=frozenset(
            {
                "workstation-desktop",
                "workstation-desktop-core",
                "workstation-ui-kit",
                "nsh-core",
                "nsh-base",
                "nsh-engine",
                "nsh-js",
                "quickjs",
            }
        ),
        banned_prefixes=("nsh-", "quickjs"),
        direct_banned_exact=frozenset({"rusqlite"}),
    ),
    "workstation-desktop-core": CrateDependencyPolicy(
        workspace="desktop",
        banned_exact=frozenset({"rusqlite", "reqwest", "hyper"}),
        banned_prefixes=("tokio", "nsh-"),
    ),
    "workstation-ui-kit": CrateDependencyPolicy(
        workspace="desktop",
        banned_exact=_UI_KIT_BANNED_BUSINESS,
        banned_prefixes=("nsh-js", "quickjs"),
        direct_banned_exact=_UI_KIT_BANNED_BUSINESS | {"tokio"},
        direct_banned_prefixes=("tokio-", "workstation-", "quickjs", "nsh-js"),
    ),
    "workstation-desktop": CrateDependencyPolicy(
        workspace="desktop",
        banned_exact=frozenset(
            {
                "rusqlite",
                "reqwest",
                "hyper",
                "workstation-server",
                "workstation-infrastructure",
                "workstation-application",
                "workstation-cmd-guard",
                "workstation-git-cmd",
                "workstation-log-digest",
                "workstation-tree-hash",
                "nsh-js",
                "quickjs",
            }
        ),
        banned_prefixes=("nsh-js", "quickjs"),
    ),
}


@dataclass(frozen=True)
class RpcArm:
    file_rel: str
    methods: tuple[str, ...]
    line_count: int
    body: str

    @property
    def key(self) -> str:
        return f"{self.file_rel}::{' | '.join(self.methods)}"


def load_baseline(baseline_path: pathlib.Path) -> dict[str, dict[str, int]]:
    if not baseline_path.is_file():
        raise SystemExit(f"ARCH_GUARD_FAIL: missing ratchet baseline file {baseline_path}")
    raw = json.loads(baseline_path.read_text(encoding="utf-8"))
    if not isinstance(raw, dict):
        raise SystemExit(f"ARCH_GUARD_FAIL: ratchet baseline {baseline_path} must be a JSON object")
    return raw


def evaluate_ratchet(
    actual: dict[str, int],
    baseline: dict[str, int],
    *,
    section: str,
    baseline_rel: str,
    floor: int = 0,
    unit: str = "violations",
) -> list[str]:
    """Compare actual counts against a ratchet baseline.

    Returns a list of error messages (empty when all entries satisfy the ratchet).
    Fails both on regressions (actual > baseline or actual > floor when unbaselined)
    and on un-tightened reductions (actual < baseline or stale baseline keys).
    """
    errors: list[str] = []

    for key, limit in sorted(baseline.items()):
        if not isinstance(limit, int) or isinstance(limit, bool) or limit <= floor:
            errors.append(
                f"ARCH_GUARD_FAIL: {baseline_rel} [{section}] entry {key!r} has invalid baseline {limit!r} (must be integer > {floor})"
            )

    for key, count in sorted(actual.items()):
        if key in baseline:
            limit = baseline[key]
            if count > limit:
                errors.append(
                    f"ARCH_GUARD_FAIL: [{section}] {key} regressed to {count} {unit} (ratchet baseline {limit})"
                )
            elif count < limit:
                if count <= floor:
                    errors.append(
                        f"ARCH_GUARD_FAIL: [{section}] {key} dropped to {count} {unit} (baseline {limit}); "
                        f"remove {key!r} from '{section}' in {baseline_rel} to lock in the improvement"
                    )
                else:
                    errors.append(
                        f"ARCH_GUARD_FAIL: [{section}] {key} improved to {count} {unit} (baseline {limit}); "
                        f"lower {key!r} to {count} in '{section}' in {baseline_rel} to lock in the improvement"
                    )
        elif count > floor:
            errors.append(
                f"ARCH_GUARD_FAIL: [{section}] {key} has {count} {unit} (limit {floor})"
            )

    for key in sorted(set(baseline) - set(actual)):
        errors.append(
            f"ARCH_GUARD_FAIL: [{section}] stale baseline entry {key!r} no longer exists (or is 0); "
            f"remove {key!r} from '{section}' in {baseline_rel}"
        )

    return errors


def parse_cargo_tree_names(stdout: str) -> set[str]:
    names: set[str] = set()
    for raw_line in stdout.splitlines():
        line = raw_line.strip()
        if " v" not in line:
            continue
        crate_name = line.split(" v", 1)[0].split()[-1]
        if crate_name:
            names.add(crate_name)
    return names


def cargo_tree_names(manifest: pathlib.Path, pkg: str) -> set[str]:
    out = subprocess.run(
        [
            "cargo",
            "tree",
            "--offline",
            "--locked",
            "--manifest-path",
            str(manifest),
            "-p",
            pkg,
            "--edges",
            "normal",
            "--prefix",
            "none",
        ],
        check=True,
        capture_output=True,
        text=True,
    ).stdout
    return parse_cargo_tree_names(out)


def direct_deps_from_manifest(manifest_path: pathlib.Path) -> set[str]:
    data = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    deps: set[str] = set()
    for section in ("dependencies", "dev-dependencies", "build-dependencies"):
        deps.update(data.get(section, {}).keys())
    return deps


def discover_workspace_crates(repo: pathlib.Path) -> dict[str, tuple[str, pathlib.Path]]:
    """Return mapping of crate_name -> (workspace_key, crate_manifest_path) for both workspaces."""
    workspaces = {
        "native": repo / "native/Cargo.toml",
        "desktop": repo / "apps/desktop/Cargo.toml",
    }
    discovered: dict[str, tuple[str, pathlib.Path]] = {}
    for ws_key, ws_manifest in workspaces.items():
        if not ws_manifest.is_file():
            raise SystemExit(f"ARCH_GUARD_FAIL: missing workspace manifest {ws_manifest}")
        ws_root = ws_manifest.parent
        data = tomllib.loads(ws_manifest.read_text(encoding="utf-8"))
        ws_table = data.get("workspace", {})
        members = ws_table.get("members", [])
        excludes = set(ws_table.get("exclude", []))
        for pattern in members:
            matched_dirs = [ws_root] if pattern == "." else sorted(ws_root.glob(pattern))
            for member_dir in matched_dirs:
                rel_member = str(member_dir.relative_to(ws_root))
                if rel_member in excludes:
                    continue
                crate_manifest = member_dir / "Cargo.toml"
                if not crate_manifest.is_file():
                    continue
                crate_data = tomllib.loads(crate_manifest.read_text(encoding="utf-8"))
                pkg_name = crate_data.get("package", {}).get("name")
                if not pkg_name:
                    raise SystemExit(f"ARCH_GUARD_FAIL: {crate_manifest} missing [package].name")
                if pkg_name in discovered:
                    raise SystemExit(f"ARCH_GUARD_FAIL: duplicate workspace crate {pkg_name!r}")
                discovered[pkg_name] = (ws_key, crate_manifest)
    return discovered


def check_guard1_dependencies(
    repo: pathlib.Path,
    *,
    tree_fn: Callable[[pathlib.Path, str], set[str]] = cargo_tree_names,
    policies: dict[str, CrateDependencyPolicy] = CRATE_DEPENDENCY_POLICIES,
) -> None:
    workspace_manifests = {
        "native": repo / "native/Cargo.toml",
        "desktop": repo / "apps/desktop/Cargo.toml",
    }
    discovered = discover_workspace_crates(repo)

    unregistered = sorted(set(discovered) - set(policies))
    if unregistered:
        raise SystemExit(
            f"ARCH_GUARD_FAIL: unregistered workspace crate(s) missing Guard 1 dependency policy: {unregistered}. "
            "Add an explicit CrateDependencyPolicy entry in scripts/architecture_guard.py."
        )

    stale = sorted(set(policies) - set(discovered))
    if stale:
        raise SystemExit(
            f"ARCH_GUARD_FAIL: Guard 1 policy references non-existent workspace crate(s): {stale}"
        )

    for pkg in sorted(discovered):
        ws_key, crate_manifest = discovered[pkg]
        policy = policies[pkg]
        if policy.workspace != ws_key:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {pkg} belongs to workspace {ws_key!r}, expected {policy.workspace!r}"
            )

        if policy.std_only:
            direct = direct_deps_from_manifest(crate_manifest)
            if direct:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: {pkg} must be std-only with zero dependencies, got {sorted(direct)}"
                )
            names = tree_fn(workspace_manifests[ws_key], pkg)
            if names != {pkg}:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: {pkg} must have no transitive normal dependencies, got {sorted(names)}"
                )
            print(f"  OK: {pkg} is std-only (zero dependencies)")
            continue

        if policy.direct_banned_exact or policy.direct_banned_prefixes:
            direct = direct_deps_from_manifest(crate_manifest)
            direct_bad = {
                dep
                for dep in direct
                if dep in policy.direct_banned_exact or dep.startswith(policy.direct_banned_prefixes)
            }
            if direct_bad:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: {pkg} Cargo.toml has forbidden direct dependencies: {sorted(direct_bad)}"
                )

        names = tree_fn(workspace_manifests[ws_key], pkg)
        if pkg not in names:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: expected {pkg} in its own cargo tree, got {sorted(names)}"
            )
        bad = {
            name
            for name in names
            if name in policy.banned_exact or name.startswith(policy.banned_prefixes)
        }
        if bad:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {pkg} has forbidden normal dependencies: {sorted(bad)}"
            )
        print(f"  OK: {pkg} normal deps clean ({len(names)} packages in tree)")

    print(f"  OK: all {len(discovered)} workspace crates verified against Guard 1 dependency policies")


def check_guard2_pure_sources(repo: pathlib.Path) -> None:
    checks: list[tuple[pathlib.Path, tuple[str, ...]]] = [
        (
            repo / "native/crates/workstation-domain/src",
            ("rusqlite", "tokio::", "use nsh_", "nsh_core", "std::process::Command", *SIDE_EFFECT_TOKENS),
        ),
        (
            repo / "native/crates/workstation-protocol/src",
            ("rusqlite", "tokio::", "use tokio", "use nsh_", "nsh_core", "std::process::Command", *SIDE_EFFECT_TOKENS),
        ),
        (
            repo / "native/crates/workstation-application/src",
            ("rusqlite", "tokio::", "use nsh_", "nsh_core", *SIDE_EFFECT_TOKENS),
        ),
        (
            repo / "native/crates/workstation-server/src",
            ("rusqlite", "Db::run"),
        ),
        (
            repo / "native/crates/git-cmd/src",
            (
                "rusqlite",
                "reqwest",
                "tokio::",
                "use tokio",
                "serde",
                "workstation_domain",
                "workstation_protocol",
                "workstation_application",
                "workstation_infrastructure",
                "workstation_server",
                "use nsh_",
                "nsh_core",
            ),
        ),
        (
            repo / "native/crates/tree-hash/src",
            (
                "rusqlite",
                "reqwest",
                "tokio::",
                "use tokio",
                "workstation_infrastructure",
                "workstation_server",
                "use nsh_",
                "nsh_core",
                "GitCommandProfile::commit",
                "GitCommandProfile::push",
            ),
        ),
        (
            repo / "native/crates/cmd-guard/src",
            (
                "rusqlite",
                "reqwest",
                "tokio::",
                "use tokio",
                "workstation_infrastructure",
                "workstation_server",
                "workstation_git_cmd",
                "use nsh_",
                "nsh_core",
                "std::process::Command",
            ),
        ),
        (
            repo / "native/crates/log-digest/src",
            (
                "rusqlite",
                "reqwest",
                "tokio::",
                "use tokio",
                "workstation_infrastructure",
                "workstation_server",
                "workstation_git_cmd",
                "use nsh_",
                "nsh_core",
                "std::process::Command",
            ),
        ),
        (
            repo / "apps/desktop/crates/workstation-desktop-core/src",
            ("rusqlite", "tokio::", "use nsh_", "nsh_core", "nsh_base", *SIDE_EFFECT_TOKENS),
        ),
        (
            repo / "apps/desktop/crates/workstation-ui-kit/src",
            (
                "rusqlite",
                "reqwest",
                "tokio::",
                "use tokio",
                "Store",
                "rpc::",
                "mod rpc",
                "crate::rpc",
                "workstation_domain",
                "workstation_protocol",
                "workstation_application",
                "workstation_infrastructure",
                "workstation_server",
                "workstation_desktop_core",
                "workstation_desktop",
                "nsh_js",
                "quickjs",
                "web_view(",
                *SIDE_EFFECT_TOKENS,
            ),
        ),
    ]
    scanned_files = 0
    for folder, needles in checks:
        if not folder.is_dir():
            raise SystemExit(f"ARCH_GUARD_FAIL: missing core folder {folder}")
        for file_path in sorted(folder.rglob("*.rs")):
            scanned_files += 1
            txt = file_path.read_text(encoding="utf-8")
            for needle in needles:
                if needle in txt:
                    raise SystemExit(
                        f"ARCH_GUARD_FAIL: {file_path.relative_to(repo)} contains forbidden token {needle!r}"
                    )
    legacy_git_cmd = repo / "native/crates/tree-hash/src/git_cmd.rs"
    if legacy_git_cmd.exists():
        raise SystemExit(
            "ARCH_GUARD_FAIL: native/crates/tree-hash/src/git_cmd.rs must not exist "
            "(Git hardening lives in workstation-git-cmd)"
        )

    for pure_log_file in (
        repo / "native/crates/log-digest/src/patterns.rs",
        repo / "native/crates/log-digest/src/accumulator.rs",
    ):
        if not pure_log_file.is_file():
            raise SystemExit(f"ARCH_GUARD_FAIL: missing expected log-digest pure module {pure_log_file}")
        if "std::fs::File" in pure_log_file.read_text(encoding="utf-8"):
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {pure_log_file.relative_to(repo)} contains forbidden token 'std::fs::File' "
                "(file I/O must stay in io.rs)"
            )

    print(
        f"  OK: domain/protocol/application/utilities/desktop-core/ui-kit ({len(checks)} crates, {scanned_files} files) "
        "satisfy purity & side-effect boundaries"
    )


def check_guard3_views(
    repo: pathlib.Path,
    baseline: dict[str, dict[str, int]],
    *,
    baseline_rel: str = "scripts/architecture-guard-baseline.json",
) -> None:
    views = repo / "apps/desktop/src/views"
    studio_view_dir = views / "workflow_studio"
    if not studio_view_dir.is_dir():
        raise SystemExit(f"ARCH_GUARD_FAIL: missing workflow_studio views dir {studio_view_dir}")
    studio_view_files = sorted(studio_view_dir.rglob("*.rs"))
    if not studio_view_files:
        raise SystemExit(f"ARCH_GUARD_FAIL: no .rs files found in {studio_view_dir}")
    pure_view_files = studio_view_files + [views / "studio_modals.rs"] + sorted((views / "studio_modals").rglob("*.rs"))
    pure_view_set = set(pure_view_files)

    for f in pure_view_files:
        rel = f.relative_to(views)
        txt = f.read_text(encoding="utf-8")
        for forbidden in (
            ".set(",
            ".update(",
            "compute_local_diff",
            "local_validate",
            "rpc_silent(",
            "plan_graph_mutation",
            "plan_apply_spec",
        ):
            if forbidden in txt:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: views/{rel} contains forbidden '{forbidden}' "
                    "(Views must dispatch Intent / read ViewModel only)"
                )
        if "banner.get().contains(" in txt:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: views/{rel} branches banner visibility on banner text contains()"
            )

    all_view_files = sorted(views.rglob("*.rs"))
    all_view_forbidden = (
        "compute_local_diff",
        "local_validate",
        "plan_graph_mutation",
        "plan_apply_spec",
        "rpc_silent(",
        "rpc(",
        "banner.get().contains(",
        "nsh_base::input",
        "rusqlite",
        "reqwest",
        "tokio::",
        "use tokio",
        "std::process::Command",
        "web_view(",
        "workstation_infrastructure",
        "workstation_server",
        "nsh_js",
        "quickjs",
    )
    business_signal_mutations = (
        "tasks.set(",
        "missions.set(",
        "gates.set(",
        "events.set(",
        "overview.set(",
        "workflow_nodes.set(",
        "tasks.update(",
        "missions.update(",
        "gates.update(",
        "events.update(",
        "overview.update(",
        "workflow_nodes.update(",
    )
    glyph_btn_re = re.compile(r'(?:k::btn_small|dyn_btn)\(\s*"([^"]*)"')
    readable_label_re = re.compile(r"[A-Za-z0-9\u4e00-\u9fff]")

    non_studio_counts: dict[str, int] = {}
    for f in all_view_files:
        rel = str(f.relative_to(views))
        txt = f.read_text(encoding="utf-8")
        for forbidden in all_view_forbidden:
            if forbidden in txt:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: views/{rel} contains forbidden '{forbidden}' "
                    "(Views must stay in the presentation layer)"
                )
        for forbidden in business_signal_mutations:
            if forbidden in txt:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: views/{rel} directly mutates business Signal '{forbidden}' "
                    "(route through Store/Intent)"
                )
        for m in glyph_btn_re.finditer(txt):
            label = m.group(1)
            if not readable_label_re.search(label):
                snippet = txt[m.start() : m.start() + 500]
                if ".accessibility_label(" not in snippet:
                    raise SystemExit(
                        f"ARCH_GUARD_FAIL: views/{rel} has glyph-only button {label!r} without .accessibility_label(...) "
                        "(use k::icon_button or provide an accessible label)"
                    )
        if f not in pure_view_set:
            count = txt.count(".set(") + txt.count(".update(")
            if count > 0:
                non_studio_counts[rel] = count

    ratchet_errors = evaluate_ratchet(
        non_studio_counts,
        baseline.get("guard3_view_signal_mutations", {}),
        section="guard3_view_signal_mutations",
        baseline_rel=baseline_rel,
        floor=0,
        unit="Signal mutations (.set/.update)",
    )
    if ratchet_errors:
        raise SystemExit("\n".join(ratchet_errors))

    non_studio_total = sum(non_studio_counts.values())
    non_studio_files_count = len(all_view_files) - len(pure_view_files)
    print(
        f"  OK: workflow_studio/ ({len(studio_view_files)} files) & studio_modals.rs pure MVI; "
        f"all {len(all_view_files)} desktop views clean of raw nsh_base::input, unlabeled glyph buttons, "
        f"and RPC/IO/domain/business-Signal mutations ({non_studio_files_count} non-studio views "
        f"ratcheted at {non_studio_total} Signal mutations)"
    )


def parse_rpc_arms_in_text(text: str, file_rel: str) -> list[RpcArm]:
    """Parse all string-literal RPC dispatch arms inside `match method { ... }` blocks."""
    raw_lines = text.splitlines()
    arms: list[RpcArm] = []

    idx = 0
    while idx < len(raw_lines):
        if raw_lines[idx].strip() != "match method {":
            idx += 1
            continue

        match_indent = len(raw_lines[idx]) - len(raw_lines[idx].lstrip())
        arm_indent = " " * (match_indent + 4)
        close_marker = (" " * match_indent) + "}"
        i = idx + 1

        while i < len(raw_lines):
            line = raw_lines[i]
            if line == close_marker:
                break

            if line.startswith(arm_indent) and not line.startswith(arm_indent + " "):
                stripped = line.lstrip()
                if stripped.startswith('"'):
                    start = i
                    header_lines = [line]
                    arrow_idx = i
                    while "=>" not in raw_lines[arrow_idx] and arrow_idx + 1 < len(raw_lines):
                        arrow_idx += 1
                        header_lines.append(raw_lines[arrow_idx])

                    header_text = "\n".join(header_lines)
                    if "=>" in header_text:
                        pattern_part, rest = header_text.split("=>", 1)
                        methods = tuple(re.findall(r'"([^"]+)"', pattern_part))
                        if methods:
                            rest_stripped = rest.strip()
                            if rest_stripped.endswith("{"):
                                end_marker = f"{arm_indent}}}"
                                j = arrow_idx + 1
                                while j < len(raw_lines) and raw_lines[j] not in (end_marker, f"{end_marker},"):
                                    j += 1
                                arm_slice = raw_lines[start:j]
                                i = j + 1
                            else:
                                j = arrow_idx + 1
                                while j < len(raw_lines) and not raw_lines[j - 1].rstrip().endswith(","):
                                    if raw_lines[j] == close_marker:
                                        break
                                    j += 1
                                arm_slice = raw_lines[start:j]
                                i = j

                            non_empty = [ln for ln in arm_slice if ln.strip()]
                            arms.append(
                                RpcArm(
                                    file_rel=file_rel,
                                    methods=methods,
                                    line_count=len(non_empty),
                                    body="\n".join(arm_slice),
                                )
                            )
                            continue
            i += 1
        idx = i + 1

    return arms


def _rs_files(path: pathlib.Path) -> list[pathlib.Path]:
    if path.is_dir():
        files = sorted(path.rglob("*.rs"))
        if not files:
            raise SystemExit(f"ARCH_GUARD_FAIL: no .rs files found in {path}")
        return files
    if not path.is_file():
        raise SystemExit(f"ARCH_GUARD_FAIL: missing guarded source {path}")
    return [path]


def _without_test_modules(source: str) -> str:
    """Skip only rustfmt-style test modules, never the rest of a mixed file."""
    return re.sub(r"(?ms)^#\[cfg\(test\)\]\s*mod \w+ \{\n.*?^\}$", "", source)


FILE_BUDGET_MAX_LINES = 500


def check_file_budgets(repo: pathlib.Path) -> None:
    """BUDGET-01: production .rs files under src/ stay <= 500 non-test-module lines."""
    src_roots = (
        sorted(repo.glob("native/crates/*/src"))
        + sorted(repo.glob("apps/desktop/crates/*/src"))
        + sorted(repo.glob("apps/desktop/src"))
    )
    for src_root in src_roots:
        if not src_root.is_dir():
            continue
        for f in sorted(src_root.rglob("*.rs")):
            if f.name == "tests.rs" or "tests" in f.relative_to(src_root).parts[:-1]:
                continue
            prod_txt = _without_test_modules(f.read_text(encoding="utf-8"))
            n = len(prod_txt.splitlines())
            if n > FILE_BUDGET_MAX_LINES:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: {f.relative_to(repo)} has {n} production lines "
                    f"(> {FILE_BUDGET_MAX_LINES} BUDGET-01 limit); split into cohesive submodules "
                    "(unit tests belong in tests.rs or #[cfg(test)] mod blocks)"
                )


def check_guard4_server(
    repo: pathlib.Path,
    baseline: dict[str, dict[str, int]],
    *,
    baseline_rel: str = "scripts/architecture-guard-baseline.json",
) -> None:
    srv = repo / "native/crates/workstation-server/src"

    workflow_sources = ["workflow.rs"]
    if (srv / "workflow").is_dir():
        workflow_sources.append("workflow")
    guarded_sources = ("server", *workflow_sources, "supervisor", "store")
    for rel in guarded_sources:
        for f in _rs_files(srv / rel):
            txt = f.read_text(encoding="utf-8")
            if '"task_done"' in txt:
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: {f.relative_to(srv)} hardcodes literal \"task_done\"; "
                    "all task_done events must use Store::append_task_done(TaskDonePayload)"
                )

    server_files = _rs_files(srv / "server")
    for f in server_files:
        txt = f.read_text(encoding="utf-8")
        if "append_event(" in txt:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {f.relative_to(srv)} must not call append_event directly "
                "(route via Store/AppService domain helpers)"
            )
        if "rusqlite" in txt:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {f.relative_to(srv)} must not reference rusqlite directly "
                "(RPC transport must delegate to Store/AppService)"
            )

    allowed_infra_files = {"app_runtime/mod.rs", "db.rs", "store/mod.rs"}
    non_server_append_event: dict[str, int] = {}
    server_dir = srv / "server"
    for f in sorted(srv.rglob("*.rs")):
        rel = str(f.relative_to(srv))
        txt = f.read_text(encoding="utf-8")
        if re.search(r"\bWeak\s*<\s*(?:\w+::)*AppState\s*>", txt):
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {rel} holds Weak<AppState> "
                "(inject the required dependencies instead of a reverse callback)"
            )
        if "workstation_infrastructure" in txt and rel not in allowed_infra_files:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {rel} imports workstation_infrastructure directly "
                f"(only {sorted(allowed_infra_files)} may wire infrastructure adapters)"
            )
        if not f.is_relative_to(server_dir):
            ae_count = txt.count("append_event(")
            if ae_count > 0:
                non_server_append_event[rel] = ae_count

    ae_errors = evaluate_ratchet(
        non_server_append_event,
        baseline.get("guard4_non_server_append_event", {}),
        section="guard4_non_server_append_event",
        baseline_rel=baseline_rel,
        floor=0,
        unit="append_event() calls",
    )
    if ae_errors:
        raise SystemExit("\n".join(ae_errors))

    if (srv / "mobile").exists() or (srv / "mobile.rs").exists():
        raise SystemExit(
            "ARCH_GUARD_FAIL: workstation-server/src/mobile* must not exist "
            "(mobile adapters belong in workstation-infrastructure/src/mobile/)"
        )

    policy_rs = srv / "policy.rs"
    if policy_rs.is_file():
        policy_txt = policy_rs.read_text(encoding="utf-8")
        policy_lines = [ln for ln in policy_txt.splitlines() if ln.strip()]
        if len(policy_lines) > 5 or "fn " in policy_txt or "workstation_cmd_guard" in policy_txt:
            raise SystemExit(
                "ARCH_GUARD_FAIL: workstation-server/src/policy.rs must stay a thin re-export "
                "of workstation_application::policy"
            )

    allowed_libc_kill_files = {"drivers/mod.rs", "verify/runner.rs"}
    for f in sorted(srv.rglob("*.rs")):
        rel = str(f.relative_to(srv))
        prod_txt = _without_test_modules(f.read_text(encoding="utf-8"))
        if (
            "libc::kill" in prod_txt
            and rel not in allowed_libc_kill_files
            and f.name != "tests.rs"
            and "tests" not in f.relative_to(srv).parts[:-1]
        ):
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {rel} calls libc::kill directly in production code "
                "(process-group teardown for mobile belongs in workstation-infrastructure)"
            )
        if (
            f.name != "tests.rs"
            and "tests" not in f.relative_to(srv).parts[:-1]
            and re.search(r'Command::new\(\s*"git"\s*\)', prod_txt)
        ):
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {rel} spawns git via Command::new(\"git\") in production code "
                "(build git subprocesses through workstation-git-cmd HardenedGitCommand)"
            )

    for mobile_cli_rel in guarded_sources:
        for f in _rs_files(srv / mobile_cli_rel):
            prod_txt = _without_test_modules(f.read_text(encoding="utf-8"))
            for forbidden in ("uiautomator", "baguette", "simctl"):
                if forbidden in prod_txt:
                    raise SystemExit(
                        f"ARCH_GUARD_FAIL: {f.relative_to(srv)} contains mobile CLI adapter token {forbidden!r} "
                        "(delegate via app_runtime -> workstation-infrastructure)"
                    )

    all_arms: list[RpcArm] = []
    for f in server_files:
        rel = str(f.relative_to(srv))
        all_arms.extend(parse_rpc_arms_in_text(f.read_text(encoding="utf-8"), rel))

    if len(all_arms) < 60:
        raise SystemExit(
            f"ARCH_GUARD_FAIL: expected at least 60 RPC arms across server/, found {len(all_arms)}"
        )

    arms_by_method: dict[str, list[RpcArm]] = {}
    actual_arm_lines: dict[str, int] = {}
    for arm in all_arms:
        if arm.key in actual_arm_lines:
            raise SystemExit(f"ARCH_GUARD_FAIL: duplicate RPC arm key {arm.key!r}")
        actual_arm_lines[arm.key] = arm.line_count
        for method_name in arm.methods:
            arms_by_method.setdefault(method_name, []).append(arm)

    for delegated_arm in (
        "workflow.applySpec",
        "workflow.mutate",
        "workflow.diff",
        "workflow.saveLayout",
        "workflow.getVersion",
        "workstation.launch",
    ):
        matches = arms_by_method.get(delegated_arm, [])
        if len(matches) != 1:
            raise SystemExit(
                f"ARCH_GUARD_FAIL: expected exactly 1 RPC arm for '{delegated_arm}' under server/, found {len(matches)}"
            )
        arm = matches[0]
        if (
            "app_runtime" not in arm.body
            and "state.supervisor." not in arm.body
            and "handle_workstation_launch" not in arm.body
        ):
            raise SystemExit(
                f"ARCH_GUARD_FAIL: {arm.file_rel} RPC arm '{delegated_arm}' does not delegate to Supervisor/Application service"
            )

    arm_ratchet_errors = evaluate_ratchet(
        actual_arm_lines,
        baseline.get("guard4_oversized_rpc_arms", {}),
        section="guard4_oversized_rpc_arms",
        baseline_rel=baseline_rel,
        floor=RPC_ARM_MAX_LINES,
        unit="lines",
    )
    if arm_ratchet_errors:
        raise SystemExit("\n".join(arm_ratchet_errors))

    # Offloaded orchestration & store modules must not re-introduce direct rusqlite usage
    for pure_rel in ("supervisor", *workflow_sources, "store/events.rs", "store/checkpoints.rs", "store/policy_rules.rs"):
        for pure_file in _rs_files(srv / pure_rel):
            if "rusqlite" in pure_file.read_text(encoding="utf-8"):
                raise SystemExit(
                    f"ARCH_GUARD_FAIL: {pure_file.relative_to(srv)} must not reference rusqlite directly "
                    "(SQL offloaded to workstation-infrastructure / Store)"
                )

    store_mod = srv / "store/mod.rs"
    if not store_mod.is_file():
        raise SystemExit(f"ARCH_GUARD_FAIL: missing {store_mod}")
    store_txt = store_mod.read_text(encoding="utf-8")
    if "pub(crate) fn map_anyhow_err" not in store_txt:
        raise SystemExit("ARCH_GUARD_FAIL: map_anyhow_err unexpectedly moved from store/mod.rs")
    if "downcast_ref::<workstation_domain::DomainError>()" not in store_txt:
        raise SystemExit(
            "ARCH_GUARD_FAIL: map_anyhow_err must downcast typed DomainError before legacy string fallback"
        )

    types_txt = (srv / "types.rs").read_text(encoding="utf-8")
    if "retryable = true;" not in types_txt or "pub fn internal(" not in types_txt:
        raise SystemExit("ARCH_GUARD_FAIL: RpcError::transient explicit retryable constructor missing")
    internal_pos = types_txt.index("pub fn internal(")
    internal_body = types_txt[internal_pos : types_txt.index("}", internal_pos)]
    if "retryable = true" in internal_body:
        raise SystemExit("ARCH_GUARD_FAIL: RpcError::internal must default retryable=false")

    # Desktop Reducer state machine wiring
    ws_dir = repo / "apps/desktop/src/state/workflow_studio"
    if not ws_dir.is_dir():
        raise SystemExit(f"ARCH_GUARD_FAIL: missing desktop workflow_studio state dir {ws_dir}")
    ws_files = sorted(ws_dir.rglob("*.rs"))
    if not ws_files:
        raise SystemExit(f"ARCH_GUARD_FAIL: no .rs files found in {ws_dir}")
    ws = "\n".join(f.read_text(encoding="utf-8") for f in ws_files)
    for needle in ("StudioIntent::SaveDraft", "StudioIntent::Apply", "StudioEvent::Intent(StudioIntent::SaveLayout)"):
        if needle not in ws:
            raise SystemExit(f"ARCH_GUARD_FAIL: desktop Studio state not wired through Reducer intent {needle}")
    core_reducer_rs = repo / "apps/desktop/crates/workstation-desktop-core/src/reducer.rs"
    core_reducer_parts = [core_reducer_rs.read_text(encoding="utf-8")] if core_reducer_rs.is_file() else []
    core_reducer_dir = repo / "apps/desktop/crates/workstation-desktop-core/src/reducer"
    if core_reducer_dir.is_dir():
        core_reducer_parts.extend(f.read_text(encoding="utf-8") for f in sorted(core_reducer_dir.rglob("*.rs")))
    core_reducer = "\n".join(core_reducer_parts)
    if "merge3_specs_with_resolutions" not in core_reducer or "sent_local_rev" not in core_reducer:
        raise SystemExit(
            "ARCH_GUARD_FAIL: workstation-desktop-core reducer must perform merge3 and sent_local_rev checks"
        )

    oversized_count = len(baseline.get("guard4_oversized_rpc_arms", {}))
    thin_count = len(all_arms) - oversized_count
    total_non_server_ae = sum(non_server_append_event.values())
    print(
        f"  OK: {len(all_arms)} server RPC arms covered ({thin_count} thin <= {RPC_ARM_MAX_LINES} lines, "
        f"{oversized_count} ratcheted), {total_non_server_ae} non-server append_event() calls ratcheted "
        f"across {len(non_server_append_event)} files, zero rusqlite in server/supervisor/workflow/offloaded store, "
        "workstation_infrastructure isolated, zero literal task_done, DomainError downcast, "
        "retryable=false default, Reducer save/apply/merge wiring"
    )
    check_file_budgets(repo)
    print("  OK: BUDGET-01 all src/ production .rs files <= 500 non-test lines")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Workstation architecture guard runner (Guards 1-4)")
    parser.add_argument("--repo", required=True, type=pathlib.Path, help="Repository root path")
    parser.add_argument(
        "--baseline",
        type=pathlib.Path,
        default=None,
        help="Path to ratchet baseline JSON (defaults to <repo>/scripts/architecture-guard-baseline.json)",
    )
    parser.add_argument("--guard", required=True, choices=("1", "2", "3", "4"), help="Guard number to run")
    args = parser.parse_args(argv)

    repo = args.repo.resolve()
    baseline_path = args.baseline.resolve() if args.baseline else (repo / "scripts/architecture-guard-baseline.json")
    try:
        baseline_rel = str(baseline_path.relative_to(repo))
    except ValueError:
        baseline_rel = str(baseline_path)

    if args.guard == "1":
        check_guard1_dependencies(repo)
    elif args.guard == "2":
        check_guard2_pure_sources(repo)
    elif args.guard == "3":
        check_guard3_views(repo, load_baseline(baseline_path), baseline_rel=baseline_rel)
    elif args.guard == "4":
        check_guard4_server(repo, load_baseline(baseline_path), baseline_rel=baseline_rel)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
