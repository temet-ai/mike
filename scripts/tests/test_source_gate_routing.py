"""Offline source contract checks, not GitHub's hosted workflow validation."""
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parents[2]
WORKFLOWS = ROOT / ".github/workflows"
GATES = ("rust-quality", "storybook", "e2e")


def block(text, key, indent=0):
    """Read our deliberately simple block-style workflow mapping sections."""
    prefix = " " * indent
    match = re.search(rf"^{prefix}{re.escape(key)}:\s*\n", text, re.M)
    if match is None:
        raise AssertionError(f"missing {key} mapping")
    lines = []
    for line in text[match.end():].splitlines():
        if line.strip() and not line.lstrip().startswith("#"):
            if len(line) - len(line.lstrip()) <= indent:
                break
        lines.append(line)
    return "\n".join(lines)


class SourceGateRoutingTests(unittest.TestCase):
    def test_each_gate_has_its_manual_and_reusable_routes_and_only_fast_gates_run_on_push(self):
        for name in GATES:
            with self.subTest(workflow=name):
                text = (WORKFLOWS / f"{name}.yml").read_text()
                events = block(text, "on")
                self.assertEqual(block(events, "workflow_dispatch", 2).strip(), "")
                self.assertEqual(block(events, "workflow_call", 2).strip(), "")
                if name == "e2e":
                    self.assertNotIn("pull_request:", events)
                    self.assertNotIn("push:", events)
                else:
                    self.assertIn("    paths:", block(events, "pull_request", 2))
                    push = block(events, "push", 2)
                    self.assertIn("branches: [main]", push)
                    self.assertIn("paths:", push)
                    self.assertNotIn("docs/", push)
                self.assertNotIn("continue-on-error:", text)
                self.assertEqual(block(text, "permissions").strip(), "contents: read")
                # Direct and called workflows must not cancel each other.
                self.assertIn("${{ github.workflow }}-${{ github.ref }}", text)
                self.assertNotRegex(text, r"(?m)^\s+ref:")

    def test_rust_lint_and_every_test_run_on_each_event(self):
        jobs = block((WORKFLOWS / "rust-quality.yml").read_text(), "jobs")
        for job in ("lint", "tests"):
            self.assertNotRegex(block(jobs, job, 2), r"(?m)^    if:")
        tests = block(jobs, "tests", 2)
        # Between them the four jobs name every test of every crate.
        self.assertIn("tests: --workspace --exclude mike --exclude mike-mcp\n", tests)
        self.assertIn("tests: -p mike -p mike-mcp --lib --bins\n", tests)
        for half in ("1/2", "2/2"):
            self.assertIn(f"tests: -p mike -p mike-mcp --test * --partition count:{half}\n", tests)
        self.assertIn("cargo nextest run ${{ matrix.tests }} --profile ci\n", tests)
        self.assertIn("cargo check --workspace --bins", block(jobs, "lint", 2))

    def test_only_main_saves_the_dependency_cache(self):
        setup = (ROOT / ".github/actions/rust-setup/action.yml").read_text()
        self.assertIn("save-if: ${{ inputs.save-cache == 'true' && github.ref == 'refs/heads/main' }}", setup)

    def test_storybook_runs_on_pull_requests_and_not_on_a_push(self):
        jobs = block((WORKFLOWS / "storybook.yml").read_text(), "jobs")
        self.assertNotRegex(block(jobs, "checks", 2), r"(?m)^    if:")
        self.assertIn("if: github.event_name != 'push'", block(jobs, "storybook", 2))

    def test_a_release_waits_for_the_rust_gates_and_e2e(self):
        release = (WORKFLOWS / "release-alpha.yml").read_text()
        self.assertIn("uses: ./.github/workflows/rust-quality.yml", release)
        self.assertIn("uses: ./.github/workflows/e2e.yml", release)
        self.assertIn("needs: [validate, build, rust-gates, e2e]", release)

    def test_candidate_entrypoint_invokes_all_gates_at_the_selected_event_commit(self):
        text = (WORKFLOWS / "release-source-gates.yml").read_text()
        self.assertEqual(block(text, "on").strip(), "workflow_dispatch:")
        self.assertEqual(block(text, "permissions").strip(), "contents: read")
        called = re.findall(r"uses: (\./\.github/workflows/[^\s]+)", block(text, "jobs"))
        self.assertEqual(set(called), {f"./.github/workflows/{name}.yml" for name in GATES})
        self.assertEqual(len(called), len(GATES))
        self.assertIn("test_source_gate_routing.py", text)
        self.assertIn("test_frontend_audit.py", text)
        for forbidden in ("paths:", "branches:", "if:", "continue-on-error:", "secrets: inherit"):
            self.assertNotIn(forbidden, text)

    def test_rust_service_builds_authoritative_pg19_provider(self):
        provider = (ROOT / "crates/mike-setup/src/setup/docker_resource.rs").read_text()
        match = re.search(r'const DEFAULT_IMAGE: &str =\s*"([^"]+)";', provider)
        self.assertIsNotNone(match)
        image = match.group(1)
        self.assertEqual(image, "mike/postgres-pgvector:19.0-0.8.7")
        dockerfile = (ROOT / "scripts/capture-db/Dockerfile.pg19").read_text()
        self.assertEqual(dockerfile, (ROOT / "crates/mike-setup/resources/postgres19.Dockerfile").read_text())
        self.assertRegex(dockerfile, r"FROM postgres:19[^@]+@sha256:[0-9a-f]{64}")
        compose = (ROOT / "scripts/test-db/docker-compose.yml").read_text()
        self.assertIn(f"image: {image}", compose)
        self.assertIn("context: ../capture-db", compose)
        self.assertIn("dockerfile: Dockerfile.pg19", compose)
        workflow = (WORKFLOWS / "rust-quality.yml").read_text()
        self.assertIn("scripts/test-db/up.sh", workflow)
        self.assertIn("scripts/check-test-tiers --require-db", workflow)
        self.assertIn("cargo deny check", workflow)
        self.assertNotIn("pgvector/pgvector:pg16", workflow)

    def test_frontend_advisory_gate_is_required_and_its_sources_trigger_pr_checks(self):
        text = (WORKFLOWS / "storybook.yml").read_text()
        self.assertIn("run: scripts/test-suite frontend-audit", block(text, "jobs"))
        pr = block(block(text, "on"), "pull_request", 2)
        for path in ("scripts/frontend-audit", "scripts/lib/frontend_audit.py",
                     "scripts/tests/test_frontend_audit.py", "scripts/test-suite"):
            self.assertIn(f"'{path}'", pr)
        for name in ("rust-quality", "storybook"):
            pr = block(block((WORKFLOWS / f"{name}.yml").read_text(), "on"), "pull_request", 2)
            self.assertIn("'.github/workflows/release-source-gates.yml'", pr)
            self.assertIn("'scripts/tests/test_source_gate_routing.py'", pr)

    def test_all_lane_includes_the_same_unweakened_local_audit(self):
        text = (ROOT / "scripts/test-suite").read_text()
        self.assertIn('phase "Frontend dependency advisories" "$SCRIPT_DIR/frontend-audit"', text)
        all_case = text.split("  all)\n", 1)[1].split("    ;;", 1)[0]
        self.assertIn("run_frontend_audit", all_case)
        self.assertNotIn("|| true", all_case)


if __name__ == "__main__":
    unittest.main()
