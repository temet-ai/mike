import pathlib
import plistlib
import socket
import struct
import tempfile
import unittest
from unittest.mock import patch

import live_first


class Clock:
    def __init__(self):
        self.now = 100.0
        self.after_sleep = lambda: None

    def monotonic(self):
        return self.now

    def time_ns(self):
        return round(self.now * 1000) * 1_000_000

    def sleep(self, seconds):
        self.now += seconds
        self.after_sleep()


class Trainer(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name)
        self.plist = self.root / "Library/LaunchAgents/ai.temet.mike.local-judge.plist"
        self.plist.parent.mkdir(parents=True)
        self.plist.write_bytes(plistlib.dumps({"ProgramArguments": [
            "judge", "--port", "0", "--host", "127.0.0.1"]}))
        self.channel = live_first.listener(self.plist)
        self.addCleanup(self.channel.close)
        self.sender = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.addCleanup(self.sender.close)
        self.clock, self.log = Clock(), []
        self.live = live_first.LiveFirst(self.channel, self.root / "pause", self.log.append, self.clock)

    def send(self, kind=b"mike-v1W", age=0, extra=b""):
        sent = self.clock.time_ns() // 1_000_000 - age
        self.sender.sendto(struct.pack("!8sQ", kind, sent) + extra, self.channel.getsockname())

    def test_age_includes_time_spent_in_the_previous_gpu_step(self):
        self.send(age=300)
        self.send(age=500)
        self.live.make_room()
        self.assertAlmostEqual(self.live.total, 0.45)
        self.live.make_room()
        self.assertEqual(len(self.log), 1)

    def test_stale_future_truncated_oversized_and_unknown_packets_do_nothing(self):
        self.send(age=750)
        self.send(b"mike-v1A", age=5001)
        self.send(age=-251)
        self.send(extra=b"x")
        self.send(b"mike-v2W")
        self.sender.sendto(b"mike-v1W", self.channel.getsockname())
        self.live.make_room()
        self.assertEqual((self.live.total, self.log), (0, []))

    def test_activity_leaves_credit_for_the_waited_call_and_only_work_refills_it(self):
        self.clock.after_sleep = lambda: self.send(b"mike-v1A")
        self.send(b"mike-v1A")
        self.live.make_room()
        self.assertAlmostEqual(self.live.total, 6)
        self.clock.after_sleep = self.send
        self.send()
        self.live.make_room()
        self.assertAlmostEqual(self.live.total, 10)
        self.live.make_room()
        self.assertAlmostEqual(self.live.total, 10)
        self.clock.now += 5
        self.send()
        self.live.make_room()
        self.assertAlmostEqual(self.live.total, 11)

    def test_renewal_survives_a_lost_packet_then_expires(self):
        def renew():
            if self.clock.now >= 100.49:
                self.send()
                self.clock.after_sleep = lambda: None

        self.clock.after_sleep = renew
        self.send()
        self.live.make_room()
        self.assertAlmostEqual(self.live.total, 1.25)

    def test_a_build_interrupts_a_wait_and_keeps_its_pause(self):
        self.clock.after_sleep = self.live.pause.touch
        self.send()
        self.live.make_room()
        self.assertTrue(self.live.pause.exists())
        self.assertAlmostEqual(self.live.total, 0.05)

    def test_missing_service_or_socket_error_allows_training(self):
        self.plist.unlink()
        with patch.object(pathlib.Path, "home", return_value=self.root):
            run = live_first.for_run(self.root, "train")
            run.make_room()
            self.assertIsNone(run.channel)
            self.assertIn("train signal unavailable", (self.root / "run.log").read_text())
        self.channel.close()
        self.live.make_room()
        self.live.make_room()
        self.assertEqual(self.log, ["signal unavailable"])

    def test_uninterrupted_steps_after_quiet_until_a_live_hint(self):
        def step():
            calls = []
            self.live.make_room()
            self.live.evaluate(lambda *args: calls.append(args), "loss", gradients)
            return calls

        gradients = {"model": {"layers": list(range(8))}}
        self.clock.now += 60
        self.assertEqual(step(), [("loss", gradients)])
        self.send(b"mike-v1A")
        self.assertEqual(step(), [("loss",), ([4, 5, 6, 7],), (gradients,)])
        self.clock.now += 61
        self.assertEqual(step(), [("loss", gradients)])

    def test_gradients_run_from_last_layer_back_and_include_every_parameter(self):
        calls = []
        gradients = {"model": {"layers": list(range(10))}, "other": 1}
        def evaluate(*args):
            calls.append(args)
            if len(calls) == 1:
                self.send()
            else:
                self.assertAlmostEqual(self.live.total, 0.75)

        self.live.evaluate(evaluate, "loss", gradients)
        self.assertEqual(calls, [("loss",), ([6, 7, 8, 9],), ([2, 3, 4, 5],), (gradients,)])
        self.live.channel = None
        self.live.evaluate(evaluate, "next", gradients)
        self.assertEqual(calls[-1], ("next", gradients))


if __name__ == "__main__":
    unittest.main()
