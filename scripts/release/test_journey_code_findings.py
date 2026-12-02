#!/usr/bin/env python3
"""Code findings journey helper tests over canned API JSON and stubs. They never qualify a candidate archive."""
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import journey_code_findings as journey
from journey_process import JourneyError

SESSION = "11111111-1111-4111-8111-111111111111"


def finding(**changes):
    row = {"id": 7, "rule_id": journey.RULE_ID, "path": "run.sh", "line": 2, "session_id": SESSION,
           "outcome": "open", "delivered_request_id": None, "delivered_at": None}
    row.update(changes)
    return row


def manifest(**changes):
    stage = {"stage": "code_findings", "outcome": "applied", "reason_code": "code_findings_injected",
             "duration_us": 1234, "resolved_parameters": {"finding_ids": [7]}}
    stage.update(changes)
    return {"has_manifest": True, "manifest": {"stages": [{"stage": "filter"}, stage]}}


class CodeFindingsJourneyTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="mike-code-findings-journey-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()

    def code(self, call, *args):
        with self.assertRaises(JourneyError) as raised:
            call(*args)
        return str(raised.exception)

    def test_output_must_be_new_and_outside_checkout_candidate_and_temporary_paths(self):
        candidate = self.root / "candidate"
        candidate.mkdir()
        with patch.dict(os.environ, {"TMPDIR": str(self.root)}):
            self.assertEqual(self.code(journey.validate_output, self.root / "out", candidate),
                             "CODE_FINDINGS_OUTPUT_IS_TEMPORARY")
        with patch.dict(os.environ, {"TMPDIR": "/nonexistent-tmp"}):
            self.assertEqual(self.code(journey.validate_output, candidate / "out", candidate),
                             "CODE_FINDINGS_OUTPUT_INSIDE_CHECKOUT_OR_CANDIDATE")
            self.assertEqual(self.code(journey.validate_output, Path(__file__).parent / "out", candidate),
                             "CODE_FINDINGS_OUTPUT_INSIDE_CHECKOUT_OR_CANDIDATE")
            self.assertEqual(self.code(journey.validate_output, self.root / "scratchpad" / "out", candidate),
                             "CODE_FINDINGS_OUTPUT_IS_TEMPORARY")

    def test_new_output_is_created_private_and_an_existing_one_is_refused(self):
        with patch.dict(os.environ, {"TMPDIR": "/nonexistent-tmp"}), \
                patch.object(journey, "is_temporary", return_value=False):
            output = journey.validate_output(self.root / "out", self.root / "candidate")
            self.assertEqual(output.stat().st_mode & 0o077, 0)
            self.assertEqual(self.code(journey.validate_output, output, self.root / "candidate"),
                             "CODE_FINDINGS_OUTPUT_NOT_NEW")

    def test_claude_needs_token_and_absolute_executable(self):
        claude = self.root / "claude"
        claude.write_text("#!/bin/sh\n")
        claude.chmod(0o700)
        self.assertEqual(self.code(journey.validate_claude, claude, {}), "CODE_FINDINGS_TOKEN_MISSING")
        self.assertEqual(self.code(journey.validate_claude, Path("claude"), {"CLAUDE_CODE_OAUTH_TOKEN": "t"}),
                         "CODE_FINDINGS_CLAUDE_MISSING")
        self.assertEqual(self.code(journey.validate_claude, None, {"CLAUDE_CODE_OAUTH_TOKEN": "t"}),
                         "CODE_FINDINGS_CLAUDE_MISSING")
        self.assertEqual(journey.validate_claude(claude, {"CLAUDE_CODE_OAUTH_TOKEN": "t"}), claude)

    def test_layout_is_private_and_repository_is_not_inside_tmp(self):
        layout = journey.make_layout(self.root / "out")
        self.assertEqual(layout["home"].stat().st_mode & 0o077, 0)
        self.assertNotIn(layout["tmp"], layout["repo"].parents)

    def test_finding_lookup_matches_rule_file_and_session(self):
        payload = {"findings": [finding(id=1, rule_id="other"), finding(id=2, path="x.sh"),
                                finding(id=3, session_id="other"), finding(id=4), finding(id=5, path="dir/run.sh")]}
        self.assertEqual(journey.find_finding(payload, SESSION)["id"], 5)
        self.assertEqual(journey.find_finding(payload, SESSION, 4)["id"], 4)
        self.assertIsNone(journey.find_finding({"findings": []}, SESSION))

    def test_delivery_and_watch_state(self):
        self.assertEqual(self.code(journey.require_delivering, {"scanning": True, "delivering": False}),
                         "CODE_FINDINGS_NOT_DELIVERING")
        self.assertTrue(journey.watched({"watched_checkouts": ["/a/b/"]}, Path("/a/b")))
        self.assertFalse(journey.watched({"watched_checkouts": []}, Path("/a/b")))

    def test_request_ids_keep_one_session_and_ignore_older_or_unsessioned_rows(self):
        rows = [{"id": 1, "session_id": SESSION}, {"id": 5, "session_id": SESSION}, {"id": 6, "session_id": None},
                {"id": 9, "session_id": SESSION}]
        self.assertEqual(journey.request_ids_for(rows, SESSION, above=1), [5, 9])
        rows.append({"id": 10, "session_id": "22222222-2222-4222-8222-222222222222"})
        self.assertEqual(self.code(journey.request_ids_for, rows, SESSION), "CODE_FINDINGS_RESUME_CHANGED_SESSION_ID")

    def test_injected_stage_needs_applied_reason_and_duration(self):
        self.assertEqual(journey.injected_stage(manifest())["duration_us"], 1234)
        self.assertEqual(self.code(journey.injected_stage, manifest(outcome="unchanged")), "CODE_FINDINGS_STAGE_NOT_APPLIED")
        self.assertEqual(self.code(journey.injected_stage, manifest(reason_code="code_findings_nothing_new")),
                         "CODE_FINDINGS_STAGE_NOT_APPLIED")
        self.assertEqual(self.code(journey.injected_stage, manifest(duration_us=None)), "CODE_FINDINGS_STAGE_DURATION_MISSING")
        self.assertEqual(self.code(journey.injected_stage, {"has_manifest": False}), "CODE_FINDINGS_DELIVERY_MANIFEST_MISSING")

    def test_delivery_observation_requires_a_later_request_of_the_session(self):
        fixed = finding(outcome="fixed", delivered_request_id=30)
        detail = {"id": 30, "session_id": SESSION}
        observed = journey.delivery_observation(fixed, detail, manifest(), SESSION, 20)
        self.assertEqual(observed["stage"]["duration_us"], 1234)
        self.assertEqual(self.code(journey.delivery_observation, fixed, detail, manifest(), SESSION, 30),
                         "CODE_FINDINGS_DELIVERED_NOT_AFTER_EDIT")
        self.assertEqual(self.code(journey.delivery_observation, fixed, {"id": 30, "session_id": "x"}, manifest(), SESSION, 20),
                         "CODE_FINDINGS_DELIVERED_REQUEST_OTHER_SESSION")
        self.assertEqual(self.code(journey.delivery_observation, finding(delivered_request_id=30), detail, manifest(), SESSION, 20),
                         "CODE_FINDINGS_NOT_FIXED")
        self.assertEqual(self.code(journey.delivery_observation, finding(outcome="fixed"), detail, manifest(), SESSION, 20),
                         "CODE_FINDINGS_NOT_DELIVERED")
        self.assertEqual(self.code(journey.delivery_observation, fixed, detail, manifest(resolved_parameters={"finding_ids": [8]}),
                                   SESSION, 20), "CODE_FINDINGS_STAGE_DOES_NOT_LIST_FINDING")

    def test_database_names_are_derived_from_the_config_path(self):
        first = journey.database_names(self.root / "a/home/.config/mike/config.toml")
        second = journey.database_names(self.root / "b/home/.config/mike/config.toml")
        self.assertNotEqual(first["container"], second["container"])
        self.assertEqual(first["container"], first["project"] + "-database")
        self.assertEqual(first["volume"], first["project"] + "-data")

    def test_wait_for_times_out_with_its_code(self):
        self.assertEqual(self.code(journey.wait_for, "SOME_CODE", 0.05, lambda: None, 0.01), "SOME_CODE")
        self.assertEqual(journey.wait_for("X", 1, lambda: "ok"), "ok")


if __name__ == "__main__":
    unittest.main()
