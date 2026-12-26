import unittest
from argparse import Namespace
from unittest.mock import patch

import admission
import worker
from cohort import Unavailable
from compare import planning_sample
from test_replay import fixture_examples


def job():
    return {
        "id": 4, "point": "turn_judge", "variant": "turn_judge_stop_v1",
        "axis": "check_happened", "manifest_digest": "a" * 64,
        "policy": {"min_class_examples": 5, "min_test_groups": 10},
        "train": {"by_answer": {"true": 8, "false": 6}},
        "calibration": {"cases": 8, "groups": 4},
        "test": {"groups": 11}, "fresh": 12,
    }


class WorkerTest(unittest.TestCase):
    def setUp(self):
        self.history = worker.History(":memory:")
        self.addCleanup(self.history.db.close)
        self.request = job()
        self.args = Namespace(run_on="selected", base="/unused", pause_file=None)

    def test_only_operator_selected_host_can_run(self):
        with patch("worker.socket.gethostname", return_value="another"):
            with self.assertRaisesRegex(Unavailable, "different host"):
                worker.main(self.args)

    def test_sparse_request_has_no_expensive_work(self):
        self.request["test"]["groups"] = 4
        with patch("worker.cohort.query", return_value=[self.request]), patch("worker.attempt") as expensive:
            [result] = worker.cycle(self.args, self.history)
            self.assertEqual(result["state"], "insufficient")
            self.assertIn("6 more test groups", result["reason"])
            [result] = worker.cycle(self.args, self.history)
            self.assertEqual(result["state"], "cached")
            expensive.assert_not_called()
        self.assertEqual(len(self.history.list()), 1)

    def test_changed_manifest_requires_new_groups(self):
        old = {"scores": {"frozen": {"learning_curve": [
            {"calibration_correct": 2}, {"calibration_correct": 4}]}},
            "comparison": "same_examples", "matched": {"train": {"groups": 12}}}
        self.history.record(self.request, "compared", old)
        invalid = dict(self.request, prior_invalid=True)
        self.assertEqual(worker.assess(self.args, invalid, self.history, old)["state"], "invalidated")
        self.request.update(id=5, manifest_digest="b" * 64, fresh=2)
        self.assertIn("1 more new", admission.fit_reason(self.request, old))
        self.request["fresh"] = 3
        self.assertIsNone(admission.fit_reason(self.request, old))
        old["scores"]["frozen"]["learning_curve"][1]["calibration_correct"] = 2
        self.assertIn("9 more new", admission.fit_reason(self.request, old))
        self.request["prior_invalid"] = True
        self.assertIsNone(admission.fit_reason(self.request, old))

    def test_retries_interrupted_work_once_then_caches(self):
        with (patch("worker.cohort.query", return_value=[self.request]),
              patch("worker.admission.Guard") as guard, patch("worker.replay.replay") as run):
            guard.return_value.side_effect = [Unavailable("busy"), None]
            [first] = worker.cycle(self.args, self.history)
            self.assertEqual(first["state"], "retry")
            run.assert_not_called()
            run.side_effect = lambda args, report, guard: report.update(
                status="compared", artifact_digest="f" * 64, manifest_digest=self.request["manifest_digest"])
            [second] = worker.cycle(self.args, self.history)
            self.assertEqual(second["state"], "compared")
            [third] = worker.cycle(self.args, self.history)
            self.assertEqual(third["state"], "cached")
            run.assert_called_once()
        self.assertEqual([e["state"] for e in self.history.list()], ["compared", "running", "retry"])

    def test_load_or_latency_or_newer_manifest_stops_fit(self):
        with (patch("admission.free_bytes", return_value=32 << 30),
              patch("admission.os.getloadavg", return_value=(1000, 1, 1))):
            with self.assertRaisesRegex(Unavailable, "load"):
                admission.capacity(True)
        with (patch("admission.capacity"), patch("admission.check_services"), patch("admission.check_idle"),
              patch("admission.query") as read):
            guard = admission.Guard(self.request)
            current = {"current": self.request["manifest_digest"], "current_id": self.request["id"],
                       "late": 1, "recent": 20}
            read.return_value = [current]
            guard()
            guard()
            read.assert_called_once()
            current["late"] = 2
            with self.assertRaisesRegex(Unavailable, "5%"):
                guard(force=True)
            current["current"] = "b" * 64
            with self.assertRaisesRegex(Unavailable, "superseded"):
                guard(force=True)

    def test_estimate_uses_paired_validation_groups(self):
        cases = fixture_examples()[-4:]
        report = planning_sample(cases, ["false"] * 4, ["true", "false", "false", "true"], 0.1, ["true"])
        self.assertEqual(report["paired_groups"], 523)
        self.assertEqual(report["rarest_class_groups"], 2)
        self.assertEqual(report["groups_for_precision"], 193)
