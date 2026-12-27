import json
from argparse import Namespace
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest import TestCase
from unittest.mock import patch

import side_studies as studies


class Sweep(TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.args = Namespace(pause_file=self.root / "pause")
        for name in ("check_services", "capacity", "check_idle"):
            fake = patch.object(studies.admission, name)
            self.addCleanup(fake.stop)
            setattr(self, name, fake.start())
        command = patch.object(studies, "invoke")
        self.addCleanup(command.stop)
        self.invoke = command.start()

    def test_pause_and_pressure_prevent_work(self):
        self.args.pause_file.touch()
        self.assertEqual(studies.sweep(self.args, self.root)["numeric"]["state"], "postponed")
        self.args.pause_file.unlink()
        self.capacity.side_effect = studies.cohort.Unavailable("Low memory")
        self.assertEqual(studies.sweep(self.args, self.root)["lessons"]["state"], "postponed")
        self.invoke.assert_not_called()

    def test_isolate_a_failed_process_and_protect_interactive_traffic(self):
        self.invoke.side_effect = [ValueError(), {"state": "compared", "run_id": 3}]
        self.check_idle.side_effect = studies.cohort.Unavailable("busy")
        report = studies.sweep(self.args, self.root)
        self.assertEqual(report["numeric"]["state"], "retry")
        self.assertEqual(report["fast_reader"]["state"], "compared")
        self.assertEqual(report["lessons"]["state"], "postponed")
        self.assertEqual(self.invoke.call_count, 2)

    def test_keep_last_good_lesson_result_until_evidence_changes(self):
        report = {"state": "checked", "activates": False, "evidence_digest": "a" * 64}
        self.invoke.side_effect = [report, {"state": "postponed"}, {"state": "unchanged"}]
        self.assertEqual(studies.lessons(self.root), {"state": "checked"})
        for state in ("postponed", "unchanged"):
            self.assertEqual(studies.lessons(self.root)["state"], state)
            self.assertIn(report["evidence_digest"], self.invoke.call_args.args[1])
        path = self.root / "lesson-pairs.json"
        self.assertEqual(json.loads(path.read_text())["state"], "checked")
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
