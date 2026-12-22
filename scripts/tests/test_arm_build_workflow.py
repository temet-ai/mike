"""The ARM build must stay free, and must hand scripts/fetch-arm-build what it looks for.

A change to this repository was once billed, so each thing here that GitHub charges for has a
check: the runner, the trigger, the artifact's lifetime, caches and secrets.
"""
from pathlib import Path
import re
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[2]
WORKFLOW = ROOT / ".github/workflows/arm-build.yml"


class ArmBuildWorkflowTests(unittest.TestCase):
    def setUp(self):
        self.text = WORKFLOW.read_text()
        self.workflow = yaml.safe_load(self.text)
        self.jobs = self.workflow["jobs"]

    def steps(self, action):
        return [step for job in self.jobs.values() for step in job["steps"]
                if step.get("uses", "").startswith(action + "@")]

    def test_only_a_push_to_main_starts_it_and_a_running_build_finishes(self):
        # YAML 1.1 reads the key `on` as true.
        self.assertEqual(self.workflow[True], {"push": {"branches": ["main"]}})
        self.assertEqual(self.workflow["concurrency"], {"group": "arm-build", "cancel-in-progress": False})

    def test_every_job_runs_on_the_free_standard_runner_with_a_timeout(self):
        for name, job in self.jobs.items():
            with self.subTest(job=name):
                self.assertEqual(job["runs-on"], "ubuntu-24.04-arm")
                self.assertLessEqual(job["timeout-minutes"], 60)
                self.assertNotIn("strategy", job)
        # Minutes of a private repository are billed; the second job needs the first.
        self.assertIn("!github.event.repository.private", self.jobs["build"]["if"])
        self.assertEqual(self.jobs["keep-newest"]["needs"], "build")

    def test_nothing_is_stored_but_one_artifact_for_one_day(self):
        self.assertNotRegex(self.text, r"actions/cache|rust-cache|sccache|docker|ghcr\.io|gh release|secrets\.")
        for step in self.steps("actions/setup-node"):
            self.assertIs(step["with"]["package-manager-cache"], False)
            self.assertNotIn("cache", step["with"])
        for step in self.steps("pnpm/action-setup"):
            self.assertNotIn("cache", step["with"])
        [upload] = self.steps("actions/upload-artifact")
        self.assertEqual(upload["with"]["retention-days"], 1)
        delete = self.jobs["keep-newest"]["steps"][0]["run"]
        self.assertIn(f"artifacts?name={upload['with']['name']}&", delete)
        self.assertIn("-X DELETE", delete)

    def test_the_job_that_compiles_cannot_write(self):
        self.assertEqual(self.workflow["permissions"], {})
        self.assertEqual(self.jobs["build"]["permissions"], {"contents": "read"})
        self.assertEqual(self.jobs["keep-newest"]["permissions"], {"actions": "write"})
        [checkout] = self.steps("actions/checkout")
        self.assertIs(checkout["with"]["persist-credentials"], False)

    def test_the_commit_has_the_digits_deploy_ha_needs(self):
        [checkout] = self.steps("actions/checkout")
        self.assertEqual(checkout["with"]["fetch-depth"], 0)

    def test_fetch_arm_build_looks_for_this_workflow_and_artifact(self):
        fetch = (ROOT / "scripts/fetch-arm-build").read_text()
        [upload] = self.steps("actions/upload-artifact")
        names = dict(re.findall(r"\b(workflow|artifact)=(\S+)", fetch))
        self.assertEqual(names, {"workflow": WORKFLOW.name, "artifact": upload["with"]["name"]})


if __name__ == "__main__":
    unittest.main()
