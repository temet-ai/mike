import contextlib
import hashlib
import io
import json
import os
import socket
import sqlite3
import tempfile
import unittest
from argparse import Namespace
from pathlib import Path
from unittest.mock import patch

import admission
import artifacts
import reader
import schedule
import worker
from cohort import Unavailable
from test_worker import job


class TimerTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.base = self.root / "base"
        self.base.mkdir()
        self.host = socket.gethostname()
        self.files = schedule.units(self.host, self.base)

    def test_only_one_bounded_sweep_on_the_right_host(self):
        service = self.files[schedule.SERVICE]
        self.assertIn(f"ConditionHost={self.host}", service)
        self.assertIn(f'--run-on "{self.host}"', service)
        self.assertNotIn("--interval", service)
        self.assertIn("TimeoutStartSec=", service)
        self.assertIn("Restart=no", service)
        self.assertIn("MemorySwapMax=0", service)
        self.assertIn("Persistent=true", self.files[schedule.TIMER])
        with self.assertRaisesRegex(Unavailable, "host"):
            schedule.units(self.host + "-other", self.base)
        with patch.dict(os.environ, XDG_STATE_HOME="/tmp/%u"):
            with self.assertRaisesRegex(Unavailable, "escapes"):
                schedule.units(self.host, self.base)

    def test_check_verifies_bytes_offline_without_installing(self):
        key = hashlib.sha256(b"abc").hexdigest()
        args = Namespace(host=self.host, base=self.base, install=False)
        (self.root / "qwen3.sha256").write_text(f"{key}  config.json\n")
        (self.base / "config.json").write_bytes(b"abc")
        with (patch.object(reader, "ROOT", self.root), patch("schedule.shutil.which", return_value="/bin/tool"),
              patch("reader.free_bytes", return_value=5 << 30), patch("schedule.runtime", return_value={}),
              patch("schedule.install") as install, contextlib.redirect_stdout(io.StringIO()) as output):
            schedule.main(args)
            self.assertFalse(json.loads(output.getvalue())["timer_enabled_by_command"])
            args.install = True
            (self.base / "config.json").write_bytes(b"abd")
            with self.assertRaisesRegex(Unavailable, "pinned"):
                schedule.main(args)
            install.assert_not_called()

    def test_install_checks_units_and_preserves_unrelated_files(self):
        with patch("schedule.subprocess.run") as execute:
            schedule.install(self.files, self.root)
            commands = [call.args[0][:3] for call in execute.call_args_list]
            self.assertEqual(commands, [["systemd-analyze", "--user", "verify"],
                                        ["systemctl", "--user", "daemon-reload"],
                                        ["systemctl", "--user", "enable"],
                                        ["systemctl", "--user", "is-active"]])
            self.assertTrue(all(call.kwargs["check"] for call in execute.call_args_list))
            for name, data in self.files.items():
                self.assertEqual((self.root / name).read_text(), data)
            (self.root / schedule.TIMER).write_text("private timer")
            with self.assertRaisesRegex(Unavailable, "unrelated"):
                schedule.install(self.files, self.root)
            self.assertEqual((self.root / schedule.TIMER).read_text(), "private timer")
            self.assertEqual(execute.call_count, 4)

    def test_readiness_and_history_create_no_local_state(self):
        with patch.dict(os.environ, XDG_STATE_HOME=str(self.root)):
            path = artifacts.private_root(create=False)
            history = worker.History(path / "absent.sqlite3", read_only=True)
            self.assertEqual(history.list(), [])
            history.db.close()
            self.assertFalse(path.exists())

    def test_restart_recovers_only_interrupted_work_without_counting_it(self):
        path = self.root / "history.sqlite3"
        old = worker.History(path)
        interrupted = job()
        second = dict(interrupted, axis="shipment_happened", id=5)
        old.record(interrupted, "running", {})
        old.record(second, "running", {})
        old.record(second, "compared", {})
        old.db.close()
        read = worker.History(path, read_only=True)
        with self.assertRaises(sqlite3.OperationalError):
            read.recover()
        read.db.close()
        reopened = worker.History(path)
        self.addCleanup(reopened.db.close)
        reopened.recover()
        self.assertEqual([r["state"] for r in reopened.list()], ["compared", "running", "interrupted"])
        self.assertEqual(list(reopened.completed()), [worker.scope(second)])
        self.assertIsNone(reopened.cached(interrupted))

    def test_incomplete_or_busy_work_cannot_claim_a_comparison(self):
        history = worker.History(":memory:")
        self.addCleanup(history.db.close)
        pause = self.root / "paused"
        args = Namespace(run_on=self.host, pause_file=pause, base=self.base)
        first, second = job(), dict(job(), axis="shipment_happened", id=5)
        with (patch("worker.cohort.query", return_value=[first, second]),
              patch("worker.admission.Guard"), patch("worker.replay.replay") as fit):
            pause.touch()
            result = worker.cycle(args, history)
            self.assertEqual([r["state"] for r in result], ["retry", "queued"])
            fit.assert_not_called()
            pause.unlink()
            result = worker.cycle(args, history)
            self.assertEqual(result[0]["id"], second["id"])
            self.assertEqual(result[0]["state"], "retry")
            fit.assert_called_once()
            self.assertEqual(history.completed(), {})

    def test_recheck_idle_during_fit_and_fail_closed_on_lost_telemetry(self):
        ok = dict(in_flight_count=0, over_byte_budget=False)
        for active in (1, None, False, -1):
            with patch("admission.inspect", return_value=dict(ok, in_flight_count=active)):
                with self.assertRaises(Unavailable):
                    admission.check_idle()
        with (patch("admission.time.monotonic", side_effect=[1, 1, 7]),
              patch("admission.capacity"), patch("admission.check_services"),
              patch("admission.query", return_value=[dict(current=job()["manifest_digest"], current_id=4,
                                                         late=0, recent=0)]),
              patch("admission.inspect", side_effect=[ok, dict(ok, in_flight_count=1)])):
            gate = admission.Guard(job())
            gate()
            with self.assertRaisesRegex(Unavailable, "in flight"):
                gate()
