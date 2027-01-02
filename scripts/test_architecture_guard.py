"""Unit tests for scripts/architecture_guard.py parser, boundary, and ratchet logic."""

from __future__ import annotations

import contextlib
import io
import pathlib
import tempfile
import unittest

import architecture_guard as ag


def _write(path: pathlib.Path, content: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def _make_minimal_workspaces(root: pathlib.Path, extra_native_crate: str | None = None) -> None:
    _write(
        root / "native/Cargo.toml",
        '[workspace]\nresolver = "2"\nmembers = ["crates/*"]\n',
    )
    native_crates = [
        ("cmd-guard", "workstation-cmd-guard"),
        ("git-cmd", "workstation-git-cmd"),
        ("log-digest", "workstation-log-digest"),
        ("tree-hash", "workstation-tree-hash"),
        ("workstation-application", "workstation-application"),
        ("workstation-domain", "workstation-domain"),
        ("workstation-infrastructure", "workstation-infrastructure"),
        ("workstation-protocol", "workstation-protocol"),
        ("workstation-server", "workstation-server"),
    ]
    if extra_native_crate is not None:
        native_crates.append((extra_native_crate, extra_native_crate))
    for folder, name in native_crates:
        _write(
            root / f"native/crates/{folder}/Cargo.toml",
            f'[package]\nname = "{name}"\nversion = "0.1.0"\n',
        )

    _write(
        root / "apps/desktop/Cargo.toml",
        '[package]\nname = "workstation-desktop"\nversion = "0.1.0"\n\n[workspace]\nmembers = [".", "crates/*"]\n',
    )
    for folder, name in (
        ("workstation-desktop-core", "workstation-desktop-core"),
        ("workstation-ui-kit", "workstation-ui-kit"),
    ):
        _write(
            root / f"apps/desktop/crates/{folder}/Cargo.toml",
            f'[package]\nname = "{name}"\nversion = "0.1.0"\n',
        )


def _make_minimal_pure_crates(root: pathlib.Path) -> None:
    for rel in (
        "native/crates/workstation-domain/src/lib.rs",
        "native/crates/workstation-protocol/src/lib.rs",
        "native/crates/workstation-application/src/lib.rs",
        "native/crates/workstation-server/src/lib.rs",
        "native/crates/git-cmd/src/lib.rs",
        "native/crates/tree-hash/src/lib.rs",
        "native/crates/cmd-guard/src/lib.rs",
        "native/crates/log-digest/src/lib.rs",
        "native/crates/log-digest/src/patterns.rs",
        "native/crates/log-digest/src/accumulator.rs",
        "apps/desktop/crates/workstation-desktop-core/src/lib.rs",
        "apps/desktop/crates/workstation-ui-kit/src/lib.rs",
    ):
        _write(root / rel, "pub fn clean() {}\n")


def _make_minimal_views(root: pathlib.Path) -> None:
    _write(root / "apps/desktop/src/views/workflow_studio/mod.rs", "pub fn view() {}\n")
    _write(root / "apps/desktop/src/views/studio_modals.rs", "pub fn modal() {}\n")
    _write(root / "apps/desktop/src/views/modals.rs", "pub fn legacy(s: &S) { s.set(1); s.update(|v| *v += 1); }\n")
    _write(root / "apps/desktop/src/views/mod.rs", "pub mod modals;\n")


def _make_minimal_server(
    root: pathlib.Path,
    *,
    oversized_body_lines: int = 22,
    extra_arm: str = "",
    workflow_append_events: int = 2,
) -> None:
    srv = root / "native/crates/workstation-server/src"
    delegated_arms = []
    for name in (
        "workflow.applySpec",
        "workflow.mutate",
        "workflow.diff",
        "workflow.saveLayout",
        "workflow.getVersion",
    ):
        delegated_arms.append(f'        "{name}" => {{\n            app_runtime::call(params)\n        }}')
    delegated_arms.append('        "workstation.launch" => {\n            handle_workstation_launch(params)\n        }')
    for idx in range(54):
        delegated_arms.append(f'        "stub.m{idx}" => Ok(json!({{}})),')

    _write(
        srv / "server/workflow.rs",
        "pub fn dispatch(method: &str) {\n    match method {\n"
        + "\n".join(delegated_arms)
        + "\n        _ => unreachable!(),\n    }\n}\n",
    )

    body_stmts = "\n".join(f"            let _v{i} = {i};" for i in range(oversized_body_lines - 1))
    _write(
        srv / "server/mod.rs",
        "pub fn dispatch(method: &str) {\n"
        "    match method {\n"
        '        "bridge.subscribe" => {\n'
        f"{body_stmts}\n"
        "        }\n"
        '        "bridge.unsubscribe" | "unsubscribe" => {\n'
        "            Ok(())\n"
        "        }\n"
        f"{extra_arm}"
        "        _ => unreachable!(),\n"
        "    }\n"
        "}\n",
    )

    ae_calls = "\n".join("    store.append_event(ev);" for _ in range(workflow_append_events))
    _write(srv / "workflow.rs", f"pub fn run() {{\n{ae_calls}\n}}\n")
    _write(srv / "supervisor/mod.rs", "pub fn sup() {}\n")
    _write(
        srv / "store/mod.rs",
        "pub(crate) fn map_anyhow_err() { err.downcast_ref::<workstation_domain::DomainError>(); }\n",
    )
    _write(srv / "store/events.rs", "pub fn ev() {}\n")
    _write(srv / "store/checkpoints.rs", "pub fn cp() {}\n")
    _write(srv / "store/policy_rules.rs", "pub fn pr() {}\n")
    _write(
        srv / "types.rs",
        "impl RpcError {\n"
        "    pub fn transient() { e.retryable = true; }\n"
        "    pub fn internal() { e.retryable = false; }\n"
        "}\n",
    )
    _write(
        root / "apps/desktop/src/state/workflow_studio/mod.rs",
        "const _A: &str = \"StudioIntent::SaveDraft StudioIntent::Apply StudioEvent::Intent(StudioIntent::SaveLayout)\";\n",
    )
    _write(
        root / "apps/desktop/crates/workstation-desktop-core/src/reducer.rs",
        "pub fn reduce() { merge3_specs_with_resolutions(); sent_local_rev; }\n",
    )


class ArchitectureGuardTests(unittest.TestCase):
    def setUp(self) -> None:
        self.enterContext(contextlib.redirect_stdout(io.StringIO()))

    def test_parse_cargo_tree_names(self) -> None:
        sample = """
workstation-domain v0.1.0 (/app/Workstation/native/crates/workstation-domain)
├── serde v1.0.230
│   └── serde_derive v1.0.230 (proc-macro)
└── serde_json v1.0.157 (*)

not-a-crate-line
"""
        self.assertEqual(
            ag.parse_cargo_tree_names(sample),
            {"workstation-domain", "serde", "serde_derive", "serde_json"},
        )

    def test_guard1_passes_clean_workspace_and_rejects_unregistered_crate(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_workspaces(root)
            ag.check_guard1_dependencies(
                root,
                tree_fn=lambda _m, pkg: {pkg} if pkg == "workstation-git-cmd" else {pkg, "serde"},
            )

        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_workspaces(root, extra_native_crate="workstation-mystery")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard1_dependencies(root, tree_fn=lambda _m, pkg: {pkg})
            self.assertIn("workstation-mystery", str(ctx.exception))

    def test_guard1_enforces_git_cmd_std_only(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_workspaces(root)
            # Transitive dependency rejected
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard1_dependencies(
                    root,
                    tree_fn=lambda _m, pkg: {pkg, "serde"} if pkg == "workstation-git-cmd" else {pkg},
                )
            self.assertIn("workstation-git-cmd", str(ctx.exception))

            # Direct dependency in Cargo.toml rejected
            _write(
                root / "native/crates/git-cmd/Cargo.toml",
                '[package]\nname = "workstation-git-cmd"\nversion = "0.1.0"\n\n[dependencies]\nserde = "1"\n',
            )
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard1_dependencies(root, tree_fn=lambda _m, pkg: {pkg})
            self.assertIn("std-only", str(ctx.exception))

    def test_guard1_rejects_forbidden_deps_on_all_five_newly_guarded_crates(self) -> None:
        cases = [
            ("workstation-cmd-guard", "tokio"),
            ("workstation-log-digest", "rusqlite"),
            ("workstation-tree-hash", "workstation-domain"),
            ("workstation-server", "workstation-desktop"),
            ("workstation-desktop", "workstation-server"),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_workspaces(root)
            for target_crate, forbidden_dep in cases:
                with self.subTest(crate=target_crate, dep=forbidden_dep):
                    def fake_tree(_manifest: pathlib.Path, pkg: str, tc: str = target_crate, fd: str = forbidden_dep) -> set[str]:
                        return {pkg, fd} if pkg == tc else {pkg}

                    with self.assertRaises(SystemExit) as ctx:
                        ag.check_guard1_dependencies(root, tree_fn=fake_tree)
                    self.assertIn(target_crate, str(ctx.exception))
                    self.assertIn(forbidden_dep, str(ctx.exception))

    def test_guard2_rejects_side_effects_in_all_five_pure_crates(self) -> None:
        pure_files = [
            "native/crates/workstation-domain/src/lib.rs",
            "native/crates/workstation-protocol/src/lib.rs",
            "native/crates/workstation-application/src/lib.rs",
            "apps/desktop/crates/workstation-desktop-core/src/lib.rs",
            "apps/desktop/crates/workstation-ui-kit/src/lib.rs",
        ]
        for rel in pure_files:
            for token in ("std::fs", "std::env", "SystemTime::now"):
                with self.subTest(file=rel, token=token), tempfile.TemporaryDirectory() as tmp:
                    root = pathlib.Path(tmp)
                    _make_minimal_pure_crates(root)
                    ag.check_guard2_pure_sources(root)
                    _write(root / rel, f"pub fn bad() {{ let _ = {token}; }}\n")
                    with self.assertRaises(SystemExit) as ctx:
                        ag.check_guard2_pure_sources(root)
                    self.assertIn(token, str(ctx.exception))

    def test_guard2_enforces_utility_crate_boundaries(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_pure_crates(root)
            _write(root / "native/crates/tree-hash/src/git_cmd.rs", "// forbidden\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard2_pure_sources(root)
            self.assertIn("git_cmd.rs", str(ctx.exception))

        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_pure_crates(root)
            _write(root / "native/crates/log-digest/src/patterns.rs", "fn bad() { let _ = std::fs::File::open(\"x\"); }\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard2_pure_sources(root)
            self.assertIn("std::fs::File", str(ctx.exception))

        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_pure_crates(root)
            _write(root / "native/crates/cmd-guard/src/lib.rs", "fn bad() { let _ = std::process::Command::new(\"sh\"); }\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard2_pure_sources(root)
            self.assertIn("std::process::Command", str(ctx.exception))

    def test_guard3_ratchet_regression_and_tightening(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_views(root)
            baseline = {"guard3_view_signal_mutations": {"modals.rs": 2}}
            ag.check_guard3_views(root, baseline)

            # Regression: +1 mutation in baselined view
            _write(
                root / "apps/desktop/src/views/modals.rs",
                "pub fn legacy(s: &S) { s.set(1); s.update(|v| *v += 1); s.set(2); }\n",
            )
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard3_views(root, baseline)
            self.assertIn("regressed to 3", str(ctx.exception))

            # Tightening prompt: -1 mutation in baselined view
            _write(
                root / "apps/desktop/src/views/modals.rs",
                "pub fn legacy(s: &S) { s.set(1); }\n",
            )
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard3_views(root, baseline)
            self.assertIn("lower 'modals.rs' to 1", str(ctx.exception))

            # Unbaselined non-studio view adding .set(
            _write(
                root / "apps/desktop/src/views/modals.rs",
                "pub fn legacy(s: &S) { s.set(1); s.update(|v| *v += 1); }\n",
            )
            _write(root / "apps/desktop/src/views/mod.rs", "pub fn oops(s: &S) { s.set(1); }\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard3_views(root, baseline)
            self.assertIn("mod.rs", str(ctx.exception))

            # Raw nsh_base::input is rejected in views
            _write(root / "apps/desktop/src/views/mod.rs", "pub fn bad_input() { nsh_base::input(); }\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard3_views(root, baseline)
            self.assertIn("nsh_base::input", str(ctx.exception))

            # Glyph-only button without .accessibility_label(...) is rejected, with it passes
            _write(root / "apps/desktop/src/views/mod.rs", 'pub fn bad_btn() { k::btn_small("+"); }\n')
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard3_views(root, baseline)
            self.assertIn("glyph-only button", str(ctx.exception))

            _write(
                root / "apps/desktop/src/views/mod.rs",
                'pub fn ok_btn() { k::btn_small("+").accessibility_label("Add"); }\n',
            )
            ag.check_guard3_views(root, baseline)

    def test_studio_modal_children_inherit_presenter_checks(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_views(root)
            _write(root / "apps/desktop/src/views/studio_modals/child.rs", 'fn view() { banner.get().contains("x"); }')
            with self.assertRaisesRegex(SystemExit, "branches banner visibility"):
                ag.check_guard3_views(root, {"guard3_view_signal_mutations": {"modals.rs": 2}})

    def test_parse_rpc_arms_handles_single_and_multi_pattern_arms(self) -> None:
        sample = """
fn dispatch(method: &str) {
    match method {
        "a.one" => Ok(1),
        "b.one" | "b.two" => {
            let x = 1;
            Ok(x)
        }
        "c.one"
        | "c.two"
        | "c.three" => {
            Ok(3)
        }
        "d.multiline" => Ok(
            4
        ),
        _ => Err(()),
    }
}
"""
        arms = ag.parse_rpc_arms_in_text(sample, "server/sample.rs")
        self.assertEqual(len(arms), 4)
        self.assertEqual(arms[0].key, "server/sample.rs::a.one")
        self.assertEqual(arms[0].line_count, 1)
        self.assertEqual(arms[1].key, "server/sample.rs::b.one | b.two")
        self.assertEqual(arms[1].line_count, 3)
        self.assertEqual(arms[2].key, "server/sample.rs::c.one | c.two | c.three")
        self.assertEqual(arms[2].line_count, 4)
        self.assertEqual(arms[3].key, "server/sample.rs::d.multiline")
        self.assertEqual(arms[3].line_count, 3)

    def test_evaluate_ratchet_regression_tightening_and_stale(self) -> None:
        # Regression
        errs = ag.evaluate_ratchet(
            {"a": 5},
            {"a": 4},
            section="sec",
            baseline_rel="baseline.json",
            floor=0,
        )
        self.assertEqual(len(errs), 1)
        self.assertIn("regressed", errs[0])

        # Tightening while still > floor
        errs = ag.evaluate_ratchet(
            {"a": 3},
            {"a": 4},
            section="sec",
            baseline_rel="baseline.json",
            floor=0,
        )
        self.assertEqual(len(errs), 1)
        self.assertIn("lower 'a' to 3", errs[0])

        # Tightening down to <= floor
        errs = ag.evaluate_ratchet(
            {"a": 18},
            {"a": 21},
            section="sec",
            baseline_rel="baseline.json",
            floor=18,
        )
        self.assertEqual(len(errs), 1)
        self.assertIn("remove 'a'", errs[0])

        # Stale entry
        errs = ag.evaluate_ratchet(
            {},
            {"gone": 2},
            section="sec",
            baseline_rel="baseline.json",
            floor=0,
        )
        self.assertEqual(len(errs), 1)
        self.assertIn("stale baseline entry 'gone'", errs[0])

    def test_guard4_server_arm_and_append_event_ratchets(self) -> None:
        baseline = {
            "guard4_oversized_rpc_arms": {"server/mod.rs::bridge.subscribe": 22},
            "guard4_non_server_append_event": {"workflow.rs": 2},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_server(root, oversized_body_lines=22, workflow_append_events=2)
            ag.check_guard4_server(root, baseline)

            # Growing oversized arm by 1 line fails
            _make_minimal_server(root, oversized_body_lines=23, workflow_append_events=2)
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("regressed to 23 lines", str(ctx.exception))

            # Shrinking oversized arm prompts tightening
            _make_minimal_server(root, oversized_body_lines=20, workflow_append_events=2)
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("lower 'server/mod.rs::bridge.subscribe' to 20", str(ctx.exception))

            # Adding a new >18 line arm fails
            big_arm_lines = "\n".join(f"            let _x{i} = {i};" for i in range(19))
            extra_arm = f'        "bridge.big" => {{\n{big_arm_lines}\n        }}\n'
            _make_minimal_server(root, oversized_body_lines=22, extra_arm=extra_arm, workflow_append_events=2)
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("server/mod.rs::bridge.big", str(ctx.exception))

            # Adding an append_event( call outside server/ fails
            _make_minimal_server(root, oversized_body_lines=22, workflow_append_events=3)
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("regressed to 3 append_event() calls", str(ctx.exception))

            # Reducing append_event( outside server/ prompts tightening
            _make_minimal_server(root, oversized_body_lines=22, workflow_append_events=1)
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("lower 'workflow.rs' to 1", str(ctx.exception))

    def test_budget01_enforces_500_production_lines_and_exempts_tests(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            src = root / "native/crates/example/src"
            _write(src / "ok.rs", "fn ok() {}\n" + "\n".join(f"// line {i}" for i in range(498)) + "\n")
            _write(src / "tests.rs", "\n".join(f"fn t{i}() {{}}" for i in range(600)) + "\n")
            _write(src / "tests/nested.rs", "\n".join(f"fn t{i}() {{}}" for i in range(600)) + "\n")
            _write(
                src / "with_tests.rs",
                "\n".join(f"fn ok{i}() {{}}" for i in range(300))
                + "\n#[cfg(test)]\nmod tests {\n"
                + "\n".join(f"    fn t{i}() {{}}" for i in range(600))
                + "\n}\n",
            )
            ag.check_file_budgets(root)

            _write(src / "too_big.rs", "\n".join(f"fn f{i}() {{}}" for i in range(501)) + "\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_file_budgets(root)
            self.assertIn("BUDGET-01", str(ctx.exception))

    def test_guard4_rejects_raw_git_spawn_outside_tests(self) -> None:
        baseline = {
            "guard4_oversized_rpc_arms": {"server/mod.rs::bridge.subscribe": 22},
            "guard4_non_server_append_event": {"workflow.rs": 2},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_server(root, oversized_body_lines=22, workflow_append_events=2)
            srv = root / "native/crates/workstation-server/src"
            ag.check_guard4_server(root, baseline)

            _write(
                srv / "gitops/tests.rs",
                'fn t() { let _ = Command::new("git"); }\n',
            )
            _write(
                srv / "supervisor/mixed.rs",
                'pub fn ok() {}\n#[cfg(test)]\nmod tests {\n    fn t() { let _ = tokio::process::Command::new("git"); }\n}\n',
            )
            ag.check_guard4_server(root, baseline)

            _write(
                srv / "supervisor/mixed.rs",
                'pub fn bad() { let _ = Command::new( "git" ); }\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\n',
            )
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn('Command::new("git")', str(ctx.exception))

    def test_workstation_server_rusqlite_and_db_run_guards(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_workspaces(root)
            _write(
                root / "native/crates/workstation-server/Cargo.toml",
                '[package]\nname = "workstation-server"\nversion = "0.1.0"\n\n[dependencies]\nrusqlite = "0.32"\n',
            )
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard1_dependencies(root, tree_fn=lambda _m, pkg: {pkg})
            self.assertIn("workstation-server", str(ctx.exception))
            self.assertIn("rusqlite", str(ctx.exception))

        for token in ("rusqlite", "Db::run"):
            with self.subTest(token=token), tempfile.TemporaryDirectory() as tmp:
                root = pathlib.Path(tmp)
                _make_minimal_pure_crates(root)
                _write(
                    root / "native/crates/workstation-server/src/lib.rs",
                    f"pub fn bad() {{ let _ = {token}; }}\n",
                )
                with self.assertRaises(SystemExit) as ctx:
                    ag.check_guard2_pure_sources(root)
                self.assertIn(token, str(ctx.exception))

    def test_guard4_follows_split_modules_and_resumes_after_test_items(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_server(root, oversized_body_lines=22, workflow_append_events=2)
            baseline = {
                "guard4_oversized_rpc_arms": {"server/mod.rs::bridge.subscribe": 22},
                "guard4_non_server_append_event": {"workflow.rs": 2},
            }
            child = root / "native/crates/workstation-server/src/workflow/handlers/nested.rs"
            prefix = """#[cfg(test)]
mod tests {
    fn probe() { libc::kill(1, 0); }
}
#[cfg(test)]
fn helper() {}
"""
            _write(child, prefix)
            ag.check_guard4_server(root, baseline)
            for token, reason in [
                ('"task_done"', "hardcodes literal"),
                ("rusqlite::Connection", "rusqlite"),
                ("libc::kill(1, 0)", "libc::kill"),
                ('"simctl"', "simctl"),
                ("std::sync::Weak<crate::AppState>", "reverse callback"),
            ]:
                with self.subTest(token=token):
                    _write(child, prefix + "fn production() { let _ = " + token + "; }")
                    with self.assertRaisesRegex(SystemExit, reason):
                        ag.check_guard4_server(root, baseline)

    def test_guard4_enforces_mobile_and_policy_extraction_boundaries(self) -> None:
        baseline = {
            "guard4_oversized_rpc_arms": {"server/mod.rs::bridge.subscribe": 22},
            "guard4_non_server_append_event": {"workflow.rs": 2},
        }
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            _make_minimal_server(root, oversized_body_lines=22, workflow_append_events=2)
            srv = root / "native/crates/workstation-server/src"
            _write(srv / "policy.rs", "pub use workstation_application::policy::*;\n")
            ag.check_guard4_server(root, baseline)

            # Re-introducing policy logic in policy.rs fails
            _write(srv / "policy.rs", "pub fn evaluate() {}\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("policy.rs must stay a thin re-export", str(ctx.exception))
            _write(srv / "policy.rs", "pub use workstation_application::policy::*;\n")

            # Re-introducing mobile/ under workstation-server fails
            _write(srv / "mobile/mod.rs", "pub fn run() {}\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("mobile* must not exist", str(ctx.exception))
            (srv / "mobile/mod.rs").unlink()
            (srv / "mobile").rmdir()

            # Direct libc::kill outside drivers/mod.rs / verify/runner.rs fails
            _write(srv / "extra.rs", "pub fn kill_it() { unsafe { libc::kill(1, 9); } }\n")
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("libc::kill", str(ctx.exception))
            (srv / "extra.rs").unlink()

            # Mobile CLI token in supervisor/ fails
            _write(srv / "supervisor/mod.rs", 'pub fn bad() { let _ = "simctl"; }\n')
            with self.assertRaises(SystemExit) as ctx:
                ag.check_guard4_server(root, baseline)
            self.assertIn("simctl", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
